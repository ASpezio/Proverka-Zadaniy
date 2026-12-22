//! Импорт работ в два шага. Разбор никогда не запускает Word/Access, не добавляет
//! работ и не создаёт кэши страниц. При подтверждении путь сам по себе не даёт
//! права добавить файл: проверяем исходный набор и отпечатки прочитанных байтов.
use super::{
    core::{self, ext_of, file_name, parent_name, Core, Outcome, Work},
    detect,
    json::Json,
    operations::digest,
    roster, text, vault,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

const LIMIT: usize = 1500;
const STALE: &str = "После разбора изменились файлы или список работ. Откройте папку заново.";

fn files(core: &Core, roots: &[String]) -> Result<(Vec<String>, Vec<String>), String> {
    let mut seen = HashSet::new();
    let mut skipped = Vec::new();
    let mut candidates = Vec::new();
    let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    let key = |p: &str| {
        if cfg!(windows) {
            p.replace('/', "\\").to_lowercase()
        } else {
            p.to_owned()
        }
    };
    for w in &ws.works {
        for path in std::iter::once(&w.path).chain(&w.sources) {
            seen.insert(key(path));
        }
    }
    drop(ws);
    for (p, _) in Core::expand(roots) {
        let name = file_name(&p);
        let low = name.to_lowercase();
        if !core::SUPPORTED.contains(&ext_of(&p).as_str())
            || name.starts_with("~$")
            || (!p.contains("_assignsubmission_")
                && (low.contains("ведомост")
                    || low.contains("_ответы")
                    || low.starts_with("ответы")))
        {
            skipped.push(format!("{name} — служебный или неподдерживаемый файл"));
        } else if !seen.insert(key(&p)) {
            skipped.push(format!("{name} — уже добавлен"));
        } else {
            candidates.push(p);
        }
        if candidates.len() + skipped.len() > LIMIT {
            return Err(format!(
                "Больше {LIMIT} файлов. Разделите папку на несколько партий."
            ));
        }
    }
    Ok((candidates, skipped))
}

fn file_kind(path: &str) -> &'static str {
    match ext_of(path).as_str() {
        "accdb" | "mdb" => "access",
        _ => detect::file_kind(path),
    }
}

fn ids(row: &Json) -> (String, String, String, String) {
    (
        row.get("group").str_or(""),
        row.get("student").str_or(""),
        row.get("semester").str_or(""),
        row.get("code").str_or(""),
    )
}

fn predict(core: &Core, path: &str, p: &Json) -> Result<Json, String> {
    let bytes = vault::read_document(path).map_err(|e| e.to_string())?;
    let ex = core::extract_safe(path, &bytes)?;
    let name = file_name(path);
    let parent = parent_name(path);
    let mut group = p.get("group").str_or("").trim().to_owned();
    let mut warnings = Vec::new();
    if ex.marked.trim().is_empty() && !ex.needs_images && !ex.needs_pdf {
        warnings.push(
            ex.notes
                .first()
                .cloned()
                .unwrap_or_else(|| "Проверьте, читается ли файл".into()),
        );
    }
    let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    let mut w = Work {
        path: path.into(),
        name: name.clone(),
        visible: core::work_text(path, &bytes, &ex),
        hash: core::fnv(&bytes),
        ..Default::default()
    };
    w.select_assignment(p);
    if ws.sets.is_empty() {
        w.free_note.get_or_insert_with(String::new);
    }
    let file_code = text::find_work_code(&name).or_else(|| text::find_work_code(&parent));
    {
        let j = core.journal.lock().unwrap_or_else(|e| e.into_inner());
        if group.is_empty() {
            // Группа/Фамилия/отчёт.docx → группа, а не фамилия.
            group = Path::new(path)
                .ancestors()
                .skip(1)
                .take(3)
                .filter_map(|d| d.file_name()?.to_str())
                .find(|g| j.rosters.contains_key(*g) || j.groups.iter().any(|a| a.name == *g))
                .unwrap_or(&parent)
                .to_owned();
        }
        let roster = j.rosters.get(&group).map(Vec::as_slice).unwrap_or_default();
        let variant =
            text::find_variant_in_name(&name).or_else(|| text::find_variant_word(&w.visible));
        let moodle =
            super::moodle::parse_name(&name).or_else(|| super::moodle::parse_name(&parent));
        let (who, in_group) = if let Some((student, _)) = moodle {
            (j.find_student(&group, &student).unwrap_or(student), true)
        } else {
            let head = w.visible.lines().take(3).collect::<Vec<_>>().join(" ");
            let words = roster::tokens(&format!("{name} {parent}"));
            let body = roster::tokens(&head);
            let mentions = roster
                .iter()
                .filter(|n| {
                    roster::mentioned(n, roster, &body) && !roster::mentioned(n, roster, &words)
                })
                .map(String::as_str)
                .collect::<Vec<_>>();
            if !mentions.is_empty() {
                warnings.push(format!(
                    "В тексте упомянуты: {}. Проверьте авторов",
                    mentions.join(", ")
                ));
            }
            let hits: Vec<_> = roster
                .iter()
                .filter(|n| roster::mentioned(n, roster, &words))
                .collect();
            let mut surnames = HashSet::new();
            let twin = roster
                .iter()
                .filter_map(|n| n.split_whitespace().next())
                .map(|x| x.to_lowercase())
                .any(|n| name.to_lowercase().contains(&n) && !surnames.insert(n));
            if hits.len() > 1 || twin {
                warnings.push("Несколько возможных авторов".to_string());
            }
            if let [n] = hits.as_slice() {
                ((*n).clone(), true)
            } else {
                let f = j.student_for(&group, &name, variant.as_deref());
                let d = j.student_for(&group, &parent, None);
                if !f.1 && d.1 {
                    d
                } else {
                    f
                }
            }
        };
        if !in_group || who.is_empty() {
            warnings.push("Уточните ФИО".into());
        }
        if group.is_empty() || (p.get("group").str_or("").is_empty() && roster.is_empty()) {
            warnings.push("Проверьте группу".into());
        }
        w.student = who;
    }
    w.group = group.clone();
    // Явный семестр — строгая граница. Если ни одного набора без семестра
    // нет и семестр ещё не выбран, показываем уникальную подсказку, не угадываем при ничьей.
    if w.assignment.is_none()
        && !w.free_check()
        && w.semester.is_empty()
        && !ws.sets.iter().any(|s| s.semester.is_empty())
    {
        let terms: HashSet<_> = ws
            .sets
            .iter()
            .filter(|s| file_code.as_ref().is_none_or(|x| x == &s.code))
            .map(|s| s.semester.clone())
            .collect();
        if terms.len() == 1 {
            w.semester = terms.into_iter().next().unwrap_or_default();
        } else {
            warnings.push("Уточните семестр".into());
        }
    }
    let code = if w.free_check() {
        "__free".to_string()
    } else {
        let program = core.program_of(&w.group);
        let plausible: Vec<_> = ws
            .sets
            .iter()
            .filter(|s| s.semester == w.semester && core.set_fits(s, &w.group, &program))
            .collect();
        if w.assignment.is_none() && text::find_work_code(&name).is_none() {
            if let Some(s) = file_code
                .as_ref()
                .and_then(|c| plausible.iter().find(|s| &s.code == c))
            {
                w.assignment = Some(s.id.clone());
            }
        }
        let set = core.set_for_work(&ws, &w);
        if set.is_none()
            || p.get("code").str_or("").is_empty()
                && (plausible.is_empty()
                    || file_code.as_ref().map_or(plausible.len() != 1, |c| {
                        plausible.iter().filter(|s| &s.code == c).count() != 1
                    }))
        {
            warnings.push("Проверьте задание".into());
        }
        set.map(|s| s.id.clone()).unwrap_or_default()
    };
    Ok(Json::obj()
        .with("name", name)
        .with("path", path)
        .with("group", group)
        .with("student", w.student)
        .with("code", code)
        .with("semester", w.semester)
        .with("kind", file_kind(path))
        .with("hash", digest(&bytes))
        .with("warnings", warnings))
}

pub(super) fn plan(core: &Core, p: &Json) -> Result<Json, String> {
    if vault::is_locked_in(&core.data_dir) {
        return Err("Откройте хранилище".into());
    }
    let paths = p.get("paths").str_list();
    let check_authors = p.get("review_authors").bool_or(false)
        && core
            .journal
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .rosters
            .get(&p.get("group").str_or(""))
            .is_some_and(|r| r.len() > 1);
    if paths.len() == 1
        && Path::new(&paths[0]).is_file()
        && !p.get("force").bool_or(false)
        && !check_authors
    {
        return Ok(Json::obj().with("single", true));
    }
    let (all, mut skipped) = files(core, &paths)?;
    let mut rows = Vec::new();
    for path in &all {
        match predict(core, path, p) {
            Ok(row) => rows.push(row),
            Err(e) => skipped.push(format!("{}: {e}", file_name(path))),
        }
    }
    // Сохраняем подбор фото/файлов с общим именем. Разные имена Word +
    // Excel + Access + Draw.io + PowerPoint объединяем лишь при однозначном совпадении и одном файле каждого вида.
    let ready = rows
        .iter()
        .map(|r| r.get("path").str_or(""))
        .collect::<Vec<_>>();
    let (_, groups) = core::group_pages(&ready, &paths);
    for (i, row) in rows.iter_mut().enumerate() {
        row.set("bundle", i);
    }
    let mut buckets: BTreeMap<_, Vec<usize>> = BTreeMap::new();
    for (i, row) in rows.iter().enumerate() {
        if row.get("warnings").as_arr().is_empty()
            && matches!(row.get("kind").as_str(), Some("word" | "excel" | "access" | "drawio" | "powerpoint"))
            && row.get("code").as_str() != Some("__free")
        {
            buckets.entry(ids(row)).or_default().push(i);
        }
    }
    for seq in buckets.values() {
        let kinds: HashSet<_> = seq
            .iter()
            .map(|&i| rows[i].get("kind").str_or(""))
            .collect();
        if kinds.len() == seq.len() && kinds.len() > 1 {
            for i in seq {
                rows[*i].set("bundle", seq[0]);
            }
        }
    }
    let index: HashMap<_, _> = ready
        .iter()
        .enumerate()
        .map(|(i, path)| (path, i))
        .collect();
    for (main, extra) in groups {
        let i = index[&main];
        for other in extra {
            let j = index[&other];
            let unnamed_image = rows[j].get("kind").as_str() == Some("image")
                && !rows[j].get("warnings").as_arr().is_empty();
            if ids(&rows[i]) != ids(&rows[j]) && !unnamed_image {
                continue;
            }
            for k in ["group", "student", "semester", "code", "bundle"] {
                let v = rows[i].get(k).clone();
                rows[j].set(k, v);
            }
        }
    }
    let mut rosters = Json::obj();
    let journal = core.journal.lock().unwrap_or_else(|e| e.into_inner());
    for row in &rows {
        let group = row.get("group").str_or("");
        if rosters.get(&group).is_null() {
            if let Some(names) = journal.rosters.get(&group) {
                rosters.set(&group, names.clone());
            }
        }
    }
    drop(journal);
    let revision = super::operations::revision(core, "import_planned", p)?;
    Ok(Json::obj()
        .with("revision", revision)
        .with("rows", rows)
        .with("skipped", skipped)
        .with("rosters", rosters))
}

fn checked(row: &Json) -> Result<(String, Vec<u8>), String> {
    let path = row.get("path").str_or("");
    let b = vault::read_document(&path).map_err(|e| format!("{}: {e}", file_name(&path)))?;
    if row.get("hash").str_or("") != digest(&b) {
        return Err(STALE.into());
    }
    Ok((path, b))
}

pub(super) fn apply(core: &Core, p: &Json) -> Result<Json, String> {
    let paths = p.get("paths").str_list();
    let mut available: HashSet<_> = files(core, &paths)?.0.into_iter().collect();
    let mut groups: BTreeMap<i64, Vec<&Json>> = BTreeMap::new();
    let mut fresh = Vec::new();
    {
        let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
        for row in p.get("rows").as_arr() {
            if !available.remove(&row.get("path").str_or("")) {
                return Err(STALE.into());
            }
            if row.get("student").str_or("").trim().is_empty()
                || row.get("group").str_or("").trim().is_empty()
            {
                return Err("Укажите студента и группу для каждой выбранной работы.".into());
            }
            let code = row.get("code").str_or("");
            if code.is_empty() {
                return Err("Укажите задание или выберите «Без задания».".into());
            }
            if code != "__free" {
                let selection = Json::obj()
                    .with("semester", row.get("semester").str_or(""))
                    .with("code", code);
                Core::check_work_selection(&ws, &selection, "")?;
            }
            let bundle = row.get("bundle").i64_or(-1);
            if bundle < 0 {
                return Err("Неверная связь файлов.".into());
            }
            groups.entry(bundle).or_default().push(row);
        }
    }
    if groups.is_empty() {
        return Err("Нет файлов для импорта.".into());
    }
    for rows in groups.values_mut() {
        if rows.iter().any(|r| {
            ids(r) != ids(rows[0])
                || r.get("partner").str_or("") != rows[0].get("partner").str_or("")
        }) {
            return Err(
                "Одна работа не может иметь разные ФИО, группу, семестр или задание.".into(),
            );
        }
        if rows
            .iter()
            .filter(|r| file_kind(&r.get("path").str_or("")) == "access")
            .count()
            > 1
        {
            return Err(
                "Для одной проверки выберите только одну базу Access. Остальные файлы разделите."
                    .into(),
            );
        }
        rows.sort_by_key(|r| match file_kind(&r.get("path").str_or("")) {
            "word" => 0,
            "pdf" => 1,
            "excel" => 2,
            "access" => 3,
            "image" => 5,
            _ => 4,
        });
        let row = rows[0];
        let (group, student, semester, code) = ids(row);
        let selection = Json::obj()
            .with("semester", semester)
            .with("free_check", code == "__free")
            .with("code", code)
            .with("free_note", p.get("free_note").str_or(""));
        let (path, bytes) = checked(row)?;
        let mut work = core.load_work(
            &path,
            &bytes,
            group.trim().to_string(),
            None,
            Some(&selection),
        )?;
        work.student = student.trim().to_owned();
        // Даже неизменённая одиночная строка прошла сверку в окне импорта.
        // Остальные фамилии из текста не являются подтверждёнными авторами.
        work.confirmed_student = true;
        {
            let journal = core.journal.lock().unwrap_or_else(|e| e.into_inner());
            let primary = journal.author(&work.group, &work.student);
            work.approved_authors.push(primary);
            let partner = row.get("partner").str_or("");
            if !partner.is_empty() {
                if !row.get("confirmed").bool_or(false)
                    || !journal
                        .rosters
                        .get(&work.group)
                        .is_some_and(|list| list.contains(&partner))
                    || journal.find_student(&work.group, &work.student).as_ref() == Some(&partner)
                {
                    return Err(
                        "Проверьте соавтора: выберите другого студента из списка этой группы."
                            .into(),
                    );
                }
                work.approved_authors
                    .push(journal.author(&work.group, &partner));
            }
        }
        for src in &rows[1..] {
            let (path, bytes) = checked(src)?;
            core.attach_one(&mut work, &path, &bytes)?;
        }
        core.finish_bundle(&mut work);
        fresh.push(work);
    }
    let added = fresh.iter().map(|w| w.id.clone()).collect::<Vec<_>>();
    {
        let mut ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
        for work in fresh {
            ws.outcomes.insert(
                work.id.clone(),
                Outcome {
                    status: "pending".into(),
                    ..Default::default()
                },
            );
            ws.works.push(work);
        }
        ws.works.sort_by(|a, b| {
            a.group
                .cmp(&b.group)
                .then(core::natural_key(&a.name).cmp(&core::natural_key(&b.name)))
        });
    }
    core.compute_plagiarism();
    core.try_save_session()?;
    Ok(core
        .state_json()
        .with("added_ids", added)
        .with("added_files", p.get("rows").as_arr().len()))
}
