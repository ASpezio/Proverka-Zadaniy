//! Локальные персональные отзывы. Состав файла исходит из ведомости, а не
//! из текста группового отчёта. В окне преподаватель подтверждает конкретный
//! снимок: при смене автора, оценки или рекомендаций требуется новая сверка.
use super::{
    anon::Anon,
    api::b64_decode,
    core::{fmt_grade, Core, Outcome, FREE_LABEL},
    crypto, evidence,
    json::Json,
    text, vault,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

fn digest(value: &str) -> String {
    crypto::sha256(value.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn filename(group: &str, name: &str) -> String {
    let label = format!("{name} {group}");
    let mut clean = String::new();
    for c in label.trim().chars() {
        let c = if c.is_control()
            || "<>:\"/\\|?*".contains(c)
            || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            '_'
        } else {
            c
        };
        if clean.len() + c.len_utf8() > 154 {
            break;
        }
        clean.push(c);
    }
    let id = digest(&format!("{group}\0{name}"));
    format!(
        "Отзыв_{}_{}.pdf",
        clean.trim_end_matches([' ', '.']),
        &id[..10]
    )
}

/// Только данные этой работы. Не переносим гипотезы о списывании, чужие
/// файлы и фамилии, внутренние заметки проверяющего, логи и цитаты.
fn corrections(o: &Outcome, mask: &Anon) -> Vec<String> {
    if !o.violation.is_empty() {
        return vec![
            "Обсудите результат с преподавателем и подготовьтесь объяснить ход решения.".into(),
        ];
    }
    let mut fixes = Vec::new();
    let mut push = |line: &str| {
        let line = mask.apply(&line.split_whitespace().collect::<Vec<_>>().join(" "));
        if !line.is_empty() && !fixes.contains(&line) {
            fixes.push(line);
        }
    };
    if !o.feedback.trim().is_empty() {
        for line in o.feedback.lines() {
            push(line);
        }
        return fixes;
    }
    for item in o
        .llm
        .get("rubric")
        .as_arr()
        .iter()
        .filter(|x| !evidence::rejected(x))
    {
        let Some(points) = item.get("points").as_f64() else {
            continue;
        };
        let maximum = item.get("max").f64_or(0.0);
        if !(0.0..maximum).contains(&points) {
            continue;
        }
        let name = item.get("name").str_or("Критерий");
        let note = item.get("comment").str_or("");
        let note = if note.is_empty() {
            "Проверьте соответствие требованиям критерия."
        } else {
            &note
        };
        push(&format!(
            "{name} ({} из {}): {note}",
            fmt_grade(points),
            fmt_grade(maximum)
        ));
    }
    for task in evidence::trusted_tasks(&o.llm) {
        let status = task.get("status").str_or("");
        if status.is_empty() || status == "верно" {
            continue;
        }
        push(&format!(
            "Задание {} ({}): {}",
            task.get("n").str_or(""),
            status,
            task.get("comment").str_or("")
        ));
    }
    for issue in o
        .llm
        .get("error_details")
        .as_arr()
        .iter()
        .filter(|x| !evidence::rejected(x))
    {
        if issue.get("type").as_str() != Some("следы ИИ") {
            push(&issue.get("description").str_or(""));
        }
    }
    if fixes.is_empty() {
        fixes.push(
            "Пункты для исправления не указаны. При необходимости уточните их у преподавателя."
                .into(),
        );
    }
    fixes
}

pub(super) fn packet(core: &Core, p: &Json) -> Result<Json, String> {
    if core.settings().get("blind_review").bool_or(false) {
        return Err("Сначала верните ФИО в ведомости и сверьте студентов.".into());
    }
    if vault::is_locked_in(&core.data_dir) {
        return Err("Сначала откройте хранилище.".into());
    }
    let mut ids = p.get("ids").str_list().into_iter().collect::<BTreeSet<_>>();
    if ids.is_empty() {
        return Err("Выберите оценённые работы в ведомости.".into());
    }
    let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    let mut names = {
        let journal = core.journal.lock().unwrap_or_else(|e| e.into_inner());
        journal.ensure_readable()?;
        journal
            .rosters
            .values()
            .flatten()
            .cloned()
            .collect::<Vec<_>>()
    };
    names.extend(
        ws.works
            .iter()
            .map(|w| w.student.clone())
            .filter(|s| !s.is_empty()),
    );
    let mut selected = Vec::new();
    for w in &ws.works {
        if !ids.remove(&w.id) {
            continue;
        }
        let (authors, known) = core.authors(&ws, w);
        if authors.is_empty() || authors.iter().any(|a| a.trim().is_empty()) {
            return Err("У работы нет автора. Сначала укажите студента.".into());
        }
        names.extend(authors.iter().cloned());
        selected.push((w, authors, known));
    }
    if !ids.is_empty() {
        return Err("Состав работ изменился. Обновите ведомость.".into());
    }
    let mask = Anon::new(&names);
    // Одинаковые ФИО в разных группах — разные получатели.
    let mut packets = BTreeMap::<(String, String), (bool, Vec<Json>)>::new();
    for (w, authors, known) in selected {
        let o = ws
            .outcomes
            .get(&w.id)
            .ok_or("Обновите ведомость: результат не найден.")?;
        let grade = o
            .final_grade()
            .ok_or("Работа больше не оценена. Обновите ведомость.")?;
        let title = core
            .set_for_work(&ws, w)
            .map(|s| format!("{} · {}", s.code, s.title))
            .unwrap_or_else(|| {
                if w.free_check() {
                    FREE_LABEL.into()
                } else {
                    "Практическая работа".into()
                }
            });
        let item = Json::obj()
            .with("id", w.id.as_str())
            .with("title", mask.apply(&text::clip(&title, 240)))
            .with("semester", w.semester.as_str())
            .with("grade", fmt_grade(grade))
            .with("fixes", corrections(o, &mask));
        for author in authors.into_iter().collect::<BTreeSet<_>>() {
            let slot = packets
                .entry((w.group.clone(), author))
                .or_insert_with(|| (true, Vec::new()));
            slot.0 &= known;
            slot.1.push(item.clone());
        }
    }
    let rows = packets
        .into_iter()
        .map(|((group, name), (known, works))| {
            let row = Json::obj()
                .with("file", filename(&group, &name))
                .with("name", name)
                .with("group", group)
                .with("known", known)
                .with("works", works);
            let token = digest(&row.to_string());
            row.with("token", token)
        })
        .collect::<Vec<_>>();
    Ok(Json::obj().with("recipients", rows))
}

pub(super) fn save(core: &Core, p: &Json) -> Result<Json, String> {
    if !p.get("verified").bool_or(false) {
        return Err("Подтвердите сверку получателей.".into());
    }
    let rows = packet(core, p)?;
    let row = rows
        .get("recipients")
        .as_arr()
        .iter()
        .find(|r| r.get("token") == p.get("token"))
        .ok_or(
            "Изменились получатель, оценка или отзыв. Откройте пакет заново и проверьте список.",
        )?;
    let encoded = p.get("pdf").as_str().ok_or("Нет данных PDF.")?;
    if encoded.len() > 48 * 1024 * 1024 {
        return Err("Слишком большой PDF. Сократите отзыв.".into());
    }
    let bytes = b64_decode(encoded);
    if !bytes.starts_with(b"%PDF-") || !bytes.ends_with(b"%%EOF") {
        return Err("Не удалось сформировать PDF.".into());
    }
    let dir = p.get("dir").as_str().unwrap_or("");
    if dir.starts_with("\\\\")
        || dir.starts_with("//")
        || !Path::new(dir).is_absolute()
        || !Path::new(dir).is_dir()
    {
        return Err("Выберите локальную папку для сохранения.".into());
    }
    // Имя файла формирует ядро. create_new исключает перезапись и переход
    // по существующей символической ссылке даже при параллельной выгрузке.
    let file = row.get("file").str_or("");
    let path = Path::new(dir).join(&file);
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                format!("Файл «{file}» уже существует. Выберите другую папку.")
            } else {
                format!("Не удалось сохранить «{file}»: {e}")
            }
        })?;
    if let Err(e) = f.write_all(&bytes).and_then(|_| f.sync_all()) {
        drop(f);
        let _ = fs::remove_file(path);
        return Err(format!("Не удалось сохранить «{file}»: {e}"));
    }
    Ok(Json::obj().with("file", file))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{core::Core, http::StdHttp};
    use std::sync::Arc;

    #[test]
    fn separate_pdfs_group_students_check_snapshot_and_never_overwrite() {
        let root = std::env::temp_dir().join(format!("pv-personal-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let core = Core::new(root.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
        let paths = (0..4)
            .map(|i| {
                let path = root.join(format!("Пример-{i}.txt"));
                fs::write(&path, format!("Предложение о задаче {i}.")).unwrap();
                path.to_string_lossy().to_string()
            })
            .collect::<Vec<_>>();
        let errors = core.add_works(&paths, None, "М1");
        assert!(errors.is_empty(), "{errors:?}");
        let mut ids = Vec::new();
        {
            let mut ws = core.ws.lock().unwrap();
            for (i, w) in ws.works.iter_mut().enumerate() {
                w.student = if i == 2 {
                    "Пряничков Игорь"
                } else {
                    "Лесовиков Евгений"
                }
                .into();
                if i == 3 {
                    w.group = "М2".into();
                }
                ids.push(w.id.clone());
            }
            for (i, id) in ids.iter().enumerate() {
                let out = ws.outcomes.entry(id.clone()).or_default();
                out.override_grade = Some(3.75);
                out.feedback =
                    format!("Правка_{i} Конфиденциально: Пряничков Игорь person@example.org");
            }
        }
        let query = Json::obj().with("ids", ids.clone());
        let data = packet(&core, &query).unwrap();
        let rows = data.get("recipients").as_arr();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].get("works").as_arr().len(), 2);
        let first = rows[0].to_string();
        assert!(first.contains("Правка_0") && first.contains("Правка_1") && first.contains("3,75"));
        assert!(!first.contains("Правка_2") && !first.contains("Правка_3"));
        assert!(!first.contains("Пряничков") && !first.contains("example.org"));
        assert_ne!(rows[0].get("file"), rows[2].get("file"));
        assert!(!filename("../X", "а:/б\\\\в").contains(['/', ':', '\\']));
        let pdf = b"%PDF-1.7\n%%EOF";
        let request = query
            .clone()
            .with("dir", root.to_string_lossy().to_string())
            .with("token", rows[0].get("token").clone())
            .with("pdf", super::super::api::b64(pdf));
        assert!(save(&core, &request).unwrap_err().contains("сверку"));
        let request = request.with("verified", true);
        save(&core, &request).unwrap();
        let path = root.join(rows[0].get("file").str_or(""));
        assert_eq!(fs::read(&path).unwrap(), pdf);
        assert!(save(&core, &request)
            .unwrap_err()
            .contains("уже существует"));
        core.ws
            .lock()
            .unwrap()
            .outcomes
            .get_mut(&ids[0])
            .unwrap()
            .override_grade = Some(4.);
        assert!(save(&core, &request).unwrap_err().contains("Изменились"));
        core.settings.lock().unwrap().set("blind_review", true);
        assert!(packet(&core, &query).is_err() && save(&core, &request).is_err());
        fs::remove_dir_all(&root).unwrap();
    }
}
