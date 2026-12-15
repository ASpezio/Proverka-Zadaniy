//! Локальные персональные отзывы. Состав файла исходит из ведомости, а не
//! из текста группового отчёта. В окне преподаватель подтверждает конкретный
//! снимок: при смене автора, оценки или рекомендаций требуется новая сверка.
use super::{
    anon::Anon,
    api::b64_decode,
    core::{fmt_grade, Core, Outcome, Work, Workspace, FREE_LABEL},
    crypto, evidence,
    json::Json,
    text, vault,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

fn digest(value: &str) -> String {
    crypto::sha256(value.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

const STALE: &str = "Изменились работа, автор, оценка или отзыв. Откройте карточку заново.";

/// Версия именно открытой карточки, а не только временный ID строки.
/// Включаем прежний отзыв: два окна не должны затирать правки друг друга.
pub(super) fn card_token(core: &Core, ws: &Workspace, w: &Work) -> String {
    let (authors, known) = core.authors(ws, w);
    let mut snapshot = Json::obj()
        .with("id", w.id.as_str())
        .with("submission", w.submission_id.as_str())
        .with("name", w.name.as_str())
        .with("source_revision", &w.revision)
        .with("hash", format!("{:x}", w.hash))
        .with("sources", w.sources.clone())
        .with(
            "pages",
            w.pages
                .iter()
                .map(|p| format!("{:x}", p.hash))
                .collect::<Vec<_>>(),
        )
        .with("group", w.group.as_str())
        .with("semester", w.semester.as_str())
        .with("assignment", core.set_for_work(ws, w).map(|s| s.id.clone()))
        .with("free_note", w.free_note.clone())
        .with("authors", authors)
        .with("known", known);
    if let Some(o) = ws.outcomes.get(&w.id) {
        snapshot.set("checked", o.checked_at);
        snapshot.set("fingerprint", o.fingerprint.as_str());
        snapshot.set("findings", digest(&o.llm.to_string()));
        snapshot.set("reasons", o.reasons.clone());
        snapshot.set("evidence", o.ai_evidence.clone());
        snapshot.set("review", o.review.clone());
        snapshot.set("decision", o.ai_decision.as_str());
        snapshot.set("automatic_grade", o.grade);
        snapshot.set("grade", o.final_grade());
        snapshot.set("confirmed", o.journal_grade());
        snapshot.set("violation", o.violation.as_str());
        snapshot.set("override", o.override_grade);
        snapshot.set("comment", o.override_comment.as_str());
        snapshot.set("feedback", o.feedback.as_str());
    }
    digest(&snapshot.to_string())
}

pub(super) fn check_card(core: &Core, ws: &Workspace, id: &str, token: &str) -> Result<(), String> {
    let work = ws.works.iter().find(|w| w.id == id).ok_or(STALE)?;
    if token != card_token(core, ws, work) || work.require_current().is_err() {
        return Err(STALE.into());
    }
    Ok(())
}

/// Генерация даёт только черновик. Проверяем версию до и после долгой
/// операции, не удерживая блокировку на время обращения к модели.
pub(super) fn edit(core: &Arc<Core>, p: &Json) -> Result<Json, String> {
    let id = p.get("id").as_str().ok_or(STALE)?;
    let mode = p.get("mode").as_str().unwrap_or("get");
    let (token, previous) = {
        let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
        let w = ws.works.iter().find(|w| w.id == id).ok_or(STALE)?;
        let token = card_token(core, &ws, w);
        if (mode != "get" || !p.get("review_token").is_null())
            && p.get("review_token").as_str() != Some(&token)
        {
            return Err(STALE.into());
        }
        let o = ws.outcomes.get(id).ok_or(STALE)?;
        (token, o.feedback.clone())
    };
    let template = || core.feedback_template(id).ok_or(STALE);
    let text = match mode {
        "ai" => super::extras::feedback_ai(core, id)?,
        "template" => template()?,
        "get" if previous.trim().is_empty() => template()?,
        "get" => previous.clone(),
        "save" => p
            .get("text")
            .as_str()
            .ok_or("Нет текста отзыва.")?
            .to_owned(),
        _ => return Err("Неизвестная команда для отзыва.".into()),
    };
    let before = if mode == "save" && previous.trim().is_empty() {
        template()?
    } else {
        previous
    };
    let mut ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    check_card(core, &ws, id, &token)?;
    let reply = Json::obj().with("id", id).with("text", text.as_str());
    if mode != "save" {
        return Ok(reply.with("review_token", token));
    }
    if ws.run_originals.contains_key(id) {
        return Err("Дождитесь окончания проверки работы и откройте карточку заново.".into());
    }
    let old = std::mem::replace(
        &mut ws.outcomes.get_mut(id).ok_or(STALE)?.feedback,
        text.clone(),
    );
    if let Err(e) = core.write_session_locked(&ws) {
        ws.outcomes.get_mut(id).ok_or(STALE)?.feedback = old;
        return Err(e);
    }
    let w = ws.works.iter().find(|w| w.id == id).ok_or(STALE)?;
    let next = card_token(core, &ws, w);
    let code = core
        .set_for_work(&ws, w)
        .map(|s| s.topic())
        .unwrap_or_default();
    let student = format!("{} {}", w.student, core.authors(&ws, w).0.join(" "));
    drop(ws);
    super::lessons::remarks_learn(&core.data_dir, &code, &text, &before, &student);
    Ok(reply.with("review_token", next))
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
        if !w.unavailable.is_empty() { return Err(w.unavailable.clone()); }
        let grade = o
            .journal_grade()
            .ok_or("Оценка не подтверждена. Сверьте работу в карточке и обновите ведомость.")?;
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
            .with("source", w.name.as_str())
            .with(
                "version",
                digest(&format!("{}:{}", w.submission_id, w.revision)),
            )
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
    use crate::engine::{
        api::dispatch,
        http::{HttpClient, HttpResponse, StdHttp},
    };

    struct DraftModel;
    impl HttpClient for DraftModel {
        fn request(
            &self,
            _: &str,
            _: &str,
            _: &[(String, String)],
            _: Option<&str>,
            _: u64,
        ) -> Result<HttpResponse, String> {
            Ok(HttpResponse { status: 200, body: r#"{"choices":[{"message":{"content":"Черновик модели только для этой работы. Прежде чем сохранять, проверьте его."}}]}"#.into() })
        }
    }

    #[test]
    fn model_draft_does_not_replace_saved_feedback_or_enter_pdf() {
        let root = std::env::temp_dir().join(format!("pv-feedback-draft-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let core = Core::new(root.clone(), Arc::new(DraftModel), Arc::new(|_, _| {}));
        let paths = ["Первый", "Второй"].map(|s| {
            let path = root.join(format!("{s}.txt"));
            fs::write(&path, format!("Пример решения. {s} файл.")).unwrap();
            path.to_string_lossy().to_string()
        });
        assert!(core.add_works(&paths, None, "М1").is_empty());
        {
            let mut s = core.settings.lock().unwrap();
            s.set("active_provider", "fixture");
            s.set(
                "providers",
                vec![Json::obj()
                    .with("id", "fixture")
                    .with("kind", "openai")
                    .with("base_url", "http://127.0.0.1:1234/v1")
                    .with("model", "fixture")],
            );
        }
        let ids = {
            let mut ws = core.ws.lock().unwrap();
            let ids = ws.works.iter().map(|w| w.id.clone()).collect::<Vec<_>>();
            for (i, w) in ws.works.iter_mut().enumerate() {
                w.student = format!("Образцов {i}");
                w.confirmed_student = true;
            }
            ids
        };
        let pick = Json::obj().with("id", ids[0].as_str());
        let set_grade = |p: &Json| dispatch(&core, "set_override", &p.to_string());
        set_grade(&pick.clone().with("grade", 4.7)).unwrap();
        for bad in [
            Json::from(""),
            Json::from("4abc"),
            Json::from(1.9),
            Json::from(5.01),
            Json::from(4.567),
        ] {
            assert!(set_grade(&pick.clone().with("grade", bad)).is_err());
        }
        assert!(set_grade(&pick).is_err());
        assert!(set_grade(&pick.clone().with("grade", 5).with("violation", "?")).is_err());
        assert_eq!(
            core.ws.lock().unwrap().outcomes[&ids[0]].override_grade,
            Some(4.7)
        );

        let first = edit(&core, &pick).unwrap();
        let save = pick
            .clone()
            .with("mode", "save")
            .with("text", "Исправьте подпись к рисунку.");
        assert!(edit(&core, &save).is_err());
        let save = save.with("review_token", first.get("review_token").clone());
        let saved = edit(&core, &save).unwrap();
        assert!(edit(&core, &save).is_err());
        let review = pick
            .clone()
            .with("review_token", saved.get("review_token").clone());
        let file = root.join("session.json");
        let before = fs::read(&file).unwrap();
        let draft = edit(&core, &review.clone().with("mode", "ai")).unwrap();
        assert!(draft.get("text").str_or("").contains("Черновик модели"));
        assert_eq!(fs::read(&file).unwrap(), before);
        assert_eq!(edit(&core, &review).unwrap(), saved);
        let packet = packet(&core, &Json::obj().with("ids", vec![ids[0].clone()]))
            .unwrap()
            .to_string();
        assert!(packet.contains("Исправьте подпись") && !packet.contains("Черновик модели"));

        let write = review
            .clone()
            .with("mode", "save")
            .with("text", draft.get("text").clone());
        assert!(edit(&core, &write.clone().with("id", ids[1].as_str())).is_err());
        assert!(core.ws.lock().unwrap().outcomes[&ids[1]]
            .feedback
            .is_empty());
        core.ws
            .lock()
            .unwrap()
            .outcomes
            .get_mut(&ids[0])
            .unwrap()
            .llm = Json::obj().with("summary", "Другой разбор");
        assert!(edit(&core, &write).is_err());
        assert!(set_grade(&review.with("grade", 5)).is_err());
        assert_eq!(fs::read(&file).unwrap(), before);
        set_grade(&pick.with("grade", Json::Null)).unwrap();
        assert_eq!(
            core.ws.lock().unwrap().outcomes[&ids[0]].override_grade,
            None
        );
        fs::remove_dir_all(&root).unwrap();
    }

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
        {
            let mut ws = core.ws.lock().unwrap();
            ws.works[0].submission_id.push('x');
        }
        assert!(save(&core, &request).unwrap_err().contains("Изменились"));
        core.ws.lock().unwrap().works[0].submission_id.pop();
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
