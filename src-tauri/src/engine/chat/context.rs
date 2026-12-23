use super::*;
use crate::engine::{
    assign::AssignmentSet,
    core::{Work, Workspace},
    feedback,
};
use std::collections::BTreeSet;

#[derive(Clone, Debug)]
pub(super) struct Target {
    pub alias: String,
    pub id: String,
    pub revision: String,
    pub label: String,
}
#[derive(Clone, Debug)]
pub(super) struct Source {
    pub id: String,
    pub label: String,
    pub text: String,
    pub kind: String,
    pub local: Json,
}
pub(super) struct Context {
    pub sources: Vec<Source>,
    pub targets: Vec<Target>,
    pub notes: Vec<String>,
}

fn shorten(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
pub(super) fn work_revision(core: &Core, ws: &Workspace, w: &Work) -> String {
    let st = core.settings();
    let rubric = core.rubric_for(ws, w);
    let mut stamp = Json::obj()
        .with("card", feedback::card_token(core, ws, w))
        .with("tags", w.review_tags.clone())
        .with(
            "check_id",
            ws.outcomes.get(&w.id).map(|o| o.chat_check_id.clone()),
        )
        .with(
            "rubric",
            rubric
                .items
                .iter()
                .map(|r| {
                    Json::obj()
                        .with("name", &r.name)
                        .with("max", r.max)
                        .with("desc", &r.desc)
                })
                .collect::<Vec<_>>(),
        )
        .with(
            "thresholds",
            vec![
                Json::from(rubric.p3),
                Json::from(rubric.p4),
                Json::from(rubric.p5),
            ],
        )
        .with("global_instruction", st.get("extra_instructions").clone());
    if let Some(set) = core.set_for_work(ws, w) {
        stamp.set("assignment", digest(&format!("{:?}", set)));
        stamp.set(
            "instruction",
            st.get("set_instructions").get(&set.id).clone(),
        );
    }
    digest(&stamp.to_string())
}
fn add(sources: &mut Vec<Source>, label: String, text: String, kind: &str, local: Json) {
    sources.push(Source {
        id: format!("S{}", sources.len() + 1),
        label,
        text,
        kind: kind.into(),
        local,
    });
}
fn task_text(set: &AssignmentSet) -> String {
    let mut out = format!(
        "Задание {} {}. Семестр {}.\nОбщие ответы: {}\n",
        set.code,
        set.title,
        set.semester,
        shorten(&set.general_key, 3000)
    );
    for (id, v) in set.variants.iter().take(12) {
        out.push_str(&format!(
            "\nВариант {}\nУсловие: {}\nЭталон: {}\n",
            id,
            shorten(&v.task_visible, 5000),
            shorten(&v.key, 5000)
        ));
        if out.chars().count() > 25000 {
            out.push_str("\nЧасть вариантов не включена.");
            break;
        }
    }
    out
}
pub(super) fn entities(core: &Core, p: &Json) -> Result<Json, String> {
    let query = p.get("query").str_or("").to_lowercase();
    let matches = |label: &str| {
        query
            .split_whitespace()
            .all(|q| label.to_lowercase().contains(q))
    };
    let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    let mut items = Vec::new();
    let mut push = |v: Json| {
        if items.len() < 200 && matches(&v.get("label").str_or("")) {
            items.push(v);
        }
    };
    for w in &ws.works {
        let set = core.set_for_work(&ws, w);
        let student = core.authors(&ws, w).0.join(" и ");
        let label = format!(
            "{} · {} · {} · {} · {}",
            student,
            set.map(|s| s.code.as_str()).unwrap_or("Без задания"),
            w.group,
            w.semester,
            w.name
        );
        push(
            Json::obj()
                .with("kind", "work")
                .with("id", &w.id)
                .with("label", label)
                .with("group", &w.group)
                .with("semester", &w.semester),
        );
    }
    for s in &ws.sets {
        push(
            Json::obj()
                .with("kind", "assignment")
                .with("id", &s.id)
                .with(
                    "label",
                    format!("{} · {} · {} · {}", s.code, s.title, s.scope, s.semester),
                )
                .with("semester", &s.semester),
        );
    }
    let mut groups = BTreeSet::new();
    for w in &ws.works {
        if !w.group.is_empty() {
            groups.insert(w.group.clone());
        }
    }
    let mut people = BTreeSet::new();
    for w in &ws.works {
        for name in core.authors(&ws, w).0 {
            if !name.is_empty() {
                people.insert((w.group.clone(), name));
            }
        }
    }
    let j = core.journal.lock().unwrap_or_else(|e| e.into_inner());
    groups.extend(j.groups.iter().map(|g| g.name.clone()));
    groups.extend(j.rosters.keys().cloned());
    for (g, students) in &j.rosters {
        for name in students {
            people.insert((g.clone(), name.clone()));
        }
    }
    for (g, n) in people {
        push(
            Json::obj()
                .with("kind", "student")
                .with("id", &n)
                .with("group", &g)
                .with("label", format!("{} · {}", n, g)),
        );
    }
    for g in groups {
        push(
            Json::obj()
                .with("kind", "group")
                .with("id", &g)
                .with("label", &g)
                .with("group", &g),
        );
    }
    Ok(Json::obj().with("items", items))
}
fn project_files<'a>(
    paths: impl Iterator<Item = (&'a str, &'a str)>,
    notes: &mut Vec<String>,
) -> String {
    let mut out = String::new();
    for (name, path) in paths.take(12) {
        match super::super::vault::read_document(path)
            .ok()
            .and_then(|bytes| super::visible::project(name, &bytes).ok())
            .flatten()
        {
            Some(t) => {
                out.push_str(&shorten(&t, 16000));
                out.push_str("\n\n");
            }
            None => {
                notes.push("Файл пропущен: безопасное извлечение видимых данных недоступно.".into())
            }
        }
    }
    out
}
fn project_assignment(ws: &Workspace, set: &AssignmentSet, notes: &mut Vec<String>) -> String {
    let mut out = String::new();
    for d in ws
        .tasks
        .iter()
        .filter(|d| {
            d.set_id() == set.id
                && (super::visible::sensitive_format(&d.name)
                    || super::visible::sensitive_format(&d.path))
        })
        .take(12)
    {
        let result = super::super::vault::read_document(&d.path)
            .ok()
            .and_then(|b| {
                // A task references the ingested revision, not an arbitrary replacement
                // that happens to share a basename. Never open set.files (display names).
                super::visible::reject_nested_office(&d.path, &b).ok()?;
                if core::extract_safe(&d.path, &b).ok()?.marked != d.marked {
                    return None;
                }
                super::visible::project(&d.name, &b).ok().flatten()
            });
        if let Some(t) = result {
            out.push_str(&shorten(&t, 16000));
            out.push_str("\n\n");
        } else {
            notes.push(
                "Условие или эталон пропущены: безопасный снимок недоступен либо файл изменился."
                    .into(),
            );
        }
    }
    out
}
fn affected_assignment(ws: &Workspace, set: &AssignmentSet) -> bool {
    ws.tasks.iter().any(|d| {
        d.set_id() == set.id
            && (super::visible::sensitive_format(&d.name)
                || super::visible::sensitive_format(&d.path))
    })
}
pub(super) fn build(
    core: &Arc<Core>,
    thread: &str,
    refs: &[Json],
    attachments: &[String],
    budget: usize,
    off_device: bool,
) -> Result<Context, String> {
    if refs.len() > 12 || attachments.len() > 8 {
        return Err("Можно выбрать до 12 ссылок и 8 файлов".into());
    }
    let mut c = Context {
        sources: vec![],
        targets: vec![],
        notes: vec![],
    };
    let journal_allowed =
        !cfg!(feature = "checking-only") && core.app_mode() == super::super::app_mode::Mode::Full;
    // Freeze work selections; UI label/path never used as an identifier.
    let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    let mut work_ids = BTreeSet::new();
    #[cfg(not(feature = "checking-only"))]
    let mut journal_queries = vec![];
    for r in refs {
        let id = r.get("id").str_or("");
        match r.get("kind").as_str() {
            Some("work") => {
                let w = ws
                    .works
                    .iter()
                    .find(|w| {
                        if let Some(s) = r.get("submission_id").as_str() {
                            w.submission_id == s
                        } else {
                            w.id == id
                        }
                    })
                    .ok_or("Работа больше не доступна. Выберите её заново.")?;
                if !r.get("revision").is_null() && r.get("revision").as_str() != Some(&w.revision) {
                    return Err(
                        "Открыта архивная версия работы. Создайте новый диалог для текущих данных."
                            .into(),
                    );
                }
                if r.get("status").as_str().is_some_and(|s| s != "live") {
                    return Err("Объект не привязан к текущим данным".into());
                }
                work_ids.insert(w.id.clone());
            }
            Some("assignment") => {
                let s = ws
                    .sets
                    .iter()
                    .find(|s| s.id == id)
                    .ok_or("Задание отсутствует.")?;
                let sensitive = off_device && affected_assignment(&ws, s);
                let mut text = if sensitive {
                    c.notes.push("Для внешней модели показаны только видимые данные таблиц/презентаций задания; скрытое содержимое и прежняя извлечённая рубрика не передаются.".into());
                    project_assignment(&ws, s, &mut c.notes)
                } else {
                    task_text(s)
                };
                let instruction = core
                    .settings()
                    .get("set_instructions")
                    .get(&s.id)
                    .str_or("");
                if !instruction.is_empty() {
                    text.push_str(&format!(
                        "\nИнструкция задания: {}",
                        shorten(&instruction, 4000)
                    ));
                }
                let mut count = 0usize;
                let mut checked = 0usize;
                let mut sum = 0.0;
                let mut graded = 0usize;
                for w in &ws.works {
                    if core.set_for_work(&ws, w).map(|a| a.id.as_str()) == Some(s.id.as_str()) {
                        count += 1;
                        if let Some(o) = ws.outcomes.get(&w.id) {
                            if o.status == "done" {
                                checked += 1;
                            }
                            if let Some(g) = o.final_grade() {
                                sum += g;
                                graded += 1;
                            }
                        }
                    }
                }
                text.push_str(&format!("\nСтатистика загруженных работ по этому набору: всего {count}, завершены {checked}, с итоговой оценкой {graded}; средняя итоговая оценка {}. Это не средняя оценка журнала.",if graded==0{"не определена".into()}else{format!("{:.2}",sum/graded as f64)}));
                add(
                    &mut c.sources,
                    format!("Задание {} · {}", s.code, s.title),
                    text,
                    "assignment",
                    Json::obj().with("kind", "assignment").with("id", &s.id),
                );
            }
            Some("student") | Some("group") => {
                let is_student = r.get("kind").as_str() == Some("student");
                let group = if is_student {
                    r.get("group").str_or("")
                } else {
                    id.clone()
                };
                if group.is_empty() {
                    return Err("Уточните группу".into());
                }
                // For statistics, retain scope; do not infer missing grades, debt rules or causes.
                let mut entries = Vec::new();
                {
                    let j = core.journal.lock().unwrap_or_else(|e| e.into_inner());
                    j.ensure_readable()?;
                    if !j.groups.iter().any(|g| g.name == group)
                        && !j.rosters.contains_key(&group)
                        && !ws.works.iter().any(|w| w.group == group)
                    {
                        return Err("Группа отсутствует".into());
                    }
                    for e in j.entries.iter().filter(|e| {
                        journal_allowed && e.group == group && (!is_student || e.student == id)
                    }) {
                        if !r.get("semester").str_or("").is_empty()
                            && j.topic(&group, &e.code).semester != r.get("semester").str_or("")
                        {
                            continue;
                        }
                        let t = j.topic(&group, &e.code);
                        if !r.get("subject").str_or("").is_empty()
                            && t.subject != r.get("subject").str_or("")
                        {
                            continue;
                        }
                        entries.push(
                            Json::obj()
                                .with("student", &e.student)
                                .with("code", &e.code)
                                .with("subject", t.subject)
                                .with("semester", t.semester)
                                .with("grade", e.grade),
                        );
                        if entries.len() >= 200 {
                            c.notes.push("Показано не более 200 записей журнала; полная статистика может отличаться.".into());
                            break;
                        }
                    }
                }
                if journal_allowed {
                    add(
                        &mut c.sources,
                        if is_student {
                            format!("Студент {} · {}", id, group)
                        } else {
                            format!("Группа {}", group)
                        },
                        format!(
                            "Записи журнала (пустая оценка не означает автоматически долг): {}",
                            Json::Arr(entries).to_string()
                        ),
                        "journal",
                        Json::obj(),
                    );
                } else {
                    c.notes
                        .push("В текущем режиме данные журнала не подключаются к чату.".into());
                }
                #[cfg(not(feature = "checking-only"))]
                if journal_allowed {
                    journal_queries.push((
                        group.clone(),
                        is_student.then(|| id.clone()),
                        r.get("semester").str_or(""),
                        r.get("subject").str_or(""),
                    ));
                }
                let mut candidates = Vec::new();
                for w in ws.works.iter().filter(|w| w.group == group) {
                    if is_student && !core.authors(&ws, w).0.iter().any(|n| n == &id) {
                        continue;
                    }
                    if !r.get("semester").str_or("").is_empty()
                        && w.semester != r.get("semester").str_or("")
                    {
                        continue;
                    }
                    if !r.get("subject").str_or("").is_empty() {
                        let Some(set) = core.set_for_work(&ws, w) else {
                            continue;
                        };
                        let j = core.journal.lock().unwrap_or_else(|e| e.into_inner());
                        if j.topic(&group, &set.topic()).subject != r.get("subject").str_or("") {
                            continue;
                        }
                    }
                    candidates.push(w.id.clone());
                    if candidates.len() > 40 {
                        break;
                    }
                }
                if candidates.len() + work_ids.len() > 40 {
                    c.notes.push("В группе слишком много работ для автоматического разбора каждой. Доступна статистика журнала; для изменения выберите конкретные работы.".into());
                } else {
                    work_ids.extend(candidates);
                }
            }
            _ => return Err("Неизвестный вид ссылки".into()),
        }
    }
    if work_ids.len() > 40 {
        return Err(
            "В выборке больше 40 работ. Выберите отдельные работы или более узкую группу.".into(),
        );
    }
    for id in work_ids {
        let w = ws
            .works
            .iter()
            .find(|w| w.id == id)
            .ok_or("Работа отсутствует")?;
        if w.needs_pdf || !w.pending_pdf.is_empty() {
            c.notes
                .push("Одна из работ ещё обрабатывается: PDF не прочитан полностью".into())
        }
        // Verify current source before creating approval snapshot.
        w.require_current()?;
        let alias = format!("W{}", c.targets.len() + 1);
        let display = format!(
            "{} · {} · {}",
            core.authors(&ws, w).0.join(" и "),
            w.group,
            w.name
        );
        c.targets.push(Target {
            alias: alias.clone(),
            id: w.id.clone(),
            revision: work_revision(core, &ws, w),
            label: display.clone(),
        });
        let affected = off_device
            && (super::visible::sensitive_format(&w.name)
                || super::visible::sensitive_format(&w.path)
                || w.sources
                    .iter()
                    .any(|p| super::visible::sensitive_format(p)));
        let assignment_affected = off_device
            && core
                .set_for_work(&ws, w)
                .is_some_and(|s| affected_assignment(&ws, s));
        if affected || assignment_affected {
            c.notes.push("Для выбранной работы не передаются прежний отчёт, потенциально скрытые поля документов или цитаты из них. Для полной сверки выберите локальную модель.".into());
            let mut summary=format!("Работа {alias}; доступны только проверенные видимые фрагменты. Прежние замечания не переданы.");
            if let Some(o) = ws.outcomes.get(&w.id) {
                summary.push_str(&format!(
                    " Автоматическая оценка: {}; ручная: {}; разрешённая к записи в журнал: {}.",
                    Json::from(o.grade).to_string(),
                    Json::from(o.override_grade).to_string(),
                    Json::from(o.journal_grade()).to_string()
                ));
            }
            add(
                &mut c.sources,
                format!("{alias} · решение преподавателя"),
                summary,
                "review",
                Json::obj(),
            );
            let wr = Json::obj()
                .with("kind", "work")
                .with("id", &w.id)
                .with("submission_id", &w.submission_id)
                .with("revision", &w.revision);
            if affected {
                let projection = project_files(
                    std::iter::once((
                        if super::visible::sensitive_format(&w.name) {
                            w.name.as_str()
                        } else {
                            w.path.as_str()
                        },
                        w.path.as_str(),
                    ))
                    .chain(w.sources.iter().map(|p| (p.as_str(), p.as_str())))
                    .filter(|(name, _)| super::visible::sensitive_format(name)),
                    &mut c.notes,
                );
                add(
                    &mut c.sources,
                    format!("{alias} — видимый текст работы"),
                    projection,
                    "work_text",
                    wr,
                );
            } else {
                add(
                    &mut c.sources,
                    format!("{alias} — исходный текст работы"),
                    w.visible.chars().take(budget.min(100_000)).collect(),
                    "work_text",
                    wr,
                );
            }
            if assignment_affected {
                if let Some(set) = core.set_for_work(&ws, w) {
                    let projection = project_assignment(&ws, set, &mut c.notes);
                    add(
                        &mut c.sources,
                        format!("{alias} — видимый текст задания"),
                        projection,
                        "assignment",
                        Json::obj(),
                    );
                }
            }
            continue;
        }
        let mut text = format!("\nРезультаты работы {}\n", alias);
        if w.visible.trim().is_empty() {
            text.push_str("\nТекст не извлечён.")
        }
        if let Some(set) = core.set_for_work(&ws, w) {
            let scan = core.scan(&ws, w);
            let variant = scan.variant_used.clone().or(scan.variant_shown());
            if let Some(v) = variant
                .as_deref()
                .and_then(|id| set.variant(id))
                .or_else(|| {
                    if set.variants.len() == 1 {
                        set.variants.values().next()
                    } else {
                        None
                    }
                })
            {
                text.push_str(&format!(
                    "\nУсловие варианта: {}\nЭталон: {}\n",
                    shorten(&v.task_visible, 4500),
                    shorten(&v.key, 4500)
                ));
            } else {
                text.push_str("\nВариант задания не установлен однозначно.")
            }
            text.push_str(&format!("\nЗадание: {} · {}\n", set.code, set.title));
        }
        if let Some(set) = core.set_for_work(&ws, w) {
            let settings = core.settings();
            let instruction = settings.get("set_instructions").get(&set.id).str_or("");
            if !instruction.is_empty() {
                text.push_str(&format!(
                    "\nИнструкция задания: {}\n",
                    shorten(&instruction, 4000)
                ));
            }
        }
        let rubric = core.rubric_for(&ws, w);
        text.push_str(&format!(
            "\nРубрика: {}; пороги 5/4/3: {}/{}/{}\n",
            Json::Arr(
                rubric
                    .items
                    .iter()
                    .map(|x| Json::obj()
                        .with("name", &x.name)
                        .with("max", x.max)
                        .with("desc", &x.desc))
                    .collect()
            )
            .to_string(),
            rubric.p5,
            rubric.p4,
            rubric.p3
        ));
        if let Some(o) = ws.outcomes.get(&w.id) {
            text.push_str(&format!(
                "\nРезультат: {}\n",
                Json::obj()
                    .with("status", &o.status)
                    .with("ai", o.grade)
                    .with("teacher", o.override_grade)
                    .with("confirmed_for_journal", o.journal_grade())
                    .with("reasons", o.reasons.clone())
                    .with("review", o.review.clone())
                    .with("feedback", &o.feedback)
                    .with("rubric_result", o.llm.get("rubric").clone())
                    .with("tasks", o.llm.get("tasks").clone())
                    .with("errors", o.llm.get("errors").clone())
                    .to_string()
            ));
        }
        add(
            &mut c.sources,
            format!(
                "{} — отчёт проверки, условие и рубрика · {}",
                alias, display
            ),
            text,
            "review",
            Json::obj()
                .with("kind", "work")
                .with("id", &w.id)
                .with("submission_id", &w.submission_id)
                .with("revision", &w.revision),
        );
        // Keep exact work text itself as a separate quote source.
        add(
            &mut c.sources,
            format!("{} — исходный текст работы", alias),
            w.visible.chars().take(budget.min(100_000)).collect(),
            "work_text",
            Json::obj()
                .with("kind", "work")
                .with("id", &w.id)
                .with("submission_id", &w.submission_id)
                .with("revision", &w.revision),
        );
    }
    drop(ws);
    // Exact read-only debt/average values from the same calculation as the
    // main gradebook, never trust an LLM to infer debts from blank cells.
    #[cfg(not(feature = "checking-only"))]
    for (group, student, semester, subject) in journal_queries {
        let p = Json::obj()
            .with("f_semester", &semester)
            .with("f_subject", &subject);
        let view = super::super::api::journal_view(core, &p);
        if let Some(g) = view
            .get("groups")
            .as_arr()
            .iter()
            .find(|g| g.get("name").as_str() == Some(group.as_str()))
        {
            let rows = g
                .get("students")
                .as_arr()
                .iter()
                .filter(|r| {
                    student
                        .as_ref()
                        .is_none_or(|n| r.get("name").as_str() == Some(n.as_str()))
                })
                .collect::<Vec<_>>();
            let total = rows.len();
            let owing = rows
                .iter()
                .filter(|r| r.get("missing").i64_or(0) > 0)
                .count();
            let list = rows
                .iter()
                .take(200)
                .map(|r| {
                    Json::obj()
                        .with("student", r.get("name").clone())
                        .with("avg", r.get("avg").clone())
                        .with("avg_works", r.get("avg_works").clone())
                        .with("avg_tests", r.get("avg_tests").clone())
                        .with("missing", r.get("missing").clone())
                        .with("debt_by_topic", r.get("debt_by_topic").clone())
                })
                .collect::<Vec<_>>();
            let text=format!("Вычислено штатным журналом по его правилам. Фильтр: семестр / предмет: {} / {}. Студентов {}, с незакрытыми долгами {}. Показаны до 200 строк: {}",if semester.is_empty(){"все"}else{&semester},if subject.is_empty(){"все"}else{&subject},total,owing,Json::Arr(list).to_string());
            add(
                &mut c.sources,
                format!("Расчёт журнала · {group}"),
                text,
                "journal_summary",
                Json::obj(),
            );
        }
    }
    for id in attachments {
        let a = store::attachment(core, thread, id)?;
        let name = a.get("name").str_or("файл");
        let text = if off_device && super::visible::sensitive_format(&name) {
            match store::attachment_bytes(core, thread, id)
                .and_then(|(name, bytes)| super::visible::project(&name, &bytes))
            {
                Ok(Some(t)) => {
                    c.notes.push("Вложение: для внешней модели использованы только видимые ячейки или слайды.".into());
                    t
                }
                _ => {
                    c.notes.push("Вложение пропущено: нельзя надёжно отделить видимое содержимое от скрытого для внешней модели.".into());
                    String::new()
                }
            }
        } else {
            a.get("text")
                .as_str()
                .or_else(|| a.get("excerpt").as_str())
                .unwrap_or("")
                .to_string()
        };
        if text.is_empty() {
            c.notes.push(format!(
                "Вложение {}: текст не извлечён.",
                a.get("name").str_or("файл")
            ));
        }
        add(
            &mut c.sources,
            format!("Вложение: {}", a.get("name").str_or("файл")),
            text,
            "attachment",
            Json::obj().with("kind", "attachment").with("id", id),
        );
    }
    let count = c.sources.len();
    let each = budget / (count.max(1));
    if count > 0 && each < 160 {
        return Err("Слишком много объектов для контекста модели. Выберите меньше ссылок.".into());
    }
    for s in &mut c.sources {
        let n = s.text.chars().count();
        if n > each {
            s.text = shorten(&s.text, each);
            c.notes
                .push(format!("{}: передано {} из {} символов.", s.id, each, n));
        }
    }
    Ok(c)
}
pub(super) fn source_json(sources: &[Source]) -> Json {
    Json::Arr(
        sources
            .iter()
            .map(|s| {
                Json::obj()
                    .with("id", &s.id)
                    .with("label", &s.label)
                    .with("kind", &s.kind)
                    .with("text", &s.text)
            })
            .collect(),
    )
}
pub(super) fn verify_citations(body: &str, sources: &[Source]) -> Vec<Json> {
    // Protocol [[S1|literal citation]]; every literal reference needs a matching explicit source.
    let mut rest = body;
    let mut result = Vec::new();
    while let Some((_, tail)) = rest.split_once("[[") {
        let Some((marker, next)) = tail.split_once("]]") else {
            break;
        };
        rest = next;
        if let Some((id, q)) = marker.split_once("|") {
            let m = if let Some(s) = sources.iter().find(|s| s.id == id) {
                crate::engine::evidence::chat_quote(&s.text, q)
            } else {
                Json::obj()
                    .with("match", "missing")
                    .with("locations", Json::arr())
                    .with("hallucinated", true)
            };
            let mut citation = m.with("source", id).with("quote", q);
            if let Some(s) = sources.iter().find(|s| s.id == id) {
                citation.set("source_label", &s.label);
                citation.set("source_kind", &s.kind);
                citation.set("ref", s.local.clone());
            }
            result.push(citation);
        }
        if result.len() >= 80 {
            break;
        }
    }
    // A provider may ignore the reference protocol. Don't silently mark
    // ordinary quoted text as verified: there is no declared source.
    let mut plain = String::new();
    let mut tail = body;
    while let Some((before, after)) = tail.split_once("[[") {
        plain.push_str(before);
        if let Some((_, next)) = after.split_once("]]") {
            tail = next
        } else {
            tail = after;
            break;
        }
    }
    plain.push_str(tail);
    let mut seen = BTreeSet::new();
    for (open, close) in [('«', '»'), ('“', '”'), ('"', '"')] {
        let mut rest = plain.as_str();
        while let Some((_, after)) = rest.split_once(open) {
            let Some((quote, next)) = after.split_once(close) else {
                break;
            };
            rest = next;
            if quote.chars().count() >= 3
                && quote.chars().count() <= 500
                && seen.insert(quote.to_string())
                && !result
                    .iter()
                    .any(|r| r.get("quote").as_str() == Some(quote))
            {
                result.push(
                    Json::obj()
                        .with("source", "")
                        .with("quote", quote)
                        .with("match", "unattributed")
                        .with("source_label", "Источник не указан")
                        .with("hallucinated", false)
                        .with("locations", Json::arr()),
                );
            }
            if result.len() >= 80 {
                return result;
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn citation_specific_source_not_neighbour() {
        let src = vec![
            Source {
                id: "S1".into(),
                label: "А".into(),
                text: "Цена −12,7%".into(),
                kind: "work_text".into(),
                local: Json::obj(),
            },
            Source {
                id: "S2".into(),
                label: "Б".into(),
                text: "Цена 12,7%".into(),
                kind: "work_text".into(),
                local: Json::obj(),
            },
        ];
        let q = verify_citations("[[S1|12,7%]] [[S2|Цена 12,7%]] [[S3|Цена]]", &src);
        assert_ne!(q[0].get("match").as_str(), Some("exact"));
        assert_eq!(q[1].get("match").as_str(), Some("exact"));
        assert_eq!(q[2].get("match").as_str(), Some("missing"));
    }
}
