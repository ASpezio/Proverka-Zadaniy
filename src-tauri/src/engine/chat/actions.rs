//! An answer is not an edit: the model has no dispatcher, path or write capability.
//! The teacher confirms a typed, expiring, profile- and conversation-bound snapshot.
//! Imported history, stale windows and replayed IPC requests cannot reconstruct it.
use super::{check, context, digest, id, store};
use crate::engine::{
    core::{Core, Workspace},
    json::{self, Json},
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

const STALE: &str = "Данные изменились. Ничего не применено. Запросите новое предложение.";
const INVALID: &str = "Карточка недействительна или уже обработана. Запросите новое предложение.";
const LIFE: Duration = Duration::from_secs(15 * 60);
const MARKER: &str = "```proverka-action";

#[derive(Clone)]
enum Change {
    Grade {
        grade: f64,
        feedback: Option<String>,
    },
    Feedback(String),
    Tag {
        tag: String,
        on: bool,
    },
    Draft {
        title: String,
        task: String,
        key: String,
    },
    Instruction {
        assignment: Option<(String, String)>,
        before: String,
        after: String,
    },
}
#[derive(Clone)]
struct Pending {
    raw: Json,
    profile: PathBuf,
    thread: String,
    revision: String,
    born: Instant,
    targets: Vec<context::Target>,
    change: Change,
}
type Pool = HashMap<String, Pending>;
fn pool() -> std::sync::MutexGuard<'static, Pool> {
    static DATA: OnceLock<Mutex<Pool>> = OnceLock::new();
    let mut m = DATA
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    m.retain(|_, v| v.born.elapsed() < LIFE);
    m
}
pub(super) fn actionable_ids(core: &Core, thread: &str) -> HashSet<String> {
    pool()
        .iter()
        .filter(|(_, a)| a.profile == core.data_dir && a.thread == thread)
        .map(|(id, _)| id.clone())
        .collect()
}
pub(super) fn invalidate(core: &Core) {
    pool().retain(|_, entry| entry.profile != core.data_dir);
}

fn text(p: &Json, k: &str, max: usize, empty: bool) -> Result<String, String> {
    let v = p
        .get(k)
        .as_str()
        .ok_or("Отсутствует текст обязательного поля.")?
        .trim();
    if (!empty && v.is_empty())
        || v.chars().count() > max
        || v.chars().any(|c| {
            (c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
                || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
    {
        return Err("Поле пусто, слишком длинно или содержит управляющие символы.".into());
    }
    Ok(v.into())
}
fn only(p: &Json, fields: &[&str]) -> Result<(), String> {
    if !matches!(p, Json::Obj(_))
        || p.as_obj().iter().any(|(k, _)| {
            !matches!(k.as_str(), "kind" | "targets") && !fields.contains(&k.as_str())
        })
    {
        Err("Неподдерживаемые параметры предложения.".into())
    } else {
        Ok(())
    }
}
fn row(label: impl Into<String>, before: impl Into<String>, after: impl Into<String>) -> Json {
    Json::obj()
        .with("label", label.into())
        .with("before", before.into())
        .with("after", after.into())
}
fn display(s: &str) -> String {
    if s.is_empty() {
        "(пусто)".into()
    } else {
        s.into()
    }
}
fn precise_grade(g: f64) -> String {
    format!("{g:.2}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .replace('.', ",")
}
fn grade_text(v: Option<f64>) -> String {
    v.map(precise_grade)
        .unwrap_or_else(|| "не выставлена".into())
}
fn resolve(p: &Json, scope: &[context::Target]) -> Result<Vec<context::Target>, String> {
    let a = match p.get("targets") {
        Json::Null => return Ok(vec![]),
        Json::Arr(v) if v.len() <= 40 => v,
        _ => return Err("Нужен список выбранных работ.".into()),
    };
    let mut seen = HashSet::new();
    a.iter()
        .map(|x| {
            let alias = x.as_str().ok_or("Неверная ссылка на работу.")?;
            let t = scope
                .iter()
                .find(|t| t.alias == alias)
                .ok_or("Работа не входит в выбранные источники.")?;
            if !seen.insert(&t.id) {
                return Err("Повторная ссылка на одну работу.".into());
            }
            Ok(t.clone())
        })
        .collect()
}
fn validate(core: &Core, ws: &Workspace, ts: &[context::Target]) -> Result<Vec<usize>, String> {
    ts.iter().map(|t|{
        let i=ws.works.iter().position(|w| w.id==t.id).ok_or(STALE)?;
        let w=&ws.works[i];
        if ws.run_originals.contains_key(&t.id) || ws.paused.contains(&t.id)
            || ws.outcomes.get(&t.id).is_some_and(|o|matches!(o.status.as_str(),"queued"|"running")){
            return Err("Работа находится в очереди проверки. Завершите проверку и запросите новое предложение.".into())
        }
        w.require_current()?;
        if context::work_revision(core,ws,w)!=t.revision{return Err(STALE.into())}
        Ok(i)
    }).collect()
}
fn label_tag(s: &str) -> &str {
    match s {
        "retake" => "Пересдача",
        "clarify" => "Уточнить",
        "manual" => "Ручная проверка",
        _ => "",
    }
}
// Includes the locally interpreted work instructions, answer key and rubric,
// not only the mutable UI label or a teacher-provided assignment code.
fn set_snapshot(
    core: &Core,
    ws: &Workspace,
    index: usize,
) -> Result<(String, String, String), String> {
    let w = &ws.works[index];
    let set = core.set_for_work(ws, w).ok_or(
        "У выбранной работы нет привязанного задания. Сначала выберите задание в программе.",
    )?;
    let st = core.settings();
    let subject = st.get("set_subjects").get(&set.id).str_or("");
    let label = [
        set.code.as_str(),
        set.title.as_str(),
        subject.as_str(),
        set.scope.as_str(),
        set.semester.as_str(),
    ]
    .into_iter()
    .filter(|s| !s.trim().is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    let snap = set
        .to_json(true)
        .with("general_key", &set.general_key)
        .with("example", &set.example)
        .with("subject", subject)
        .with("rubric", st.get("rubrics").get(&set.id).clone());
    Ok((set.id.clone(), digest(&snap.to_string()), label))
}
fn prepare(core: &Core, p: &Json, scope: &[context::Target], thread: &str) -> Result<Json, String> {
    check(core)?;
    let mut targets = resolve(p, scope)?;
    let bound = targets.clone();
    let kind = p.get("kind").as_str().ok_or("Не указан вид действия.")?;
    let (change, title, summary, rows) = match kind {
        "create_draft" => {
            only(p, &["title", "task", "key"])?;
            let title = text(p, "title", 160, false)?;
            let task = text(p, "task", 16_000, false)?;
            let key = if p.get("key").is_null() {
                String::new()
            } else {
                text(p, "key", 16_000, true)?
            };
            if !targets.is_empty() {
                let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
                validate(core, &ws, &targets)?;
            }
            let mut rows = vec![
                row("Название", "(новый черновик)", &title),
                row("Условие", "(пусто)", &task),
            ];
            if !key.is_empty() {
                rows.push(row("Ответ преподавателя", "(пусто)", &key))
            }
            (Change::Draft{title,task,key},"Сохранить черновик задания",
             "Только в этом диалоге. Задание не будет назначено группе; ответ не отправляется студентам.",rows)
        }
        "replace_instruction" => {
            only(p, &["instruction", "scope"])?;
            let after = text(p, "instruction", 16_000, true)?;
            let (assignment,before,label,title,summary) = match (p.get("scope").as_str(),targets.as_slice()){
                (Some("grading_global"),[]) => (None,core.settings().get("extra_instructions").str_or(""),
                    "Настройки проверки → Дополнительные указания".into(),"Заменить общую инструкцию проверки",
                    "Для ВСЕХ следующих проверок в этом профиле, не только текущей работы. Уже сохранённые результаты не пересчитываются."),
                (Some("assignment"),[_]) => {
                    let ws=core.ws.lock().unwrap_or_else(|e|e.into_inner());
                    let indices=validate(core,&ws,&targets)?;
                    let (set,rev,label)=set_snapshot(core,&ws,indices[0])?;
                    let before=core.settings().get("set_instructions").get(&set).str_or("");
                    (Some((set,rev)),before,label,"Заменить инструкцию задания",
                     "Изменятся указания для всех будущих проверок именно этого задания. Общая инструкция профиля, баллы, условие и ключ не меняются.")
                },
                _=>return Err("Укажите одно задание через выбранную работу или явно запросите общую инструкцию без списка работ.".into()),
            };
            if before == after {
                return Err("Инструкция не изменяется.".into());
            }
            let rows = vec![row(label, display(&before), display(&after))];
            (
                Change::Instruction {
                    assignment,
                    before,
                    after,
                },
                title,
                summary,
                rows,
            )
        }
        "set_grade_feedback" | "replace_feedback" | "set_tag" => {
            if targets.is_empty() {
                return Err("Для этого действия выберите конкретные работы.".into());
            }
            let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
            let indices = validate(core, &ws, &targets)?;
            let settings = core.settings();
            for (i, t) in indices.iter().zip(&mut targets) {
                let w = &ws.works[*i];
                let set = core.set_for_work(&ws, w);
                let mut labels = vec![t.label.clone()];
                if let Some(set) = set {
                    let subject = settings.get("set_subjects").get(&set.id).str_or("");
                    if !subject.is_empty() {
                        labels.push(subject);
                    }
                    labels.push(format!("{} {}", set.code, set.title).trim().to_owned());
                }
                if !w.semester.is_empty() {
                    labels.push(w.semester.clone())
                }
                t.label = labels.join(" · ");
            }
            let mut rows = Vec::new();
            if kind == "set_tag" {
                only(p, &["tag", "on"])?;
                let tag = p
                    .get("tag")
                    .as_str()
                    .filter(|v| !label_tag(v).is_empty())
                    .ok_or("Неизвестная метка работы.")?;
                let Json::Bool(on) = p.get("on") else {
                    return Err("Укажите состояние метки.".into());
                };
                for (i, t) in indices.iter().zip(&targets) {
                    let was = ws.works[*i].review_tags.iter().any(|v| v == tag);
                    rows.push(row(
                        format!(
                            "{} · Текущая оценка: {} · {}",
                            t.label,
                            grade_text(ws.outcomes.get(&t.id).and_then(|o| o.final_grade())),
                            label_tag(tag)
                        ),
                        if was { "есть" } else { "нет" },
                        if *on { "есть" } else { "нет" },
                    ));
                }
                (
                    Change::Tag {
                        tag: tag.into(),
                        on: *on,
                    },
                    "Изменить метку работ",
                    "Только отмеченные ниже работы. Баллы и журнал не меняются.",
                    rows,
                )
            } else if kind == "replace_feedback" {
                only(p, &["feedback"])?;
                let feedback = text(p, "feedback", 8_000, true)?;
                for t in &targets {
                    let o = ws
                        .outcomes
                        .get(&t.id)
                        .ok_or("Нет результата, которому принадлежит отзыв.")?;
                    rows.push(row(
                        format!("{} · Отзыв", t.label),
                        display(&o.feedback),
                        display(&feedback),
                    ));
                }
                (Change::Feedback(feedback),"Заменить отзыв","Изменится текст отзыва в карточке. Оценка, журнал и отправка студенту не затрагиваются.",rows)
            } else {
                only(p, &["grade", "feedback"])?;
                let Json::Num(v) = p.get("grade") else {
                    return Err("Оценка должна быть числом от 2 до 5.".into());
                };
                if !(2.0..=5.0).contains(v) || (v * 100.0 - (v * 100.0).round()).abs() > 1e-8 {
                    return Err("Оценка от 2 до 5, до двух знаков после запятой.".into());
                }
                let grade = (v * 100.0).round() / 100.0;
                let feedback = if p.get("feedback").is_null() {
                    None
                } else {
                    Some(text(p, "feedback", 8_000, true)?)
                };
                for t in &targets {
                    let o = ws.outcomes.get(&t.id);
                    rows.push(row(
                        format!(
                            "{} · Оценка преподавателя (модель: {})",
                            t.label,
                            grade_text(o.and_then(|o| o.grade))
                        ),
                        grade_text(o.and_then(|o| o.override_grade)),
                        precise_grade(grade),
                    ));
                    if let Some(f) = &feedback {
                        rows.push(row(
                            format!("{} · Отзыв", t.label),
                            display(o.map(|o| o.feedback.as_str()).unwrap_or("")),
                            display(f),
                        ))
                    }
                }
                (Change::Grade{grade,feedback},"Подтвердить оценку преподавателя","Это решение преподавателя по перечисленным работам. В журнал оценки этим действием не записываются.",rows)
            }
        }
        _ => return Err("Этот вид действий не поддерживается.".into()),
    };
    if rows.iter().map(|r| r.to_string().len()).sum::<usize>() > 240_000 {
        return Err("Слишком большой объём изменений. Выберите меньше работ.".into());
    }
    let id = id()?;
    let revision = digest(
        &Json::obj()
            .with("nonce", &id)
            .with("thread", thread)
            .with("rows", rows.clone())
            .with("kind", kind)
            .with(
                "snapshots",
                targets
                    .iter()
                    .map(|t| t.revision.clone())
                    .collect::<Vec<_>>(),
            )
            .to_string(),
    );
    let mut values = p.clone();
    for field in ["kind", "scope", "targets"] {
        values.remove(field)
    }
    let card = Json::obj()
        .with("values", values)
        .with("action_id", &id)
        .with("revision", &revision)
        .with("kind", kind)
        .with("title", title)
        .with("summary", summary)
        .with("rows", rows)
        .with("status", "pending");
    let mut m = pool();
    if m.len() >= 256 || m.values().filter(|a| a.profile == core.data_dir).count() >= 96 {
        return Err("Слишком много ожидающих предложений; отклоните ненужные.".into());
    }
    m.insert(
        id,
        Pending {
            raw: p.clone(),
            profile: core.data_dir.clone(),
            thread: thread.into(),
            born: Instant::now(),
            revision,
            targets: bound,
            change,
        },
    );
    Ok(card)
}
// Avoid sending deeply nested untrusted output to the recursive general JSON parser.
// Only a flat object/array of objects with arrays of target aliases is meaningful.
fn shallow(s: &str) -> bool {
    let (mut depth, mut quoted, mut escape) = (0usize, false, false);
    for b in s.bytes() {
        if quoted {
            if escape {
                escape = false
            } else if b == b'\\' {
                escape = true
            } else if b == b'"' {
                quoted = false
            }
            continue;
        }
        match b {
            b'"' => quoted = true,
            b'[' | b'{' => {
                depth += 1;
                if depth > 4 {
                    return false;
                }
            }
            b']' | b'}' => {
                let Some(d) = depth.checked_sub(1) else {
                    return false;
                };
                depth = d
            }
            _ => {}
        }
    }
    depth == 0 && !quoted
}
fn take_block(s: &mut String) -> Option<Result<Vec<Json>, String>> {
    let trimmed = s.trim_end();
    let (before_closing, end) = trimmed.rsplit_once('\n')?;
    if end.trim_end_matches('\r') != "```" {
        return None;
    }
    let pos = before_closing.rfind(MARKER)?;
    if pos > 0 && before_closing.as_bytes()[pos - 1] != b'\n' {
        return None;
    }
    let (open, raw) = before_closing[pos..].split_once('\n')?;
    if open.trim_end_matches('\r') != MARKER {
        return None;
    }
    let result = if raw.len() > 80_000 || !shallow(raw) {
        Err("Предложение слишком большое или имеет неверную структуру.".into())
    } else {
        json::parse(raw.trim()).and_then(|v| match v {
            Json::Obj(_) => Ok(vec![v]),
            Json::Arr(a) if (1..=6).contains(&a.len()) => Ok(a),
            _ => Err("Ожидалось от одного до шести предложений.".into()),
        })
    };
    s.truncate(pos);
    s.truncate(s.trim_end().len());
    Some(result)
}
pub(super) fn proposals(
    core: &Core,
    body: &mut String,
    targets: &[context::Target],
    thread: &str,
) -> Vec<Json> {
    let Some(raw) = take_block(body) else {
        return vec![];
    };
    let mut result = Vec::new();
    let mut notes = Vec::new();
    match raw {
        Err(e) => notes.push(e),
        Ok(arr) => {
            for p in arr {
                match prepare(core, &p, targets, thread) {
                    Ok(card) => result.push(card),
                    Err(e) => notes.push(e),
                }
            }
        }
    }
    if !notes.is_empty() {
        if !body.is_empty() {
            body.push_str("\n\n")
        }
        body.push_str("Часть предложений не подготовлена: ");
        body.push_str(&notes.join(" "));
    }
    if body.is_empty() && !result.is_empty() {
        body.push_str("Проверьте изменения ниже. Они ещё не применены.")
    }
    result
}

fn take(core: &Core, thread: &str, action: &str, revision: &str) -> Result<Pending, String> {
    let mut m = pool();
    let a = m.get(action).ok_or(INVALID)?;
    if a.profile != core.data_dir || a.thread != thread || a.revision != revision {
        return Err(INVALID.into());
    }
    m.remove(action).ok_or_else(|| INVALID.into())
}
fn commit(core: &Arc<Core>, a: &Pending, action: &str) -> Result<Json, String> {
    let _guard = core
        .run_transition
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    check(core)?;
    if core.running.load(std::sync::atomic::Ordering::Acquire)
        || crate::engine::grader::TRIAL.load(std::sync::atomic::Ordering::Acquire)
        || crate::engine::validation::busy(core)
    {
        return Err("Идёт проверка или испытание модели. Изменения не внесены; запросите карточку после завершения.".into());
    }
    let receipt = Json::obj()
        .with("action_id", action)
        .with("status", "applied");
    match &a.change {
        Change::Draft { title, task, key } => {
            if !a.targets.is_empty() {
                let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
                validate(core, &ws, &a.targets)?;
            }
            let mut body = format!("Черновик задания: {title}\n\nУсловие\n{task}");
            if !key.is_empty() {
                body.push_str("\n\nОтвет преподавателя\n");
                body.push_str(key)
            }
            let draft = Json::obj()
                .with("title", title)
                .with("task", task)
                .with("key", key);
            // Separate visible artifact in protected local history. No assignment,
            // source document, journal entry or public/plaintext file is created.
            store::append(
                core,
                &a.thread,
                Json::obj()
                    .with("id", format!("draft-{action}"))
                    .with("role", "assistant")
                    .with("kind", "assignment_draft")
                    .with("draft", draft.clone())
                    .with("body", body)
                    .with("status", "done"),
            )?;
            Ok(receipt.with("draft", draft))
        }
        Change::Instruction {
            assignment,
            before,
            after,
        } => {
            // Keep the chosen assignment and the persisted settings in the same
            // critical section; never substitute a global edit after reassignment.
            let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((id, old_revision)) = assignment {
                let indices = validate(core, &ws, &a.targets)?;
                if indices.len() != 1 {
                    return Err(STALE.into());
                }
                let (now_id, now_revision, _) = set_snapshot(core, &ws, indices[0])?;
                if id != &now_id || old_revision != &now_revision {
                    return Err(STALE.into());
                }
            }
            let mut st = core.settings.lock().unwrap_or_else(|e| e.into_inner());
            let mut next = st.clone();
            if let Some((id, _)) = assignment {
                let stored = st.get("set_instructions");
                if !matches!(stored, Json::Null | Json::Obj(_))
                    || stored.get(id).str_or("") != *before
                {
                    return Err(STALE.into());
                }
                let mut m = if stored.is_null() {
                    Json::obj()
                } else {
                    stored.clone()
                };
                if after.is_empty() {
                    m.remove(id);
                } else {
                    m.set(id, after);
                }
                next.set("set_instructions", m);
            } else {
                if st.get("extra_instructions").str_or("") != *before {
                    return Err(STALE.into());
                }
                next.set("extra_instructions", after);
            }
            core.write_settings_file(&next)?;
            *st = next;
            Ok(receipt)
        }
        change => {
            let mut ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
            let indices = validate(core, &ws, &a.targets)?;
            if matches!(change, Change::Feedback(_))
                && a.targets.iter().any(|t| !ws.outcomes.contains_key(&t.id))
            {
                return Err(STALE.into());
            }
            let mut undo_outcomes = Vec::new();
            let mut undo_tags = Vec::new();
            for (i, t) in indices.iter().copied().zip(&a.targets) {
                if let Change::Tag { tag, on } = change {
                    let w = &mut ws.works[i];
                    undo_tags.push((i, w.review_tags.clone()));
                    let next = ["retake", "clarify", "manual"]
                        .into_iter()
                        .filter(|s| {
                            if s == tag {
                                *on
                            } else {
                                w.review_tags.iter().any(|k| k == s)
                            }
                        })
                        .map(str::to_owned)
                        .collect();
                    w.review_tags = next;
                } else {
                    undo_outcomes.push((t.id.clone(), ws.outcomes.get(&t.id).cloned()));
                    let outcome = ws.outcomes.entry(t.id.clone()).or_default();
                    match change {
                        Change::Grade { grade, feedback } => {
                            outcome.override_grade = Some(*grade);
                            if let Some(text) = feedback {
                                outcome.feedback.clone_from(text)
                            }
                            outcome.confirm_review();
                        }
                        Change::Feedback(text) => outcome.feedback.clone_from(text),
                        _ => unreachable!(),
                    }
                }
            }
            // One commit for all targets. Never call the journal export or an
            // arbitrary API method. If disk is read-only, undo every memory edit.
            if let Err(e) = core.write_session_locked(&ws) {
                for (id, o) in undo_outcomes {
                    if let Some(o) = o {
                        ws.outcomes.insert(id, o);
                    } else {
                        ws.outcomes.remove(&id);
                    }
                }
                for (i, tags) in undo_tags {
                    ws.works[i].review_tags = tags
                }
                return Err(e);
            }
            Ok(receipt.with("count", indices.len()))
        }
    }
}
// Editing is a second preview, not confirmation with destination overrides.
fn edit(
    core: &Arc<Core>,
    thread: &str,
    action: &str,
    rev: &str,
    changes: &Json,
) -> Result<Json, String> {
    let original = {
        let m = pool();
        m.get(action)
            .filter(|a| a.profile == core.data_dir && a.thread == thread && a.revision == rev)
            .cloned()
            .ok_or(INVALID)?
    };
    let allowed: &[&str] = match &original.change {
        Change::Grade { .. } => &["grade", "feedback"],
        Change::Tag { .. } => &["tag", "on"],
        Change::Feedback(_) => &["feedback"],
        Change::Draft { .. } => &["title", "task", "key"],
        Change::Instruction { .. } => &["instruction"],
    };
    if !matches!(changes, Json::Obj(_))
        || changes.as_obj().is_empty()
        || changes
            .as_obj()
            .iter()
            .any(|(k, _)| !allowed.contains(&k.as_str()))
    {
        return Err("Можно редактировать только поля выбранного предложения. Набор работ и область действия менять нельзя.".into());
    }
    let mut p = original.raw.clone();
    for (k, v) in changes.as_obj() {
        p.set(k, v.clone())
    }
    let card = prepare(core, &p, &original.targets, thread)?;
    let new_id = card.get("action_id").as_str().ok_or(INVALID)?;
    // The target or the instruction baseline may have moved during editing.
    {
        let mut m = pool();
        let same = m
            .get(new_id)
            .is_some_and(|new| match (&original.change, &new.change) {
                (
                    Change::Instruction {
                        assignment: a,
                        before: b,
                        ..
                    },
                    Change::Instruction {
                        assignment: c,
                        before: d,
                        ..
                    },
                ) => a == c && b == d,
                _ => true,
            })
            && m.get(action).is_some_and(|a| a.revision == rev);
        if !same {
            m.remove(new_id);
            return Err(STALE.into());
        }
        m.remove(action);
    }
    let message=Json::obj().with("role","assistant").with("body","Предложение отредактировано преподавателем. Проверьте обновлённые поля перед применением.")
        .with("status","done").with("proposals",vec![card.clone()]);
    if let Err(e) = store::append(core, thread, message) {
        pool().remove(new_id);
        return Err(e);
    }
    let old_status = store::set_action_status(core, thread, action, "superseded");
    let mut reply = Json::obj().with("status", "pending").with("proposal", card);
    if old_status.is_err() {
        reply.set(
            "warning",
            "Новая карточка сохранена. Старую применить уже нельзя.",
        );
    }
    Ok(reply)
}

// Quick transfer is initiated by a teacher, even for an ordinary prose answer.
// Never accept answer text, chosen work IDs or a destination field from the caller.
fn from_message(core: &Arc<Core>, p: &Json) -> Result<Json, String> {
    if p.as_obj()
        .iter()
        .any(|(k, _)| !matches!(k.as_str(), "thread_id" | "message_id"))
    {
        return Err(INVALID.into());
    }
    let thread = p.get("thread_id").as_str().ok_or(INVALID)?;
    let message_id = p
        .get("message_id")
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(INVALID)?;
    let t = store::get(core, thread)?;
    let mode = t.get("mode").as_str().unwrap_or("");
    if !matches!(mode, "prepare" | "review")
        || t.get("archived").bool_or(false)
        || t.get("detached").bool_or(false)
    {
        return Err("Перенос доступен в текущем разборе работы или подготовке задания.".into());
    }
    let m = t
        .get("messages")
        .as_arr()
        .iter()
        .find(|m| m.get("id").as_str() == Some(message_id))
        .ok_or(INVALID)?;
    let body = m.get("body").as_str().unwrap_or("").trim();
    if m.get("role").as_str() != Some("assistant")
        || m.get("status").as_str() != Some("done")
        || !m.get("kind").is_null()
        || body.is_empty()
        || body.contains(MARKER)
        || body.ends_with("[Ответ остановлен по лимиту модели.]")
    {
        return Err("Выберите полностью сохранённый обычный ответ модели.".into());
    }
    let owner = t.get("owner").get("work");
    let sid = owner
        .get("submission_id")
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Этот диалог не привязан к конкретной работе.")?;
    let target = {
        let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
        let w = ws
            .works
            .iter()
            .find(|w| w.submission_id == sid)
            .ok_or(STALE)?;
        if owner.get("revision").as_str() != Some(&w.revision) {
            return Err(STALE.into());
        }
        let rev = context::work_revision(core, &ws, w);
        let bound = m.get("transfer_targets").as_arr();
        if bound.len() > 1 && mode == "review" {
            return Err("В этом ответе разобрано несколько работ. Для личного отзыва сначала запросите ответ по одной работе.".into());
        }
        if !bound.iter().any(|x| {
            x.get("work").as_str() == Some(&w.id) && x.get("revision").as_str() == Some(&rev)
        }) {
            return Err(
                "Этот ответ не относится к текущей версии выбранной работы. Запросите новый ответ."
                    .into(),
            );
        }
        let label = format!(
            "{} · {} · {}",
            core.authors(&ws, w).0.join(" и "),
            w.group,
            w.name
        );
        context::Target {
            alias: "W1".into(),
            id: w.id.clone(),
            label,
            revision: rev,
        }
    };
    let patch = if mode == "prepare" {
        Json::obj()
            .with("kind", "replace_instruction")
            .with("scope", "assignment")
            .with("instruction", body)
    } else {
        Json::obj()
            .with("kind", "replace_feedback")
            .with("feedback", body)
    }
    .with("targets", vec!["W1".to_owned()]);
    let card = prepare(core, &patch, &[target], thread)?;
    let confirm = Json::obj()
        .with("role", "assistant")
        .with("kind", "transfer_preview")
        .with("status", "done")
        .with(
            "body",
            "Перенос текста: проверьте поля и при необходимости отредактируйте до подтверждения.",
        )
        .with("proposals", vec![card.clone()]);
    if let Err(e) = store::append(core, thread, confirm) {
        if let Some(id) = card.get("action_id").as_str() {
            pool().remove(id);
        }
        return Err(e);
    }
    Ok(Json::obj().with("proposal", card).with("status", "pending"))
}
pub(super) fn handle(core: &Arc<Core>, method: &str, p: &Json) -> Result<Json, String> {
    check(core)?;
    if method == "chat_action_from_message" {
        return from_message(core, p);
    }
    if !matches!(
        method,
        "chat_action_confirm" | "chat_action_reject" | "chat_action_edit"
    ) {
        return Err(INVALID.into());
    }
    let thread = p.get("thread_id").as_str().ok_or(INVALID)?;
    let action = p.get("action_id").as_str().ok_or(INVALID)?;
    let rev = p.get("revision").as_str().ok_or(INVALID)?;
    if p.as_obj().iter().any(|(key, _)| {
        !(matches!(key.as_str(), "thread_id" | "action_id" | "revision")
            || (method == "chat_action_edit" && key == "changes"))
    }) {
        return Err(INVALID.into());
    }
    let saved = store::get(core, thread)?;
    if saved.get("archived").bool_or(false) || saved.get("detached").bool_or(false) {
        return Err("Диалог доступен только для чтения.".into());
    }
    // An abandoned/cancelled generation must never expose an applicable action.
    let published = saved
        .get("messages")
        .as_arr()
        .iter()
        .filter(|m| m.get("role").as_str() == Some("assistant"))
        .flat_map(|m| m.get("proposals").as_arr())
        .any(|card| {
            card.get("action_id").as_str() == Some(action)
                && card.get("revision").as_str() == Some(rev)
                && card.get("status").as_str() == Some("pending")
        });
    if !published {
        return Err(INVALID.into());
    }
    if method == "chat_action_edit" {
        return edit(core, thread, action, rev, p.get("changes"));
    }
    let a = take(core, thread, action, rev)?;
    let res = if method == "chat_action_reject" {
        Ok(Json::obj()
            .with("action_id", action)
            .with("status", "rejected"))
    } else {
        commit(core, &a, action)
    };
    let status = res
        .as_ref()
        .map(|r| r.get("status").as_str().unwrap_or("applied"))
        .unwrap_or("expired");
    // A failed history update cannot roll back a separately committed session.
    // The one-use token is already gone, so retry can never repeat the mutation.
    let saved_status = store::set_action_status(core, thread, action, status);
    if status == "applied" && !matches!(&a.change, Change::Draft { .. }) {
        if matches!(&a.change, Change::Instruction { .. }) {
            (core.emit)("settings_saved", "{}".into());
        }
        (core.emit)("assistant_changes_applied", "{}".into());
    }
    res.map(|v| match saved_status {
        Ok(()) => v,
        Err(_) => v.with(
            "warning",
            "Изменение принято, но отметка в истории не сохранилась. Повторный запуск невозможен.",
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{core::Outcome, http::StdHttp};
    use std::fs;
    struct Fixture {
        _rotation: std::sync::MutexGuard<'static, ()>,
        core: Arc<Core>,
        thread: String,
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.core.data_dir);
        }
    }
    impl Fixture {
        fn new() -> Self {
            let rotation = crate::engine::vault::TEST_VAULT_ROTATION
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let path = std::env::temp_dir().join(format!("pz-chat-actions-{}", id().unwrap()));
            fs::create_dir_all(&path).unwrap();
            let core = Core::new(path.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
            let files = ["А.txt", "Б.txt"].map(|n| {
                let p = path.join(n);
                fs::write(&p, format!("Решение: {n}")).unwrap();
                p.to_string_lossy().to_string()
            });
            assert!(core.add_works(&files, None, "Г1").is_empty());
            let mut ws = core.ws.lock().unwrap();
            let ids = ws.works.iter().map(|w| w.id.clone()).collect::<Vec<_>>();
            for id in ids {
                ws.outcomes.insert(
                    id,
                    Outcome {
                        grade: Some(3.),
                        status: "done".into(),
                        ..Outcome::default()
                    },
                );
            }
            drop(ws);
            let thread = store::handle(
                &core,
                "chat_history_new",
                &Json::obj().with("mode", "global"),
            )
            .unwrap()
            .get("id")
            .str_or("");
            Self {
                core,
                thread,
                _rotation: rotation,
            }
        }
        fn targets(&self) -> Vec<context::Target> {
            let ws = self.core.ws.lock().unwrap();
            ws.works
                .iter()
                .enumerate()
                .map(|(i, w)| context::Target {
                    alias: format!("W{}", i + 1),
                    id: w.id.clone(),
                    label: w.name.clone(),
                    revision: context::work_revision(&self.core, &ws, w),
                })
                .collect()
        }
        fn card(&self, raw: &str) -> Json {
            let mut body =
                format!("Проверьте перед сохранением.\n\n```proverka-action\n{raw}\n```");
            let cards = proposals(&self.core, &mut body, &self.targets(), &self.thread);
            assert_eq!(cards.len(), 1, "{body}");
            store::append(
                &self.core,
                &self.thread,
                Json::obj()
                    .with("role", "assistant")
                    .with("body", body)
                    .with("proposals", cards.clone()),
            )
            .unwrap();
            Json::obj()
                .with("thread_id", &self.thread)
                .with("action_id", cards[0].get("action_id").clone())
                .with("revision", cards[0].get("revision").clone())
        }
    }
    #[test]
    fn frozen_scope_preview_one_use_and_no_journal() {
        let f = Fixture::new();
        let ts = f.targets();
        let mut b="```proverka-action\n{\"kind\":\"set_tag\",\"targets\":[\"W2\"],\"tag\":\"retake\",\"on\":true}\n```".to_owned();
        assert!(proposals(&f.core, &mut b, &ts[..1], &f.thread).is_empty());
        let p=f.card(r#"{"kind":"set_grade_feedback","targets":["W1"],"grade":4.01,"feedback":"Проверьте округление."}"#);
        assert!(f.core.ws.lock().unwrap().outcomes[&ts[0].id]
            .override_grade
            .is_none());
        let card = store::get(&f.core, &f.thread)
            .unwrap()
            .get("messages")
            .as_arr()
            .last()
            .unwrap()
            .get("proposals")
            .idx(0)
            .clone();
        assert_eq!(card.get("rows").idx(0).get("after").as_str(), Some("4,01"));
        assert!(handle(
            &f.core,
            "chat_action_confirm",
            &p.clone().with("revision", "fake")
        )
        .is_err());
        assert!(handle(&f.core, "chat_action_confirm", &p.clone().with("grade", 5)).is_err());
        assert!(handle(&f.core, "chat_action_confirm", &p).is_ok());
        assert!(handle(&f.core, "chat_action_confirm", &p).is_err());
        let ws = f.core.ws.lock().unwrap();
        let o = &ws.outcomes[&ts[0].id];
        assert_eq!(o.override_grade, Some(4.01));
        assert_eq!(o.feedback, "Проверьте округление.");
        assert!(ws.outcomes[&ts[1].id].override_grade.is_none());
        assert!(f.core.journal.lock().unwrap().entries.is_empty());
    }
    #[test]
    fn stale_last_target_blocks_entire_batch_and_rejection_does_not_mutate() {
        let f = Fixture::new();
        let p = f.card(r#"{"kind":"set_tag","targets":["W1","W2"],"tag":"retake","on":true}"#);
        f.core.ws.lock().unwrap().works[1].review_tags = vec!["clarify".into()];
        assert!(handle(&f.core, "chat_action_confirm", &p).is_err());
        assert!(f.core.ws.lock().unwrap().works[0].review_tags.is_empty());
        let p = f.card(r#"{"kind":"replace_feedback","targets":["W1"],"feedback":"Исправить."}"#);
        assert_eq!(
            handle(&f.core, "chat_action_reject", &p)
                .unwrap()
                .get("status")
                .as_str(),
            Some("rejected")
        );
        assert!(handle(&f.core, "chat_action_confirm", &p).is_err());
        let ws = f.core.ws.lock().unwrap();
        assert!(ws.outcomes[&ws.works[0].id].feedback.is_empty());
    }
    #[test]
    fn protects_existing_instruction_and_persists_unassigned_draft() {
        let f = Fixture::new();
        let p=f.card(r#"{"kind":"replace_instruction","scope":"grading_global","instruction":"Проверяйте единицы измерения."}"#);
        f.core
            .settings
            .lock()
            .unwrap()
            .set("extra_instructions", "Более новая правка");
        assert!(handle(&f.core, "chat_action_confirm", &p).is_err());
        assert_eq!(
            f.core.settings().get("extra_instructions").as_str(),
            Some("Более новая правка")
        );
        let p = f.card(
            r#"{"kind":"create_draft","title":"Округление","task":"Округлите 2,51.","key":"3"}"#,
        );
        handle(&f.core, "chat_action_confirm", &p).unwrap();
        let t = store::get(&f.core, &f.thread).unwrap();
        let drafts = t
            .get("messages")
            .as_arr()
            .iter()
            .filter(|m| m.get("kind").as_str() == Some("assignment_draft"))
            .collect::<Vec<_>>();
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0].get("draft").get("key").as_str(), Some("3"));
        assert!(f.core.ws.lock().unwrap().tasks.is_empty());
    }
    #[test]
    fn assignment_instruction_never_replaces_global_or_sibling() {
        use crate::engine::assign::AssignmentSet;
        let f = Fixture::new();
        {
            let mut ws = f.core.ws.lock().unwrap();
            let trm = ws.works[0].semester.clone();
            ws.sets.push(AssignmentSet {
                id: "math-A".into(),
                code: "ПР1".into(),
                title: "Первый набор".into(),
                semester: trm,
                ..Default::default()
            });
            ws.works[0].assignment = Some("math-A".into());
        }
        {
            let mut st = f.core.settings.lock().unwrap();
            st.set("extra_instructions", "Сохраняется");
            st.set(
                "set_instructions",
                Json::obj().with("math-B", "Другая инструкция"),
            );
        }
        let p=f.card(r#"{"kind":"replace_instruction","scope":"assignment","targets":["W1"],"instruction":"Сверять величины."}"#);
        handle(&f.core, "chat_action_confirm", &p).unwrap();
        let st = f.core.settings();
        assert_eq!(st.get("extra_instructions").as_str(), Some("Сохраняется"));
        assert_eq!(
            st.get("set_instructions").get("math-A").as_str(),
            Some("Сверять величины.")
        );
        assert_eq!(
            st.get("set_instructions").get("math-B").as_str(),
            Some("Другая инструкция")
        );
        let p=f.card(r#"{"kind":"replace_instruction","scope":"assignment","targets":["W1"],"instruction":"Сверять размерность."}"#);
        f.core.ws.lock().unwrap().sets[0].general_key = "Изменён эталон".into();
        assert!(handle(&f.core, "chat_action_confirm", &p).is_err());
    }
    #[test]
    fn edit_rotates_token_preserves_scope_and_requires_confirmation() {
        let f = Fixture::new();
        let old =
            f.card(r#"{"kind":"replace_feedback","targets":["W1"],"feedback":"Первый текст"}"#);
        assert!(handle(
            &f.core,
            "chat_action_edit",
            &old.clone().with(
                "changes",
                Json::obj().with("targets", vec!["W2".to_string()])
            )
        )
        .is_err());
        let next = handle(
            &f.core,
            "chat_action_edit",
            &old.clone()
                .with("changes", Json::obj().with("feedback", "Моя формулировка")),
        )
        .unwrap();
        let card = next.get("proposal");
        assert_eq!(
            card.get("rows").idx(0).get("after").as_str(),
            Some("Моя формулировка")
        );
        assert_ne!(card.get("action_id"), old.get("action_id"));
        assert!(handle(&f.core, "chat_action_confirm", &old).is_err());
        {
            let ws = f.core.ws.lock().unwrap();
            assert!(ws.outcomes.values().all(|o| o.feedback.is_empty()));
        }
        let new = Json::obj()
            .with("action_id", card.get("action_id").clone())
            .with("revision", card.get("revision").clone())
            .with("thread_id", &f.thread);
        handle(&f.core, "chat_action_confirm", &new).unwrap();
        let ws = f.core.ws.lock().unwrap();
        assert_eq!(ws.outcomes[&ws.works[0].id].feedback, "Моя формулировка");
        assert!(ws.outcomes[&ws.works[1].id].feedback.is_empty());
    }
    #[test]
    fn unpublished_cross_thread_and_invalidated_cards_cannot_execute() {
        let f = Fixture::new();
        let card = prepare(
            &f.core,
            &json::parse(r#"{"kind":"set_tag","targets":["W1"],"tag":"clarify","on":true}"#)
                .unwrap(),
            &f.targets(),
            &f.thread,
        )
        .unwrap();
        let payload = Json::obj()
            .with("thread_id", &f.thread)
            .with("action_id", card.get("action_id").clone())
            .with("revision", card.get("revision").clone());
        assert!(handle(&f.core, "chat_action_confirm", &payload).is_err());
        let other = store::handle(
            &f.core,
            "chat_history_new",
            &Json::obj().with("mode", "global"),
        )
        .unwrap()
        .get("id")
        .str_or("");
        store::append(
            &f.core,
            &other,
            Json::obj()
                .with("role", "assistant")
                .with("proposals", vec![card.clone()]),
        )
        .unwrap();
        assert!(handle(
            &f.core,
            "chat_action_confirm",
            &payload.clone().with("thread_id", &other)
        )
        .is_err());
        store::append(
            &f.core,
            &f.thread,
            Json::obj()
                .with("role", "assistant")
                .with("proposals", vec![card]),
        )
        .unwrap();
        invalidate(&f.core);
        assert!(handle(&f.core, "chat_action_confirm", &payload).is_err());
        assert!(f
            .core
            .ws
            .lock()
            .unwrap()
            .works
            .iter()
            .all(|w| w.review_tags.is_empty()));
    }

    #[test]
    fn ordinary_response_transfer_stages_exact_saved_text_not_caller_payload() {
        let f = Fixture::new();
        let target = f.targets().remove(0);
        let t = store::handle(
            &f.core,
            "chat_history_new",
            &Json::obj().with("mode", "review").with(
                "refs",
                vec![Json::obj().with("kind", "work").with("id", &target.id)],
            ),
        )
        .unwrap();
        let thread = t.get("id").str_or("");
        let original = Json::obj()
            .with("role", "assistant")
            .with("body", "Проверьте размерность.")
            .with("status", "done")
            .with(
                "transfer_targets",
                vec![Json::obj()
                    .with("work", &target.id)
                    .with("revision", &target.revision)],
            );
        store::append(&f.core, &thread, original.with("id", "test-answer")).unwrap();
        let req = Json::obj()
            .with("thread_id", &thread)
            .with("message_id", "test-answer");
        assert!(handle(
            &f.core,
            "chat_action_from_message",
            &req.clone().with("body", "Подмена")
        )
        .is_err());
        let preview = handle(&f.core, "chat_action_from_message", &req).unwrap();
        let c = preview.get("proposal");
        assert_eq!(
            c.get("rows").idx(0).get("after").as_str(),
            Some("Проверьте размерность.")
        );
        assert!(f.core.ws.lock().unwrap().outcomes[&target.id]
            .feedback
            .is_empty());
        handle(
            &f.core,
            "chat_action_confirm",
            &Json::obj()
                .with("thread_id", &thread)
                .with("action_id", c.get("action_id").clone())
                .with("revision", c.get("revision").clone()),
        )
        .unwrap();
        assert_eq!(
            f.core.ws.lock().unwrap().outcomes[&target.id].feedback,
            "Проверьте размерность."
        );
        assert!(handle(&f.core, "chat_action_from_message", &req).is_err());
    }
    #[test]
    fn failed_persistence_rolls_back_both_rows() {
        let f = Fixture::new();
        let p = f.card(r#"{"kind":"set_tag","targets":["W1","W2"],"tag":"manual","on":true}"#);
        let target = f.core.data_dir.join("session.json");
        if target.exists() {
            fs::remove_file(&target).unwrap()
        }
        fs::create_dir(&target).unwrap();
        assert!(handle(&f.core, "chat_action_confirm", &p).is_err());
        assert!(f
            .core
            .ws
            .lock()
            .unwrap()
            .works
            .iter()
            .all(|w| w.review_tags.is_empty()));
    }
    #[test]
    fn ignore_inline_and_unterminated_fences() {
        let mut a = "Это пример ```proverka-action\n{}\n```".into();
        assert!(take_block(&mut a).is_none());
        let mut b = "```proverka-action\n{}".into();
        assert!(take_block(&mut b).is_none());
        let mut c = format!("```proverka-action\n{}\n```", "[".repeat(128));
        assert!(take_block(&mut c).unwrap().is_err());
    }
}
