//! Предпросмотр массовых операций. Снимок относится к одной команде и не
//! заменяет дневной бэкап или одноразовое «Отменить» после удаления.
#[cfg(not(feature = "journal-only"))]
use super::intake;
use super::{
    api,
    core::{self, Core},
    crypto,
    journal::Journal,
    json::{self, Json},
    vault,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

const KEEP: usize = 8;
const STALE: &str = "После предпросмотра данные изменились. Повторите разбор.";
const LATER:&str="После этой операции были другие правки. Откат мог бы их затереть. Сначала отмените более поздние изменения.";
const KEYS: &[&str] = &[
    "rubrics",
    "penalties",
    "rules",
    "caps",
    "half_grades",
    "journal_opts",
    "attestation_rules",
];
pub(super) fn digest(b: &[u8]) -> String {
    vault::hex(&crypto::sha256(b))
}
fn fingerprint(j: &Json) -> String {
    digest(j.to_string().as_bytes())
}

fn name(method: &str, p: &Json) -> Result<&'static str, String> {
    Ok(match method {
        "import_planned" => "Импорт работ",
        "moodle_import" | "moodle_ws_fetch" => "Работы из Moodle",
        "moodle_import_grades" | "moodle_ws_grades" => "Оценки из Moodle",
        "journal_import_xlsx" if !p.get("dry").bool_or(true) => "Журнал из Excel",
        "journal_roster" => "Изменение списка группы",
        "journal_variants" => "Распределение вариантов",
        "journal_assign_subject" => "Назначение предмета столбцам",
        "journal_calcs" => "Расчётные столбцы журнала",
        "journal_fill" => "Оценки за несданные работы",
        "set_deadline" => "Срок сдачи и пересчёт",
        "set_work_assignment" if p.get("reset_results").bool_or(false) => "Изменение задания",
        "set_work_group" if p.get("reset_results").bool_or(false) => "Перенос работ в другую группу",
        "rubric_set" => "Пересчёт по рубрике",
        "set_settings"
            if !p.get("settings").as_obj().is_empty()
                && p.get("settings")
                    .as_obj()
                    .iter()
                    .all(|(k, _)| KEYS.contains(&k.as_str())) =>
        {
            if p.get("settings").get("journal_opts").is_null() && p.get("settings").get("attestation_rules").is_null() {
                "Пересчёт по правилам"
            } else {
                "Пересчёт журнала"
            }
        }
        _ => return Err("Команда не поддерживает предварительный расчёт.".into()),
    })
}

/// These commands mutate only committed journal state, not the workspace or work-grade rules.
pub(super) fn journal_only(method: &str, p: &Json) -> bool {
    matches!(method, "journal_fill" | "journal_calcs") ||
        (method == "set_settings" && !p.get("settings").as_obj().is_empty()
            && p.get("settings").as_obj().iter().all(|(k,_)| matches!(k.as_str(), "journal_opts" | "attestation_rules")))
}
fn scoped_snapshot(c: &Core, only_journal: bool) -> Result<Json, String> {
    #[cfg(feature = "journal-only")]
    let session = Json::Null;
    #[cfg(not(feature = "journal-only"))]
    let session = if only_journal { Json::Null } else {
        let ws = c.ws.lock().unwrap_or_else(|e| e.into_inner());
        c.session_document(&ws)
    };
    let journal = {
        let j = c.journal.lock().unwrap_or_else(|e| e.into_inner());
        j.ensure_readable()?;
        if let Some(err) = &j.save_error {
            return Err(err.clone());
        }
        j.checked_document()?
    };
    // Только правила оценивания. Поставщики, токены, сеть, вид и другие
    // настройки не записываются в историю и никогда не заменяются при откате.
    let mut rules = Json::obj();
    let settings = c.settings();
    for key in KEYS {
        if super::edition::hidden_setting(key) || (only_journal && !matches!(*key, "journal_opts" | "attestation_rules")) { continue; }
        rules.set(key, settings.get(key).clone());
    }
    Ok(Json::obj()
        .with("session", session)
        .with("journal", journal)
        .with("rules", rules))
}

fn snapshot(c: &Core) -> Result<Json, String> { scoped_snapshot(c, false) }

fn marks(state: &Json) -> Json {
    let mut data = state.get("session").clone();
    if let Some(Json::Arr(rows)) = data.get_mut("works") {
        for row in rows {
            if let Some(o) = row.get_mut("outcome") {
                // Идентификаторы и временный журнал меняются при перезапуске.
                for f in ["work_id", "phase", "log"] {
                    o.remove(f);
                }
            }
        }
    }
    let mut m = Json::obj()
        .with("session", fingerprint(&data))
        .with("journal", fingerprint(state.get("journal")));
    for (k, v) in state.get("rules").as_obj() {
        m.set(k, fingerprint(v));
    }
    m
}
fn stamp(state: &Json, method: &str, p: &Json) -> Result<String, String> {
    let mut doc = Json::obj()
        .with("method", method)
        .with("state", marks(state));
    if method == "import_planned" {
        doc.set("paths", p.get("paths").clone());
    } else {
        let mut params = p.clone();
        params.remove("tz");
        doc.set("params", params);
        if matches!(method, "journal_import_xlsx" | "moodle_import_grades")
            && !p.get("path").str_or("").is_empty()
        {
            doc.set(
                "source",
                digest(&vault::read_document(p.get("path").str_or("")).map_err(|e| e.to_string())?),
            );
        }
    }
    Ok(fingerprint(&doc))
}
pub(super) fn revision(c: &Core, m: &str, p: &Json) -> Result<String, String> {
    stamp(&scoped_snapshot(c, journal_only(m,p))?, m, p)
}

fn entry_map(state: &Json) -> BTreeMap<(String, String, String), Json> {
    state
        .get("journal")
        .get("entries")
        .as_arr()
        .iter()
        .map(|r| {
            let mut item = r.clone();
            item.remove("date");
            (
                (
                    r.get("group").str_or(""),
                    r.get("student").str_or(""),
                    r.get("code").str_or(""),
                ),
                item,
            )
        })
        .collect()
}
fn marks_count(state: &Json) -> usize {
    state
        .get("journal")
        .get("attendance")
        .as_obj()
        .iter()
        .flat_map(|(_, g)| g.as_obj())
        .map(|(_, days)| days.as_obj().len())
        .sum()
}
fn work_grades(state: &Json) -> BTreeMap<String, String> {
    state
        .get("session")
        .get("works")
        .as_arr()
        .iter()
        .filter(|w| !w.get("outcome").is_null())
        .map(|w| {
            (
                w.get("path").str_or(""),
                w.get("outcome").get("grade_text").str_or("—"),
            )
        })
        .collect()
}
fn comparisons(c: &Arc<Core>) -> Result<BTreeMap<(String, String), Json>, String> {
    let view = api::handle_inner(c, "journal", &Json::obj())?;
    let mut all = BTreeMap::new();
    for g in view.get("groups").as_arr() {
        for row in g.get("students").as_arr() {
            let mut values = Json::obj();
            for k in [
                "attestations",
                "avg",
                "att_percent",
                "att_present",
                "missing",
                "calc",
                "cells",
            ] {
                values.set(k, row.get(k).clone());
            }
            all.insert(
                (g.get("name").str_or(""), row.get("name").str_or("")),
                values,
            );
        }
    }
    Ok(all)
}

fn preview(c: &Arc<Core>, method: &str, p: &Json) -> Result<Json, String> {
    let title = name(method, p)?;
    let only_journal=journal_only(method,p);
    let before = scoped_snapshot(c, only_journal)?;
    let stamp = stamp(&before, method, p)?;
    let mut lines = Vec::<String>::new();
    let group = p.get("group").str_or("");
    if !group.is_empty() {
        lines.push(format!("Группа: {group}"));
    }
    if matches!(
        method,
        "moodle_import" | "moodle_ws_fetch" | "moodle_ws_grades"
    ) {
        // Не подключаемся к внешнему сервису и не распаковываем архив до согласия.
        if method == "moodle_ws_grades" {
            lines.push(
                if p.get("replace").bool_or(false) {
                    "Оценки и комментарии курса заменят совпадающие записи журнала."
                } else {
                    "Загрузятся новые оценки и отзывы, существующие оценки сохранятся."
                }
                .into(),
            );
        } else {
            lines.push("Добавятся новые работы и недостающие вложения существующих работ. Оценки в журнале сохранятся.".into());
            if p.get("roster").bool_or(false) {
                lines.push("Список группы будет дополнен.".into());
            }
        }
        lines.push("Точное число записей станет известно после чтения ответов Moodle.".into());
    } else {
        if method == "import_planned" {
            return Err("Сначала откройте разбор папки.".into());
        }
        // Список строго ограничен name(): только локальные расчёты, нет чтения
        // внешних адресов, запуска исполнителей или экспорта.
        let sim = c.preview_copy();
        let result = api::handle_inner(&sim, method, p)?;
        if matches!(method, "set_work_assignment" | "set_work_group") {
            let count = result.get("reset_count").i64_or(0);
            lines.push(format!("Потребуется проверить заново: {count}. Для этих работ прежние оценки останутся в истории и на прежнем месте в журнале, а разбор и комментарии будут сброшены."));
            if c.app_mode() != super::app_mode::Mode::Checking && (method == "set_work_group" || !p.get("new_group").str_or("").is_empty()) {
                lines.push("У работ с прежним заданием связанные записи журнала перейдут в новую группу.".into());
            }
        }
        if method == "journal_assign_subject" {
            lines.push(format!("Группа «{}», предмет «{}»: столбцов — {}, записей в них — {}.", p.get("group").str_or(""), p.get("subject").str_or(""), result.get("assigned_columns").i64_or(0), result.get("assigned_entries").i64_or(0)));
            lines.push("Семестры и оценки не изменятся. Правила аттестации и ручные итоги за группу не переносятся; расчётные итоги обновятся.".into());
        }
        let after = scoped_snapshot(&sim, only_journal)?;
        let a = work_grades(&before);
        let b = work_grades(&after);
        let mut delta = Vec::new();
        for (path, old) in &a {
            if let Some(new) = b.get(path).filter(|value| *value != old) {
                delta.push(format!("{old} → {new}"));
            }
        }
        if matches!(
            method,
            "moodle_import_grades" | "journal_import_xlsx" | "journal_fill"
        ) {
            let orig = entry_map(&before);
            let next = entry_map(&after);
            let additions = next.keys().filter(|key| !orig.contains_key(*key)).count();
            let changed = next
                .iter()
                .filter(|(k, v)| orig.get(*k).is_some_and(|x| x != *v))
                .count();
            lines.push(format!(
                "В журнале: новых оценок — {additions}, изменённых записей — {changed}."
            ));
            if method == "journal_import_xlsx" {
                lines.push(format!(
                    "Отметок посещаемости: {} → {}.",
                    marks_count(&before),
                    marks_count(&after)
                ));
                let groups=result.get("imported").get("groups").as_arr();
                let count=|key:&str|groups.iter().map(|g|g.get(key).i64_or(0)).sum::<i64>();
                if count("credits")+count("noncredits")+count("credit_kept")>0 {
                    lines.push(format!("Семестровые отметки: записать «+» — {}, «−» — {}; оставить ранее выставленные — {}.",count("credits"),count("noncredits"),count("credit_kept")));
                }
            }
        }
        if matches!(
            method,
            "journal_roster" | "moodle_import_grades" | "journal_import_xlsx" | "journal_variants"
        ) {
            let sizes = |s: &Json| s.get("journal").get("rosters").get(&group).as_arr().len();
            let group_size = sizes(&before);
            let future = sizes(&after);
            lines.push(format!(
                "Студентов в списке группы: {group_size} → {future}."
            ));
            if matches!(method, "journal_roster" | "journal_variants") {
                let count = |s: &Json| s.get("journal").get("assigned").get(&group).as_obj().len();
                lines.push(format!(
                    "Назначено вариантов: {} → {}.",
                    count(&before),
                    count(&after)
                ));
            }
        }
        if method == "journal_calcs"
            || (method == "set_settings" && (!p.get("settings").get("journal_opts").is_null() || !p.get("settings").get("attestation_rules").is_null()))
        {
            let orig = comparisons(c)?;
            let next = comparisons(&sim)?;
            let changed = next
                .iter()
                .filter(|(k, v)| orig.get(*k) != Some(*v))
                .count();
            lines.push(format!("Изменятся показатели у {changed} из {} студентов. Исходные оценки останутся в журнале.",orig.len()));
            if method == "journal_calcs" {
                lines.push(format!(
                    "Расчётных столбцов после сохранения: {}.",
                    p.get("calcs").as_arr().len()
                ));
            }
        } else if matches!(
            method,
            "set_settings" | "rubric_set" | "set_deadline" | "journal_roster" | "journal_variants"
        ) {
            if method == "set_deadline" {
                lines.push(format!(
                    "Изменение срока у {} работ.",
                    p.get("ids").as_arr().len()
                ));
            }
            lines.push(format!(
                "Изменится оценок в текущих работах: {}. Записанные в журнал оценки не изменятся.",
                delta.len()
            ));
            if !delta.is_empty() {
                lines.push(format!(
                    "Оценки: {}{}",
                    delta
                        .iter()
                        .take(10)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", "),
                    if delta.len() > 10 { " …" } else { "" }
                ));
            }
        }
        if method == "set_settings"
            && a.is_empty()
            && p.get("settings").get("journal_opts").is_null()
            && p.get("settings").get("attestation_rules").is_null()
        {
            return Ok(Json::obj().with("no_grades", true).with("revision", stamp));
        }
    }
    Ok(Json::obj()
        .with("title", title)
        .with("lines", lines)
        .with("revision", stamp))
}

fn backups(c: &Core) -> PathBuf {
    c.data_dir.join("backups")
}
fn entries(c: &Core) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(backups(c))
        .into_iter()
        .flatten()
        .flatten()
        .map(|x| x.path())
        .filter(|p| {
            p.is_file()
                && !p.is_symlink()
                && p.file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.starts_with("op-") && s.ends_with(".json"))
        })
        .collect();
    files.sort();
    files.reverse();
    files
}
fn save(path: &Path, op: &Json) -> Result<(), String> {
    vault::write_sealed_atomic(path, op.to_string().as_bytes())
        .map_err(|e| format!("Не удалось сохранить копию операции: {e}"))
}
fn load(path: &Path) -> Result<Json, String> {
    let data =
        vault::read_to_string(path).map_err(|e| format!("Копия операции недоступна: {e}"))?;
    json::parse(&data)
}

fn write_state(c: &Core, state: &Json, only_journal: bool) -> Result<(), String> {
    for (k, _) in state.get("rules").as_obj() {
        if !KEYS.contains(&k.as_str()) || super::edition::hidden_setting(k) || (only_journal && !matches!(k.as_str(),"journal_opts"|"attestation_rules")) {
            return Err("Неизвестное правило в копии.".into());
        }
    }
    let session = state.get("session");
    let journal = state.get("journal");
    if only_journal && !session.is_null() { return Err("Снимок журнала не должен содержать сессию.".into()); }
    if cfg!(feature = "journal-only") && !session.is_null() { return Err(super::edition::NEED_FULL.into()); }
    if !journal.is_null() {
        Journal::parse_document(&journal.to_string())?;
    }
    if !state.get("rules").as_obj().is_empty() {
        let mut st=c.settings.lock().unwrap_or_else(|e|e.into_inner());
        let mut next=st.clone();
        for (k,v) in state.get("rules").as_obj() {
            if v.is_null(){next.remove(k);}else{next.set(k,v.clone());}
        }
        if *st!=next {c.write_settings_file(&next)?;*st=next;}
    }
    #[cfg(feature = "checking-only")]
    let merged = if journal.is_null() { None } else {
        super::edition::roster_only(&c.data_dir.join("journal.json"), journal)?
    };
    #[cfg(feature = "checking-only")]
    let journal = merged.as_ref().unwrap_or(&Json::Null);
    if !journal.is_null() {
        if only_journal { c.replace_journal_document_current(journal)?; }
        else { c.replace_journal_document(journal, None)?; }
    }
    if !session.is_null() {
        vault::write_sealed_atomic(
            &c.data_dir.join("session.json"),
            session.to_string().as_bytes(),
        )
        .map_err(|e| e.to_string())?;
        c.reload_from_disk();
        c.ensure_loaded()?;
    }
    Ok(())
}
fn changed(before: &Json, after: &Json) -> (Json, Json) {
    let a = marks(before);
    let b = marks(after);
    let mut saved = Json::obj();
    let mut rules = Json::obj();
    let mut expected = Json::obj();
    for (k, v) in b.as_obj() {
        if a.get(k) == v {
            continue;
        }
        expected.set(k, v.clone());
        if matches!(k.as_str(), "session" | "journal") {
            saved.set(k, before.get(k).clone());
        } else {
            rules.set(k, before.get("rules").get(k).clone());
        }
    }
    if !rules.as_obj().is_empty() {
        saved.set("rules", rules);
    }
    (saved, expected)
}
fn rollback(c: &Core, record: &Json, current: &Json) -> Result<(), String> {
    let before = record.get("before");
    let checks = record.get("after");
    if checks.as_obj().is_empty() || checks.as_obj().iter().any(|(k, v)| current.get(k) != v) {
        return Err(LATER.into());
    }
    let session = before.get("session");
    if !session.is_null() {
        // Не заменять состояние частично, если файлы после импорта перемещены.
        for row in session
            .get("works")
            .as_arr()
            .iter()
            .chain(session.get("tasks").as_arr())
        {
            for p in
                std::iter::once(row.get("path").str_or("")).chain(row.get("sources").str_list())
            {
                if !Path::new(&p).is_file() {
                    return Err(format!(
                        "Исходный файл «{}» недоступен. Откат остановлен.",
                        core::file_name(&p)
                    ));
                }
            }
        }
    }
    let live = scoped_snapshot(c, record.get("journal_only").bool_or(false))?;
    if let Err(e) = write_state(c, before, record.get("journal_only").bool_or(false)) {
        let recover = write_state(c, &live, record.get("journal_only").bool_or(false));
        return Err(match recover {
            Ok(_) => format!("Откат не выполнен, данные сохранены: {e}"),
            Err(err) => {
                format!("Ошибка отката: {e}. Не удалось вернуть данные: {err}. Копия сохранена.")
            }
        });
    }
    Ok(())
}

fn apply(c: &Arc<Core>, method: &str, p: &Json, revision: &str) -> Result<Json, String> {
    let title = name(method, p)?;
    let only_journal=journal_only(method,p);
    let before = scoped_snapshot(c, only_journal)?;
    if stamp(&before, method, p)? != revision {
        return Err(STALE.into());
    }
    let dir = backups(c);
    fs::create_dir_all(&dir).map_err(|e| format!("Нельзя создать резервную копию: {e}"))?;
    let id = format!(
        "op-{}-{}.json",
        core::now_s(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    );
    let path = dir.join(&id);
    let mut record = Json::obj()
        .with("id", &id)
        .with("edition", super::edition::MARKER)
        .with("title", title)
        .with("journal_only", only_journal)
        .with("at", core::now_s())
        .with("before", before.clone());
    save(&path, &record)?;
    // Изменяем данные только после успешной записи снимка.
    let run = || -> Result<Json, String> {
        let mut result = if method == "import_planned" {
            #[cfg(feature = "journal-only")]
            return Err(super::edition::NEED_FULL.into());
            #[cfg(not(feature = "journal-only"))]
            intake::apply(c, p)?
        } else {
            api::handle_inner(c, method, p)?
        };
        let after = scoped_snapshot(c, only_journal)?;
        let (old, expected) = changed(&before, &after);
        if expected.as_obj().is_empty() {
            let _ = fs::remove_file(&path);
            return Ok(result);
        }
        if !old.get("session").is_null() {
            c.try_save_session()?;
        }
        if !old.get("rules").is_null() {
            c.try_save_settings()?;
        }
        record.set("before", old);
        record.set("after", expected);
        save(&path, &record)?;
        if method == "set_settings" {
            result = Json::obj().with("settings", result);
        }
        result.set("operation_id", id.as_str());
        for expired in entries(c).into_iter().skip(KEEP) {
            let _ = fs::remove_file(expired);
        }
        Ok(result)
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
        .unwrap_or_else(|_| Err("Ошибка применения изменений.".into()));
    if let Err(e) = result {
        // В том числе при сбое на этапе записи. Если до фактического
        // изменения дело не дошло, состояние и идентификаторы не трогаем.
        if scoped_snapshot(c, only_journal).is_ok_and(|s| marks(&s) == marks(&before)) || write_state(c, &before, only_journal).is_ok()
        {
            let _ = fs::remove_file(path);
            return Err(e);
        }
        return Err(format!(
            "{e} Автовосстановление не завершено. Снимок сохранён в резервных копиях."
        ));
    }
    result
}

pub(super) fn handle(c: &Arc<Core>, method: &str, p: &Json) -> Result<Json, String> {
    c.ensure_loaded()?;
    c.journal
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .ensure_readable()?;
    let command = p.get("target").str_or("");
    let params = p.get("params");
    match method {
        #[cfg(not(feature = "journal-only"))]
        "intake_plan" => intake::plan(c, p),
        "operation_preview" => preview(c, &command, params),
        "operation_apply" => apply(c, &command, params, &p.get("revision").str_or("")),
        "operation_history" => {
            let current = marks(&snapshot(c)?);
            let mut items = Vec::new();
            for file in entries(c).into_iter().take(KEEP) {
                let Ok(doc) = load(&file) else {
                    continue;
                };
                if !super::edition::FULL && doc.get("edition").as_str() != Some(super::edition::MARKER) { continue; }
                let guards = doc.get("after").as_obj();
                let ok = !guards.is_empty() && guards.iter().all(|(k, v)| current.get(k) == v);
                items.push(
                    Json::obj()
                        .with("id", doc.get("id").clone())
                        .with("at", doc.get("at").clone())
                        .with("title", doc.get("title").clone())
                        .with("can_restore", ok)
                        .with(
                            "reason",
                            if ok {
                                ""
                            } else if guards.is_empty() {
                                "Операция прервана. Автоматический откат недоступен."
                            } else {
                                LATER
                            },
                        ),
                );
            }
            Ok(Json::obj().with("list", items))
        }
        "operation_restore" => {
            let id = p.get("id").str_or("");
            let path = entries(c)
                .into_iter()
                .find(|f| f.file_name().and_then(|x| x.to_str()) == Some(&id))
                .ok_or("Копия этой операции не найдена.")?;
            let doc = load(&path)?;
            if doc.get("id").as_str() != Some(&id) {
                return Err("Повреждена копия этой операции.".into());
            }
            if !super::edition::FULL && doc.get("edition").as_str() != Some(super::edition::MARKER) {
                return Err(super::edition::NEED_FULL.into());
            }
            rollback(c, &doc, &marks(&snapshot(c)?))?;
            let _ = fs::remove_file(path);
            c.cleanup_moodle();
            Ok(c.state_json().with("undone", doc.get("title").clone()))
        }
        _ => Err("Неизвестная операция.".into()),
    }
}

#[cfg(test)]
mod tests;
