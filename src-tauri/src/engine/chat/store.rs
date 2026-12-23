//! История диалогов в хранилище профиля. Ничего из импортированного текста
//! не интерпретируется как команда. Записи + копии обычных файлов, не оригиналы.
use super::super::{
    api,
    core::{self, Core, Outcome},
    crypto,
    json::{self, Json},
    operations::digest,
    report::{self, Block},
    vault,
};
use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

const MAX_FILE: usize = 20 * 1024 * 1024;
const MAX_BATCH: usize = 60 * 1024 * 1024;
const MAX_STORE: usize = 64 * 1024 * 1024;
const MAX_BLOBS: usize = 256 * 1024 * 1024;
const MAX_EXPORT: usize = 128 * 1024 * 1024;
const MAX_EXCERPT: usize = 120_000;
const LIMIT_THREADS: usize = 10_000;
const KIND: &str = "proverka-chat-export";
static STORE: Mutex<()> = Mutex::new(());

fn lock(core: &Core) -> Result<std::sync::MutexGuard<'static, ()>, String> {
    let guard = STORE.lock().unwrap_or_else(|e| e.into_inner());
    if core.preview_only {
        return Err("История недоступна в режиме предпросмотра.".into());
    }
    core.ensure_loaded()?;
    Ok(guard)
}
fn fresh_id() -> Result<String, String> {
    Ok(vault::hex(&crypto::random(16)?))
}
fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}
fn root(core: &Core) -> PathBuf {
    core.data_dir.join("chat")
}
fn state(core: &Core) -> PathBuf {
    root(core).join("history.json")
}
fn blob(core: &Core, id: &str) -> Result<PathBuf, String> {
    if !valid_id(id) {
        return Err("Неверный идентификатор вложения".into());
    }
    let dir = root(core).join("blobs");
    if dir.exists() && !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
        return Err("Недоступен каталог вложений".into());
    }
    Ok(dir.join(id))
}
fn check_root(core: &Core) -> Result<(), String> {
    let p = root(core);
    if p.exists() && !fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir()) {
        return Err("Недоступен каталог чатов".into());
    }
    Ok(())
}
fn empty() -> Json {
    Json::obj()
        .with("schema_version", 1)
        .with("threads", Json::arr())
}
fn load(core: &Core) -> Result<Json, String> {
    check_root(core)?;
    let p = state(core);
    match fs::symlink_metadata(&p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(empty()),
        Err(e) => Err(e.to_string()),
        Ok(m) if !m.is_file() || m.len() > MAX_STORE as u64 + 64 => {
            Err("Недоступная или слишком большая история чатов".into())
        }
        Ok(_) => {
            let s = vault::read_to_string(&p)
                .map_err(|e| format!("Не удалось прочитать историю: {e}"))?;
            let j = json::parse(&s)?;
            if j.get("schema_version").as_f64() != Some(1.0)
                || !matches!(j.get("threads"), Json::Arr(_))
            {
                return Err("Неизвестный формат истории. Данные не были изменены.".into());
            }
            Ok(j)
        }
    }
}
fn save(core: &Core, doc: &Json) -> Result<(), String> {
    let s = doc.to_string();
    if s.len() > MAX_STORE {
        return Err(
            "История достигла лимита 64 МиБ. Экспортируйте и удалите старые диалоги.".into(),
        );
    }
    check_root(core)?;
    fs::create_dir_all(root(core)).map_err(|e| e.to_string())?;
    vault::write_sealed_atomic(&state(core), s.as_bytes())
        .map_err(|e| format!("История не сохранена: {e}"))
}
fn threads(doc: &mut Json) -> &mut Vec<Json> {
    match doc.get_mut("threads").unwrap() {
        Json::Arr(v) => v,
        _ => unreachable!(),
    }
}
fn find<'a>(doc: &'a Json, id: &str) -> Result<&'a Json, String> {
    doc.get("threads")
        .as_arr()
        .iter()
        .find(|t| t.get("id").as_str() == Some(id))
        .ok_or_else(|| "Диалог не найден".into())
}
fn find_mut<'a>(doc: &'a mut Json, id: &str) -> Result<&'a mut Json, String> {
    threads(doc)
        .iter_mut()
        .find(|t| t.get("id").as_str() == Some(id))
        .ok_or_else(|| "Диалог не найден".into())
}
fn arr_mut<'a>(j: &'a mut Json, key: &str) -> &'a mut Vec<Json> {
    if !matches!(j.get(key), Json::Arr(_)) {
        j.set(key, Json::arr());
    }
    match j.get_mut(key).unwrap() {
        Json::Arr(v) => v,
        _ => unreachable!(),
    }
}
fn clip(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
fn val(j: &Json, key: &str) -> String {
    j.get(key).str_or("")
}
fn thread_id(p: &Json) -> String {
    p.get("thread_id")
        .as_str()
        .unwrap_or(p.get("id").as_str().unwrap_or(""))
        .to_owned()
}
fn referenced(j: &Json) -> HashSet<String> {
    j.get("threads")
        .as_arr()
        .iter()
        .flat_map(|t| t.get("attachments").as_arr().iter())
        .filter_map(|a| {
            a.get("blob_id")
                .as_str()
                .filter(|s| valid_id(s))
                .map(str::to_owned)
        })
        .collect()
}
fn undo_path(core: &Core) -> PathBuf {
    core.data_dir.join("undo").join("chat-history.json")
}
fn undo_marker(core: &Core) -> PathBuf {
    core.data_dir.join("undo").join("chat-after.json")
}
fn forget_chat_undo(core: &Core) {
    let _ = fs::remove_file(undo_path(core));
    let _ = fs::remove_file(undo_marker(core));
}
fn undo_document(core: &Core) -> Option<Json> {
    if undo_marker(core).is_file() {
        vault::read_to_string(undo_path(core))
            .ok()
            .and_then(|s| json::parse(&s).ok())
    } else {
        None
    }
}
pub(crate) fn check_undo(core: &Core) -> Result<(), String> {
    if !undo_marker(core).is_file() {
        return Ok(());
    }
    let _guard = lock(core)?;
    let marker = vault::read_to_string(undo_marker(core)).map_err(|e| e.to_string())?;
    if digest(load(core)?.to_string().as_bytes()) != marker {
        return Err(
            "После импорта история диалогов изменилась. Отмена могла бы потерять новые сообщения."
                .into(),
        );
    }
    if undo_document(core).is_none() {
        return Err("Копия истории для отмены недоступна".into());
    }
    Ok(())
}
pub(crate) fn restore_undo(core: &Core) -> Result<(), String> {
    if !undo_marker(core).is_file() {
        return Ok(());
    }
    let _guard = lock(core)?;
    let marker = vault::read_to_string(undo_marker(core)).map_err(|e| e.to_string())?;
    if digest(load(core)?.to_string().as_bytes()) != marker {
        return Err("После импорта история изменилась".into());
    }
    let doc = undo_document(core).ok_or("Копия истории для отмены недоступна")?;
    save(core, &doc)?;
    forget_chat_undo(core);
    gc(core, &doc);
    Ok(())
}
fn gc(core: &Core, doc: &Json) {
    // Без успешно прочитанного манифеста вызывать нельзя. undo/чатов не содержит:
    // явное удаление не должно тайно восстанавливать исходные вложения.
    let mut keep = referenced(doc);
    if undo_marker(core).is_file() {
        let Some(old) = undo_document(core) else {
            return;
        };
        keep.extend(referenced(&old));
    }
    let path = root(core).join("blobs");
    if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
        return;
    }
    if let Ok(rd) = fs::read_dir(path) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if e.file_type().is_ok_and(|t| t.is_file())
                && ((valid_id(&name) && !keep.contains(&name))
                    || name.strip_suffix(".tmp").is_some_and(valid_id))
            {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}
fn check_key(o: &Outcome) -> String {
    if !o.chat_check_id.is_empty() {
        return o.chat_check_id.clone();
    }
    digest(
        format!(
            "legacy-check\0{}\0{}\0{}\0{}",
            o.checked_at,
            o.model,
            o.fingerprint,
            o.llm.to_string()
        )
        .as_bytes(),
    )
}
/// IDs в UI относятся к текущей очереди. Сохраняем устойчивые ID + минимальный
/// снимок контекста, а не ключ, который может принадлежать другой работе после рестарта.
pub(super) fn canonical(core: &Core, refs: &Json, strict: bool) -> Result<Vec<Json>, String> {
    if refs.as_arr().len() > 40 {
        return Err("Слишком много объектов в диалоге".into());
    }
    let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    let mut result = Vec::new();
    for r in refs.as_arr() {
        let kind = val(r, "kind");
        let id = val(r, "id");
        if id.len() > 1024 {
            return Err("Неверный идентификатор объекта".into());
        }
        match kind.as_str() {
            "work" => {
                let sid = val(r, "submission_id");
                let w = ws.works.iter().find(|w| {
                    if sid.is_empty() {
                        w.id == id || w.submission_id == id
                    } else {
                        w.submission_id == sid
                    }
                });
                if let Some(w) = w {
                    let mut row = Json::obj()
                        .with("kind", "work")
                        .with("id", &w.id)
                        .with("submission_id", &w.submission_id)
                        .with("revision", &w.revision)
                        .with("label", &w.name)
                        .with("group", &w.group)
                        .with("semester", &w.semester)
                        .with("student", &w.student)
                        .with("status", "live");
                    if let Some(o) = ws
                        .outcomes
                        .get(&w.id)
                        .filter(|o| o.status == "done" || o.checked_at > 0)
                    {
                        row.set("check_id", check_key(o));
                        // Снимок рассчитанного результата: не хранить пути или сетевые ключи.
                        row.set(
                            "snapshot",
                            Json::obj()
                                .with("grade", o.final_grade())
                                .with("model", &o.model)
                                .with("checked_at", o.checked_at)
                                .with("llm", o.llm.clone())
                                .with("reasons", o.reasons.as_slice())
                                .with("review", o.review.as_slice())
                                .with("source_text", clip(&w.visible, MAX_EXCERPT)),
                        );
                    }
                    result.push(row);
                } else if strict {
                    return Err("Работа больше не найдена. Повторите выбор.".into());
                } else {
                    let mut r = r.clone();
                    r.set("status", "unresolved");
                    r.remove("snapshot");
                    result.push(r);
                }
            }
            "assignment" | "task" => {
                let set = ws.sets.iter().find(|s| s.id == id).or_else(|| {
                    ws.tasks
                        .iter()
                        .find(|t| t.id == id)
                        .and_then(|t| ws.sets.iter().find(|s| s.id == t.set_id()))
                });
                if let Some(s) = set {
                    result.push(
                        Json::obj()
                            .with("kind", "assignment")
                            .with("id", &s.id)
                            .with("label", &s.title)
                            .with("scope", &s.scope)
                            .with("semester", &s.semester)
                            .with("status", "live"),
                    );
                } else if strict {
                    return Err("Задание больше не найдено".into());
                } else {
                    let mut r = r.clone();
                    r.set("status", "unresolved");
                    result.push(r);
                }
            }
            "student" | "group" => {
                // Keep the explicit semester/subject on typed refs: dropping either
                // would silently widen the selected journal data before consent.
                for field in ["subject","semester"]{
                    let value=val(r,field);
                    if value.chars().count()>250||value.chars().any(char::is_control){return Err("Некорректная область ссылки".into())}
                }
                // Журнал разрешает профили студента с учётом группы. UI передаёт
                // его ID, но имя никогда не используется для обратной привязки чата при импорте.
                result.push(
                    Json::obj()
                        .with("kind", kind)
                        .with("id", id)
                        .with("group", val(r, "group"))
                        .with("subject",val(r,"subject"))
                        .with("semester",val(r,"semester"))
                        .with("label", clip(&val(r, "label"), 250))
                        .with("name", clip(&val(r, "name"), 250)),
                );
            }
            _ => return Err("Неизвестный тип ссылки".into()),
        }
    }
    Ok(result)
}
fn reconcile_locked(core: &Core, doc: &mut Json, live: &[Json]) -> Result<(), String> {
    let mut changed = false;
    for t in threads(doc) {
        if t.get("detached").bool_or(false) || t.get("archived").bool_or(false) {
            continue;
        }
        let mut refs = t.get("refs").as_arr().to_vec();
        let owner = t.get("owner").clone();
        for r in &mut refs {
            if val(r, "kind") != "work" || r.get("status").as_str() == Some("removed") {
                continue;
            }
            let sid = val(r, "submission_id");
            // Сопоставление строго по устойчивому ID.
            let cur = live
                .iter()
                .find(|w| w.get("submission_id").as_str() == Some(sid.as_str()));
            let Some(cur) = cur else {
                if r.get("status").as_str() != Some("unresolved") {
                    r.set("status", "unresolved");
                    r.remove("snapshot");
                    changed = true;
                }
                continue;
            };
            let old = val(r, "check_id");
            if val(cur, "revision") != val(r, "revision")
                || (!old.is_empty()
                    && val(cur, "check_id") != old
                    && !val(cur, "check_id").is_empty())
            {
                if val(owner.get("work"), "submission_id") == sid {
                    t.set("archived", true);
                    t.set("status", "archived");
                    t.set(
                        "archived_reason",
                        "Новая версия проверки или исходных файлов",
                    );
                    changed = true;
                }
                if r.get("status").as_str() != Some("archived") {
                    r.set("status", "archived");
                    changed = true;
                }
            } else if r.get("id") != cur.get("id") {
                r.set("id", val(cur, "id"));
                changed = true;
            }
        }
        t.set("refs", Json::Arr(refs));
    }
    if changed {
        save(core, doc)?
    }
    Ok(())
}
fn live_works(core: &Core) -> Vec<Json> {
    let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    ws.works
        .iter()
        .map(|w| {
            let key = ws
                .outcomes
                .get(&w.id)
                .filter(|o| o.status == "done" || o.checked_at > 0)
                .map(check_key)
                .unwrap_or_default();
            Json::obj()
                .with("submission_id", &w.submission_id)
                .with("id", &w.id)
                .with("revision", &w.revision)
                .with("check_id", key)
        })
        .collect()
}
pub(crate) fn prune(core: &Core) -> Result<(), String> {
    let days = core.settings().get("chat_retention_days").i64_or(0);
    let _guard = lock(core)?;
    let mut doc = load(core)?;
    if [7, 30, 90, 180].contains(&days) {
        let cutoff = core::now_s().saturating_sub(days as u64 * 86400);
        let old = threads(&mut doc).len();
        threads(&mut doc).retain(|t| t.get("updated_at").i64_or(0).max(0) as u64 >= cutoff);
        if old != threads(&mut doc).len() {
            save(core, &doc)?;
            forget_chat_undo(core);
        }
    }
    gc(core, &doc);
    // Временный файл, не ставший зафиксированным состоянием, не является
    // резервной копией. Его можно убрать только после чтения всей истории.
    let _ = fs::remove_file(root(core).join("history.json.tmp"));
    Ok(())
}
pub(crate) fn delete_owners(
    core: &Core,
    submissions: &[String],
    assignments: &[String],
) -> Result<(), String> {
    let _guard = lock(core)?;
    let mut doc = load(core)?;
    let old = doc.clone();
    threads(&mut doc).retain(|t| {
        let owner = t.get("owner");
        !submissions.contains(&val(owner.get("work"), "submission_id"))
            && !assignments.contains(&val(owner.get("assignment"), "id"))
    });
    let sanitize = |r: &mut Json| {
        if submissions.contains(&val(r, "submission_id"))
            || (matches!(r.get("kind").as_str(), Some("assignment" | "task"))
                && assignments.contains(&val(r, "id")))
        {
            r.set("status", "removed");
            r.remove("snapshot");
            r.remove("id");
        }
    };
    for t in threads(&mut doc) {
        for r in arr_mut(t, "refs") {
            sanitize(r)
        }
        for m in arr_mut(t, "messages") {
            for r in arr_mut(m, "refs") {
                sanitize(r)
            }
        }
    }
    if doc != old {
        save(core, &doc)?;
        forget_chat_undo(core);
        gc(core, &doc)
    }
    Ok(())
}
pub(crate) fn remap_assignment(core: &Core, old: &str, new: &str) -> Result<(), String> {
    if old == new {
        return Ok(());
    }
    let _guard = lock(core)?;
    let mut doc = load(core)?;
    let remap = |r: &mut Json| {
        if matches!(r.get("kind").as_str(), Some("assignment" | "task"))
            && r.get("id").as_str() == Some(old)
            && r.get("status").as_str() != Some("removed")
        {
            r.set("id", new);
        }
    };
    let before = doc.clone();
    for t in threads(&mut doc) {
        if let Some(owner) = t.get_mut("owner") {
            if let Some(a) = owner.get_mut("assignment") {
                remap(a)
            }
        }
        for r in arr_mut(t, "refs") {
            remap(r)
        }
        for m in arr_mut(t, "messages") {
            for r in arr_mut(m, "refs") {
                remap(r)
            }
        }
    }
    if doc != before {
        save(core, &doc)?
    }
    Ok(())
}
pub(super) fn get(core: &Core, thread: &str) -> Result<Json, String> {
    let live = live_works(core);
    let _guard = lock(core)?;
    let mut doc = load(core)?;
    reconcile_locked(core, &mut doc, &live)?;
    let mut t = find(&doc, thread)?.clone();
    t.set(
        "draft_attachments",
        t.get("attachments")
            .as_arr()
            .iter()
            .filter(|a| a.get("draft").bool_or(false))
            .cloned()
            .collect::<Vec<_>>(),
    );
    Ok(t)
}
pub(super) fn append(core: &Core, thread: &str, mut message: Json) -> Result<(), String> {
    let incoming = message.get("refs").as_arr().to_vec();
    let mut refs = canonical(core, message.get("refs"), false)?;
    for (old, new) in incoming.iter().zip(refs.iter_mut()) {
        if old.get("kind").as_str() == Some("work")
            && !val(old, "submission_id").is_empty()
            && old.get("submission_id") == new.get("submission_id")
            && (old.get("revision") != new.get("revision")
                || old.get("check_id") != new.get("check_id"))
        {
            *new = old.clone();
            new.set("status", "archived");
        }
    }
    message.set("refs", Json::Arr(refs));
    let live = live_works(core);
    let _guard = lock(core)?;
    let mut doc = load(core)?;
    reconcile_locked(core, &mut doc, &live)?;
    let t = find_mut(&mut doc, thread)?;
    if (t.get("archived").bool_or(false) && message.get("role").as_str() != Some("assistant"))
        || t.get("detached").bool_or(false)
    {
        return Err("Архив только для чтения. Начните новый диалог.".into());
    }
    let mid = val(&message, "id");
    if mid.is_empty() {
        message.set("id", fresh_id()?);
    } else if t
        .get("messages")
        .as_arr()
        .iter()
        .any(|m| m.get("id").as_str() == Some(mid.as_str()))
    {
        return Ok(());
    }
    if message.get("body").str_or("").chars().count() > 400_000 {
        return Err("Сообщение слишком длинное".into());
    }
    let mut attached = Vec::new();
    let mut ids = HashSet::new();
    let mut total = 0usize;
    for a in message.get("attachments").as_arr() {
        let id = a
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| val(a, "id"));
        let a = t
            .get("attachments")
            .as_arr()
            .iter()
            .find(|v| v.get("id").as_str() == Some(id.as_str()))
            .ok_or("Вложение отсутствует в этом диалоге")?;
        if ids.insert(id) {
            total = total.saturating_add(a.get("size").i64_or(0).max(0) as usize);
            let mut meta = a.clone();
            meta.remove("draft");
            attached.push(meta);
        }
    }
    if ids.len() > 8 || total > MAX_BATCH {
        return Err("Не более восьми файлов и 60 МиБ на одно сообщение".into());
    }
    for a in arr_mut(t, "attachments") {
        if ids.contains(&val(a, "id")) {
            a.set("draft", false)
        }
    }
    message.set("attachments", attached);
    if message.get("created_at").is_null() {
        message.set("created_at", core::now_s());
    }
    t.set("updated_at", core::now_s());
    arr_mut(t, "messages").push(message);
    save(core, &doc)
}
pub(super) fn set_action_status(
    core: &Core,
    thread: &str,
    id: &str,
    status: &str,
) -> Result<(), String> {
    let _guard = lock(core)?;
    let mut doc = load(core)?;
    let t = find_mut(&mut doc, thread)?;
    let mut changed = false;
    for m in arr_mut(t, "messages") {
        for p in arr_mut(m, "proposals") {
            if p.get("action_id").as_str() == Some(id) {
                p.set("status", status);
                p.remove("token");
                p.remove("nonce");
                p.set("resolved_at", core::now_s());
                if matches!(status, "applied" | "rejected" | "superseded") {
                    p.set("resolved_by", "local_teacher")
                }
                changed = true;
            }
        }
    }
    if changed {
        save(core, &doc)?
    }
    Ok(())
}
pub(super) fn attachment(core: &Core, thread: &str, id: &str) -> Result<Json, String> {
    let _guard = lock(core)?;
    let doc = load(core)?;
    find(&doc, thread)?
        .get("attachments")
        .as_arr()
        .iter()
        .find(|v| v.get("id").as_str() == Some(id))
        .cloned()
        .ok_or("Вложение не найдено".into())
}
fn read_attachment(core: &Core, a: &Json) -> Result<Vec<u8>, String> {
    let id = val(a, "blob_id");
    if id.is_empty() {
        return Err("Оригинал не включён в импорт.".into());
    }
    let path = blob(core, &id)?;
    if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE as u64 + 64) {
        return Err("Копия вложения недоступна".into());
    }
    let bytes = vault::read_document(&path).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_FILE
        || bytes.len() != a.get("size").i64_or(-1) as usize
        || digest(&bytes) != val(a, "digest")
    {
        return Err("Копия вложения повреждена".into());
    }
    Ok(bytes)
}
pub(super) fn attachment_bytes(
    core: &Core,
    thread: &str,
    id: &str,
) -> Result<(String, Vec<u8>), String> {
    let _guard = lock(core)?;
    let doc = load(core)?;
    let a = find(&doc, thread)?
        .get("attachments")
        .as_arr()
        .iter()
        .find(|x| x.get("id").as_str() == Some(id))
        .ok_or("Вложение не найдено")?;
    Ok((val(a, "name"), read_attachment(core, a)?))
}
fn preview(core: &Core, thread: &str, id: &str) -> Result<Json, String> {
    let mut a = attachment(core, thread, id)?;
    // Только штатный локальный рендерер. SVG/HTML/Office не возвращаем
    // в виде исполнимого data-url: здесь доступны извлечённый текст и факты.
    let mime = match a.get("format").as_str() {
        Some("pdf") => Some("application/pdf"),
        Some("jpg" | "jpeg") => Some("image/jpeg"),
        Some("png") => Some("image/png"),
        Some("webp") => Some("image/webp"),
        _ => None,
    };
    if let Some(mime) = mime {
        if a.get("blob_id").as_str().is_some() {
            let (_, bytes) = attachment_bytes(core, thread, id)?;
            // Проверяем сигнатуру, чтобы расширение не превратило активный
            // документ в изображение или PDF.
            let magic = match mime {
                "application/pdf" => bytes.starts_with(b"%PDF-"),
                "image/jpeg" => bytes.starts_with(&[0xff, 0xd8, 0xff]),
                "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
                "image/webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
                _ => false,
            };
            if magic {
                a.set("b64", api::b64(&bytes));
                a.set("mime", mime);
            }
        }
    }
    a.remove("blob_id");
    Ok(a)
}
fn pdf_text(core: &Core, p: &Json) -> Result<Json, String> {
    let _guard = lock(core)?;
    let mut doc = load(core)?;
    let t = find_mut(&mut doc, &thread_id(p))?;
    let id = val(p, "attachment_id");
    let a = arr_mut(t, "attachments")
        .iter_mut()
        .find(|a| {
            val(a, "id") == id
                && a.get("draft").bool_or(false)
                && a.get("format").as_str() == Some("pdf")
        })
        .ok_or("Черновик PDF не найден")?;
    read_attachment(core, a)?;
    let text = val(p, "text");
    let text = clip(&text, MAX_EXCERPT);
    let status = if text.trim().is_empty() {
        "no_text"
    } else {
        "ready"
    };
    a.set("excerpt", text);
    a.set("status", status);
    a.set("needs_pdf", false);
    a.set("notes",vec!["Текст получен локальным PDF.js; изображения/сканы без текста требуют OCR. В модель передаётся только показанный текст.".to_owned()]);
    let result = a.clone();
    save(core, &doc)?;
    Ok(result)
}
fn pick_file(path: &str, limit: usize) -> Result<Vec<u8>, String> {
    let p = Path::new(path);
    let m = fs::symlink_metadata(p).map_err(|_| "Файл недоступен")?;
    if !m.is_file() || m.len() > limit as u64 {
        return Err("Ожидается обычный файл допустимого размера".into());
    }
    let h = fs::File::open(p).map_err(|_| "Не удалось открыть выбранный файл")?;
    // Проверяем фактический размер открытого объекта, не только его имя.
    if !h.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("Ожидается обычный файл".into());
    }
    let mut bytes = Vec::new();
    h.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err("Файл превышает лимит".into());
    }
    Ok(bytes)
}
fn used_bytes(core: &Core) -> usize {
    fs::read_dir(root(core).join("blobs"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .fold(0usize, |s, m| s.saturating_add(m.len() as usize))
}
fn stage(core: &Core, p: &Json) -> Result<Json, String> {
    let id = thread_id(p);
    let paths = p.get("paths").str_list();
    if paths.is_empty() || paths.len() > 8 {
        return Err("Выберите от одного до восьми файлов".into());
    }
    let mut materials = Vec::new();
    let mut total = 0usize;
    core.ensure_loaded()?;
    for path in paths {
        let bytes = pick_file(&path, MAX_FILE)?;
        let bytes = if vault::is_sealed(&bytes) {
            vault::read_document(&path).map_err(|e| e.to_string())?
        } else {
            bytes
        };
        total = total.saturating_add(bytes.len());
        if total > MAX_BATCH {
            return Err("Вложения превышают 60 МиБ".into());
        }
        materials.push((core::file_name(&path), bytes));
    }
    stage_items(core, &id, materials)
}
/// Буфер обмена не проходит через временный незашифрованный файл.
// Native Tauri clipboard route; standalone devserver does not call it.
#[allow(dead_code)]
pub(crate) fn stage_image(core: &Core, thread: &str, bytes: &[u8]) -> Result<Json, String> {
    if !core.checking_enabled() {
        return Err("Откройте режим проверки".into());
    }
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.len() > MAX_FILE {
        return Err("В буфере ожидается PNG до 20 МиБ".into());
    }
    stage_items(
        core,
        thread,
        vec![("Изображение.png".to_owned(), bytes.to_vec())],
    )
}
fn stage_items(core: &Core, id: &str, items: Vec<(String, Vec<u8>)>) -> Result<Json, String> {
    let mut prepared = Vec::new();
    let mut added = 0usize;
    // Парсинг делаем вне замка хранилища; перед записью заново проверяем диалог.
    core.ensure_loaded()?;
    for (name, bytes) in items {
        let ext = core::ext_of(&name);
        if !core::SUPPORTED.contains(&ext.as_str()) {
            return Err(format!("Формат .{ext} не поддерживается"));
        }
        if bytes.len() > MAX_FILE {
            return Err("Файл превышает 20 МиБ".into());
        }
        added = added.saturating_add(bytes.len());
        if added > MAX_BATCH {
            return Err("Вложения превышают 60 МиБ".into());
        }
        super::visible::reject_nested_office(&name, &bytes)?;
        let extracted = core::extract_safe(&name, &bytes)?;
        let text = extracted.visible();
        let mut notes = extracted.notes;
        if extracted.needs_pdf {
            notes.push("Из PDF извлекается не весь текст: нужен PDF/OCR-просмотр. Модели передаётся только доступный текст.".into())
        }
        if extracted.needs_images || extracted.images > 0 {
            notes.push("Изображения хранятся локально. Внешним моделям не отправляются; для локальной модели нужна поддержка изображений.".into())
        }
        if text.chars().count() > MAX_EXCERPT {
            notes.push("Текст ограничен первыми 120 000 символами.".into())
        }
        let meta = Json::obj()
            .with("id", fresh_id()?)
            .with("blob_id", fresh_id()?)
            .with("name", clip(&name, 255))
            .with("size", bytes.len())
            .with("digest", digest(&bytes))
            .with("format", ext)
            .with("excerpt", clip(&text, MAX_EXCERPT))
            .with("notes", notes)
            .with("draft", true)
            .with("available", true)
            .with("needs_pdf", extracted.needs_pdf)
            .with("images", extracted.images)
            .with(
                "status",
                if text.trim().is_empty() {
                    "no_text"
                } else {
                    "ready"
                },
            );
        prepared.push((meta, bytes));
    }
    let _guard = lock(core)?;
    let mut doc = load(core)?;
    let t = find_mut(&mut doc, &id)?;
    if t.get("archived").bool_or(false) || t.get("detached").bool_or(false) {
        return Err("Архив только для чтения".into());
    }
    let draft: Vec<_> = t
        .get("attachments")
        .as_arr()
        .iter()
        .filter(|a| a.get("draft").bool_or(false))
        .collect();
    let draft_size = draft
        .iter()
        .map(|a| a.get("size").i64_or(0).max(0) as usize)
        .sum::<usize>();
    if draft.len() + prepared.len() > 8
        || draft_size.saturating_add(added) > MAX_BATCH
        || used_bytes(core).saturating_add(added) > MAX_BLOBS
    {
        return Err("Лимит вложений: восемь файлов, 60 МиБ на черновик, 256 МиБ на историю. Уберите лишние.".into());
    }
    let mut metas = Vec::new();
    let mut wrote = Vec::new();
    let result = (|| -> Result<(), String> {
        for (meta, bytes) in prepared {
            let dest = blob(core, &val(&meta, "blob_id"))?;
            fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
            if dest.exists() {
                return Err("Коллизия идентификатора файла".into());
            }
            vault::write_sealed_atomic(&dest, &bytes).map_err(|e| e.to_string())?;
            wrote.push(dest);
            metas.push(meta);
        }
        arr_mut(find_mut(&mut doc, &id)?, "attachments").extend(metas.iter().cloned());
        save(core, &doc)
    })();
    if let Err(e) = result {
        for f in wrote {
            let _ = fs::remove_file(f);
        }
        return Err(e);
    }
    Ok(Json::obj()
        .with("items", metas.clone())
        .with("attachments", metas))
}
fn filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 1024
        && !name.contains(['/', '\\', '\0'])
        && name != "."
        && name != ".."
}
fn export_doc(
    core: &Core,
    doc: &Json,
    selected: Option<&str>,
    include_files: bool,
) -> Result<Json, String> {
    let rows = if let Some(id) = selected {
        vec![find(doc, id)?.clone()]
    } else {
        doc.get("threads").as_arr().to_vec()
    };
    let mut total = 0usize;
    let mut result = Vec::new();
    for mut t in rows {
        // Храним только отправленные вложения; незавершённый черновик не переносим.
        arr_mut(&mut t, "attachments").retain(|a| !a.get("draft").bool_or(false));
        for a in arr_mut(&mut t, "attachments") {
            let raw = val(a, "blob_id");
            a.remove("blob_id");
            if include_files && !raw.is_empty() {
                let p = blob(core, &raw)?;
                let data = vault::read_document(&p)
                    .map_err(|e| format!("Не удалось прочитать вложение: {e}"))?;
                if data.len() > MAX_FILE || digest(&data) != val(a, "digest") {
                    return Err("Вложение изменилось или повреждено".into());
                }
                total = total.saturating_add(data.len());
                if total > MAX_BATCH {
                    return Err("Выбрано более 60 МиБ вложений для переноса. Экспортируйте меньшую подборку.".into());
                }
                a.set("data", api::b64(&data));
            }
        }
        // Сообщения содержат только ID уже описанных файлов; внутренние ключи разрешения не переносим.
        for m in arr_mut(&mut t, "messages") {
            for a in arr_mut(m, "attachments") {
                a.remove("blob_id");
                a.remove("data");
            }
            m.remove("send_scope");
            m.remove("authorization");
            m.remove("confirmation");
            for proposal in arr_mut(m, "proposals") {
                proposal.remove("token");
                proposal.remove("nonce");
                proposal.remove("confirmation_token");
                proposal.set("status", "imported_read_only");
            }
        }
        result.push(t);
    }
    Ok(Json::obj()
        .with("kind", KIND)
        .with("schema_version", 1)
        .with("exported_at", core::now_s())
        .with("profile_id", val(doc, "profile_id"))
        .with("threads", result))
}
pub(crate) fn package_export(
    core: &Core,
    works: Option<&[String]>,
    groups: Option<&[String]>,
    include_files: bool,
) -> Result<Json, String> {
    let selected = if let Some(paths) = works {
        let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
        Some(
            ws.works
                .iter()
                .filter(|w| paths.contains(&w.path))
                .map(|w| w.submission_id.clone())
                .collect::<HashSet<_>>(),
        )
    } else {
        None
    };
    let _guard = lock(core)?;
    let mut doc = load(core)?;
    if selected.is_some() || groups.is_some() {
        // Свободные беседы могут содержать невыбранных студентов. Если фильтр
        // неполный, не экспортируем их или беседы с перекрёстными ссылками.
        threads(&mut doc).retain(|t| {
            let owner = t.get("owner").get("work");
            !val(owner, "submission_id").is_empty()
                && selected
                    .as_ref()
                    .map_or(true, |s| s.contains(&val(owner, "submission_id")))
                && groups.map_or(true, |g| g.contains(&val(owner, "group")))
                && t.get("refs")
                    .as_arr()
                    .iter()
                    .chain(
                        t.get("messages")
                            .as_arr()
                            .iter()
                            .flat_map(|m| m.get("refs").as_arr()),
                    )
                    .all(|r| {
                        r.get("kind").as_str() == Some("work")
                            && selected
                                .as_ref()
                                .map_or(true, |s| s.contains(&val(r, "submission_id")))
                            && groups.map_or(true, |g| g.contains(&val(r, "group")))
                    })
        });
    }
    export_doc(core, &doc, None, include_files)
}
fn parse_export(bytes: &[u8]) -> Result<Json, String> {
    if bytes.len() > MAX_EXPORT {
        return Err("Файл истории слишком большой".into());
    }
    let s = std::str::from_utf8(bytes).map_err(|_| "История должна быть в UTF-8")?;
    let j = json::parse(s)?;
    validate_bundle(&j)?;
    Ok(j)
}
pub(crate) fn validate_bundle(j: &Json) -> Result<(), String> {
    if j.get("kind").as_str() != Some(KIND)
        || j.get("schema_version").as_f64() != Some(1.0)
        || !matches!(j.get("threads"), Json::Arr(_))
        || j.get("threads").as_arr().len() > LIMIT_THREADS
    {
        return Err("Неизвестный формат истории. Требуется экспорт диалогов версии 1.".into());
    }
    let mut ids = HashSet::new();
    let mut sum = 0usize;
    let mut chars = 0usize;
    for t in j.get("threads").as_arr() {
        let id = val(t, "id");
        if !valid_id(&id)
            || !ids.insert(id)
            || !matches!(
                t.get("mode").as_str(),
                Some("global" | "prepare" | "review")
            )
            || !matches!(t.get("messages"), Json::Arr(_))
            || !matches!(t.get("refs"), Json::Arr(_))
        {
            return Err("Повреждён диалог в архиве".into());
        }
        let mut files = HashSet::new();
        for a in t.get("attachments").as_arr() {
            let id = val(a, "id");
            let size = a.get("size").i64_or(-1);
            if !valid_id(&id)
                || !files.insert(id)
                || !filename(&val(a, "name"))
                || size < 0
                || size as usize > MAX_FILE
            {
                return Err("Неверное описание вложения".into());
            }
            if let Some(b) = a.get("data").as_str() {
                if b.len() > (MAX_FILE + 2) * 4 / 3 + 8 {
                    return Err("Вложение слишком большое".into());
                }
                let bytes = api::b64_decode(b);
                sum = sum.saturating_add(bytes.len());
                if api::b64(&bytes) != b
                    || bytes.len() != size as usize
                    || digest(&bytes) != val(a, "digest")
                    || sum > MAX_BATCH
                {
                    return Err("Повреждённые или слишком большие вложения".into());
                }
            }
        }
        let mut messages = HashSet::new();
        for m in t.get("messages").as_arr() {
            let id = val(m, "id");
            if id.is_empty()
                || id.len() > 128
                || !messages.insert(id)
                || !matches!(m.get("role").as_str(), Some("user" | "assistant"))
                || m.get("body").as_str().is_none()
            {
                return Err("Повреждённое сообщение".into());
            }
            chars = chars.saturating_add(m.get("body").str_or("").len());
            if chars > MAX_STORE || m.get("body").str_or("").chars().count() > 400_000 {
                return Err("Слишком большие сообщения".into());
            }
            for a in m.get("attachments").as_arr() {
                if !files.contains(&val(a, "id")) {
                    return Err("В сообщении отсутствует описание вложения".into());
                }
            }
        }
    }
    Ok(())
}
fn clean_import(t: &Json, same_profile: bool) -> Json {
    let mut t = t.clone();
    if !same_profile {
        t.set("detached", true);
        t.set("archived", true);
        t.set("status", "archived");
        t.set("archived_reason", "Импорт из другой базы: только чтение");
        // Сохранённые подписи и снимки видимы, но не используются для новых операций.
        t.set("owner", Json::Null);
        for r in arr_mut(&mut t, "refs") {
            r.set("status", "unresolved");
            r.remove("id");
        }
    }
    for m in arr_mut(&mut t, "messages") {
        if matches!(
            m.get("status").as_str(),
            Some("pending" | "running" | "streaming")
        ) {
            m.set("status", "interrupted")
        }
        m.remove("authorization");
        m.remove("confirmation");
        // These flags originate only in the current trusted process. Imported
        // text has no established provenance for an implicit external resend.
        m.remove("send_scope");
        m.remove("external_safe");
        m.remove("transfer_targets");
        for proposal in arr_mut(m, "proposals") {
            proposal.remove("token");
            proposal.remove("nonce");
            proposal.remove("confirmation_token");
            proposal.set("status", "imported_read_only");
        }
        for r in arr_mut(m, "refs") {
            if !same_profile {
                r.set("status", "unresolved");
                r.remove("id");
            }
        }
    }
    t
}
fn historical_key(t: &Json) -> String {
    // Отпечаток содержания, а не внутренних путей блобов или присвоенных
    // при импорте ID; используется для повторного импорта той же ветки.
    let mut t = t.clone();
    t.remove("id");
    t.remove("import_hash");
    t.remove("owner");
    t.remove("status");
    t.remove("archived");
    t.remove("archived_reason");
    t.remove("detached");
    for r in arr_mut(&mut t, "refs") {
        r.remove("id");
        r.remove("status");
    }
    for a in arr_mut(&mut t, "attachments") {
        a.remove("blob_id");
        a.remove("data");
        a.remove("draft");
        a.remove("available");
    }
    for m in arr_mut(&mut t, "messages") {
        m.remove("send_scope");
        m.remove("external_safe");
        m.remove("transfer_targets");
        for r in arr_mut(m, "refs") {
            r.remove("id");
            r.remove("status");
        }
        for a in arr_mut(m, "attachments") {
            a.remove("blob_id");
            a.remove("data");
        }
    }
    digest(t.to_string().as_bytes())
}
pub(crate) fn package_import(core: &Core, j: &Json, replace: bool) -> Result<usize, String> {
    import_inner(core, j, replace, false)
}
pub(crate) fn package_import_with_undo(
    core: &Core,
    j: &Json,
    replace: bool,
) -> Result<usize, String> {
    import_inner(core, j, replace, true)
}
fn import_inner(core: &Core, j: &Json, replace: bool, with_undo: bool) -> Result<usize, String> {
    validate_bundle(j)?;
    super::send_consent::forget(core)?;
    let _guard = lock(core)?;
    let mut doc = load(core)?;
    let previous = doc.clone();
    let same_profile =
        !val(&doc, "profile_id").is_empty() && val(&doc, "profile_id") == val(j, "profile_id");
    let mut count = 0usize;
    let mut new_bytes = 0usize;
    let mut staged = Vec::<(PathBuf, Vec<u8>)>::new();
    if replace {
        threads(&mut doc).clear();
    }
    // Линейный по числу диалогов поиск одинаковых записей, а не повторное
    // хеширование всех прошлых реплик для каждого импортируемого блока.
    let mut existing = HashSet::new();
    for t in doc.get("threads").as_arr() {
        existing.insert(historical_key(t));
        if let Some(key) = t.get("import_hash").as_str() {
            existing.insert(key.to_owned());
        }
    }
    for incoming in j.get("threads").as_arr() {
        let key = historical_key(incoming);
        // Старые архивы не выполняются, идентичный повтор не плодит дубликаты.
        if !existing.insert(key.clone()) {
            continue;
        }
        let mut t = clean_import(incoming, same_profile);
        if threads(&mut doc).iter().any(|v| v.get("id") == t.get("id")) {
            t.set("id", fresh_id()?);
        }
        t.set("import_hash", key);
        for a in arr_mut(&mut t, "attachments") {
            let b = a.get("data").str_or("");
            a.remove("data");
            a.remove("blob_id");
            a.set("draft", false);
            if b.is_empty() {
                a.set("available", false);
            } else {
                let b = api::b64_decode(&b);
                new_bytes = new_bytes.saturating_add(b.len());
                let bid = fresh_id()?;
                a.set("blob_id", &bid);
                a.set("available", true);
                staged.push((blob(core, &bid)?, b));
            }
        }
        let metas = t.get("attachments").as_arr().to_vec();
        for m in arr_mut(&mut t, "messages") {
            // Используем только проверенное описание из таблицы файлов.
            for a in arr_mut(m, "attachments") {
                if let Some(meta) = metas.iter().find(|x| x.get("id") == a.get("id")) {
                    *a = meta.clone();
                }
            }
        }
        existing.insert(historical_key(&t));
        threads(&mut doc).push(t);
        count += 1;
    }
    if threads(&mut doc).len() > LIMIT_THREADS
        || used_bytes(core).saturating_add(new_bytes) > MAX_BLOBS
    {
        return Err("Импорт превышает лимит хранения истории".into());
    }
    if doc.get("profile_id").as_str().is_none() {
        doc.set("profile_id", fresh_id()?);
    }
    // Все проверки до установки. Недостижимые новые файлы удаляем при ошибке;
    // сбой питания оставит их до следующего штатного запуска.
    if doc.to_string().len() > MAX_STORE {
        return Err("История превышает 64 МиБ".into());
    }
    let mut wrote = Vec::new();
    let result = (|| -> Result<(), String> {
        if with_undo {
            // Копия старого манифеста + отпечаток целевой версии. Блобы
            // остаются достижимыми из этой копии, до штатного «Отменить».
            vault::write_sealed_atomic(&undo_path(core), previous.to_string().as_bytes())
                .map_err(|e| e.to_string())?;
            vault::write_sealed_atomic(
                &undo_marker(core),
                digest(doc.to_string().as_bytes()).as_bytes(),
            )
            .map_err(|e| e.to_string())?;
        }
        for (f, b) in staged {
            fs::create_dir_all(f.parent().unwrap()).map_err(|e| e.to_string())?;
            if f.exists() {
                return Err("Коллизия идентификатора файла".into());
            }
            vault::write_sealed_atomic(&f, &b).map_err(|e| e.to_string())?;
            wrote.push(f);
        }
        save(core, &doc)
    })();
    if let Err(e) = result {
        for p in wrote {
            let _ = fs::remove_file(p);
        }
        if with_undo {
            forget_chat_undo(core)
        }
        return Err(e);
    }
    if !with_undo && replace {
        forget_chat_undo(core)
    }
    gc(core, &doc);
    drop(_guard);
    super::invalidate(core);
    Ok(count)
}
fn human_doc(t: &Json) -> (String, Vec<Block>) {
    let title = clip(&val(t, "title"), 200);
    let mut text = format!("# {}\n\nРежим: {}.\n\n", title, val(t, "mode"));
    let mut blocks = vec![
        Block::Title(title.clone()),
        Block::Para(format!("Режим: {}.", val(t, "mode"))),
    ];
    for m in t.get("messages").as_arr() {
        let role = if m.get("role").as_str() == Some("assistant") {
            "ИИ"
        } else {
            "Преподаватель"
        };
        let label = format!(
            "{role} · {} · {}",
            report::fmt_dt(m.get("created_at").i64_or(0).max(0) as u64),
            m.get("status").str_or("done")
        );
        let body = val(m, "body");
        text.push_str(&format!("## {label}\n\n{body}\n\n"));
        blocks.push(Block::Heading(label));
        blocks.push(Block::Para(body));
        for a in m.get("attachments").as_arr() {
            let line = format!(
                "Вложение: {} ({} байт)",
                val(a, "name"),
                a.get("size").i64_or(0)
            );
            text.push_str(&format!("- {line}\n"));
            blocks.push(Block::Para(line));
        }
        for r in m.get("refs").as_arr() {
            let line = format!(
                "Объект: {} · {} · {}",
                val(r, "kind"),
                val(r, "label"),
                val(r, "check_id")
            );
            text.push_str(&format!("- {line}\n"));
            blocks.push(Block::Para(line));
        }
    }
    (text, blocks)
}
fn export_one(core: &Core, p: &Json) -> Result<Json, String> {
    let _guard = lock(core)?;
    let doc = load(core)?;
    let t = find(&doc, &thread_id(p))?;
    let format = val(p, "format");
    let path = val(p, "path");
    if path.is_empty() || !p.get("confirmed").bool_or(true) {
        return Err("Сохранение отменено".into());
    }
    // Экспорт обычным документом: шифрование хранилища на него не распространяется.
    let format = if format == "markdown" {
        "md"
    } else {
        format.as_str()
    };
    if Path::new(&path).starts_with(root(core)) || path.is_empty() {
        return Err("Выберите отдельный файл для экспорта".into());
    }
    let bytes = match format {
        "json" => export_doc(
            core,
            &doc,
            Some(&val(t, "id")),
            p.get("include_files").bool_or(false),
        )?
        .pretty()
        .into_bytes(),
        "md" => human_doc(t).0.into_bytes(),
        "docx" => report::docx_blocks(&val(t, "title"), &human_doc(t).1, false),
        _ => return Err("Выберите JSON, Markdown или DOCX".into()),
    };
    if bytes.len() > MAX_EXPORT {
        return Err("Экспорт превышает 128 МиБ".into());
    }
    vault::write_import_file(Path::new(&path), &bytes, false)
        .map_err(|e| format!("Не удалось сохранить экспорт: {e}"))?;
    Ok(Json::obj()
        .with("path", path)
        .with("bytes", bytes.len())
        .with("encrypted", false))
}
fn require_confirm(p: &Json) -> Result<(), String> {
    if p.get("confirmed").bool_or(false) || p.get("confirm").bool_or(false) {
        Ok(())
    } else {
        Err("Требуется подтверждение преподавателя".into())
    }
}
pub(super) fn handle(core: &Arc<Core>, method: &str, p: &Json) -> Result<Json, String> {
    match method {
        "chat_history_get" => {
            let id = thread_id(p);
            let mut t = get(core, &id)?;
            let live = super::actions::actionable_ids(core, &id);
            for m in arr_mut(&mut t, "messages") {
                for action in arr_mut(m, "proposals") {
                    if matches!(
                        action.get("status").as_str(),
                        Some("pending" | "proposed" | "ready")
                    ) && !live.contains(&val(action, "action_id"))
                    {
                        action.set("status", "expired");
                    }
                }
            }
            Ok(t)
        }
        "chat_history_list" => {
            let live = live_works(core);
            let _guard = lock(core)?;
            let mut doc = load(core)?;
            reconcile_locked(core, &mut doc, &live)?;
            let q = p
                .get("query")
                .as_str()
                .or(p.get("search").as_str())
                .unwrap_or("")
                .to_lowercase();
            let work = val(p, "work_id");
            let mode = val(p, "mode");
            let mut rows: Vec<_> =
                doc.get("threads")
                    .as_arr()
                    .iter()
                    .filter(|t| {
                        (mode.is_empty() || val(t, "mode") == mode)
                            && (work.is_empty()
                                || t.get("refs").as_arr().iter().any(|r| {
                                    val(r, "id") == work || val(r, "submission_id") == work
                                }))
                            && (q.is_empty()
                                || val(t, "title").to_lowercase().contains(&q)
                                || t.get("messages")
                                    .as_arr()
                                    .iter()
                                    .any(|m| val(m, "body").to_lowercase().contains(&q)))
                    })
                    .map(|t| {
                        let mut row = t.clone();
                        row.remove("messages");
                        row.remove("attachments");
                        for r in arr_mut(&mut row, "refs") {
                            r.remove("snapshot");
                        }
                        if let Some(o) = row.get_mut("owner") {
                            if let Some(w) = o.get_mut("work") {
                                w.remove("snapshot");
                            }
                        }
                        row
                    })
                    .collect();
            rows.sort_by_key(|r| std::cmp::Reverse(r.get("updated_at").i64_or(0)));
            Ok(Json::obj().with("threads", rows))
        }
        "chat_history_new" | "chat_history_fork" => {
            let fork = method == "chat_history_fork";
            if fork {
                require_confirm(p)?
            }
            let mode = if p.get("mode").as_str().is_none() && fork {
                "global".to_owned()
            } else {
                val(p, "mode")
            };
            if !matches!(mode.as_str(), "global" | "prepare" | "review") {
                return Err("Неизвестный режим".into());
            }
            let refs = canonical(core, p.get("refs"), true)?;
            let mut owner = Json::obj();
            if mode != "global" {
                for kind in ["work", "assignment"] {
                    if let Some(r) = refs.iter().find(|r| r.get("kind").as_str() == Some(kind)) {
                        owner.set(kind, r.clone());
                    }
                }
            }
            let _guard = lock(core)?;
            let mut doc = load(core)?;
            if threads(&mut doc).len() >= LIMIT_THREADS {
                return Err("Лимит количества диалогов".into());
            }
            if doc.get("profile_id").as_str().is_none() {
                doc.set("profile_id", fresh_id()?);
            }
            let title = refs
                .first()
                .map(|r| val(r, "label"))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Новый диалог".into());
            let mut t = Json::obj()
                .with("id", fresh_id()?)
                .with("mode", mode)
                .with("title", clip(&title, 250))
                .with("refs", refs)
                .with("owner", owner)
                .with("created_at", core::now_s())
                .with("updated_at", core::now_s())
                .with("status", "active")
                .with("archived", false)
                .with("messages", Json::arr())
                .with("attachments", Json::arr());
            if fork {
                let parent = find(&doc, &thread_id(p))?;
                if !parent.get("archived").bool_or(false) && !parent.get("detached").bool_or(false)
                {
                    return Err("Для продолжения выберите архивный диалог.".into());
                }
                t.set("parent_thread_id", val(parent, "id"));
                t.set(
                    "title",
                    clip(&format!("Продолжение: {}", val(parent, "title")), 250),
                );
                if p.get("copy_messages").bool_or(false) {
                    let mut messages = Vec::new();
                    for old in parent.get("messages").as_arr() {
                        if !matches!(old.get("role").as_str(), Some("user" | "assistant")) {
                            continue;
                        }
                        messages.push(
                            Json::obj()
                                .with("id", fresh_id()?)
                                .with("role", val(old, "role"))
                                .with("body", val(old, "body"))
                                .with("created_at", old.get("created_at").clone())
                                .with("status", "historical")
                                .with("refs", Json::arr())
                                .with("attachments", Json::arr())
                                .with("citations", Json::arr())
                                .with("proposals", Json::arr()),
                        );
                    }
                    t.set("messages", messages);
                }
            }
            threads(&mut doc).push(t.clone());
            save(core, &doc)?;
            Ok(t)
        }
        "chat_history_rename" => {
            let _guard = lock(core)?;
            let mut doc = load(core)?;
            let t = find_mut(&mut doc, &thread_id(p))?;
            let title = clip(&val(p, "title"), 250);
            if title.trim().is_empty() {
                return Err("Введите название".into());
            }
            t.set("title", title);
            let result = t.clone();
            save(core, &doc)?;
            Ok(result)
        }
        "chat_history_delete" | "chat_history_clear" => {
            require_confirm(p)?;
            let _guard = lock(core)?;
            let mut doc = load(core)?;
            let old = threads(&mut doc).len();
            if method == "chat_history_clear" {
                threads(&mut doc).clear();
            } else {
                let id = thread_id(p);
                threads(&mut doc).retain(|t| t.get("id").as_str() != Some(id.as_str()));
            }
            save(core, &doc)?;
            forget_chat_undo(core);
            gc(core, &doc);
            let removed = old - threads(&mut doc).len();
            drop(_guard);
            super::invalidate(core);
            Ok(Json::obj().with("removed", removed))
        }
        "chat_stt_get" => Ok(super::super::settings::public(
            core.settings().get("chat_stt"),
        )),
        "chat_stt_set" => {
            let mode = val(p, "mode");
            let url = val(p, "url").trim().to_owned();
            let model = val(p, "model").trim().to_owned();
            if !matches!(mode.as_str(), "api" | "web" | "windows")
                || url.len() > 2048
                || model.len() > 256
                || model.contains(['\r', '\n', '\0'])
            {
                return Err("Неверные параметры распознавания".into());
            }
            if !url.is_empty() {
                let allowed =
                    super::super::llm::http_origin(&url).is_some_and(|(scheme, host, _)| {
                        scheme == "https"
                            || (scheme == "http"
                                && matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1"))
                    });
                if !allowed || url.contains(['@', '\r', '\n', '\0', '?', '#']) {
                    return Err(
                        "Укажите HTTPS-адрес службы или локальный HTTP без логина и параметров."
                            .into(),
                    );
                }
            }
            let mut st = core.settings.lock().unwrap_or_else(|e| e.into_inner());
            let mut next = st.clone();
            let old = st.get("chat_stt");
            let key = if let Some(k) = p.get("api_key").as_str() {
                k.to_owned()
            } else if old.get("url").as_str() == Some(url.as_str()) {
                val(old, "api_key")
            } else {
                String::new()
            };
            if key.len() > 4096 || key.contains(['\r', '\n', '\0']) {
                return Err("Неверный ключ службы".into());
            }
            let speech = Json::obj()
                .with("mode", mode)
                .with("url", url)
                .with("model", model)
                .with("api_key", key);
            next.set("chat_stt", speech.clone());
            core.write_settings_file(&next)?;
            *st = next;
            Ok(super::super::settings::public(&speech))
        }
        "chat_prefs_get" => Ok(Json::obj().with(
            "retention_days",
            core.settings().get("chat_retention_days").i64_or(0),
        )),
        "chat_prefs_set" => {
            let v = p
                .get("retention_days")
                .as_f64()
                .or(p.get("chat_retention_days").as_f64())
                .ok_or("Выберите срок хранения")?;
            if ![0., 7., 30., 90., 180.].contains(&v) {
                return Err("Допустимые сроки: 7, 30, 90, 180 дней или никогда".into());
            }
            let mut st = core.settings.lock().unwrap_or_else(|e| e.into_inner());
            let mut next = st.clone();
            next.set("chat_retention_days", v as i64);
            core.write_settings_file(&next)?;
            *st = next;
            Ok(Json::obj().with("retention_days", v as i64))
        }
        "chat_attach" => stage(core, p),
        "chat_attachment_preview" => preview(
            core,
            &thread_id(p),
            p.get("attachment_id")
                .as_str()
                .or(p.get("id").as_str())
                .unwrap_or(""),
        ),
        "chat_attachment_pdf_text" => pdf_text(core, p),
        "chat_attach_remove" => {
            let id = p.get("attachment_id").str_or("");
            let _guard = lock(core)?;
            let mut doc = load(core)?;
            let t = find_mut(&mut doc, &thread_id(p))?;
            arr_mut(t, "attachments")
                .retain(|a| val(a, "id") != id || !a.get("draft").bool_or(false));
            let rows = t.get("attachments").clone();
            save(core, &doc)?;
            gc(core, &doc);
            Ok(Json::obj()
                .with("attachments", rows.clone())
                .with("items", rows))
        }
        "chat_export" => export_one(core, p),
        "chat_import_preview" => {
            let data = pick_file(&val(p, "path"), MAX_EXPORT)?;
            let doc = parse_export(&data)?;
            Ok(Json::obj()
                .with("threads", doc.get("threads").as_arr().len())
                .with("count", doc.get("threads").as_arr().len())
                .with("preview_token", digest(&data))
                .with("bytes", data.len()))
        }
        "chat_import_apply" => {
            require_confirm(p)?;
            let data = pick_file(&val(p, "path"), MAX_EXPORT)?;
            if val(p, "preview_token") != digest(&data) {
                return Err("Выбранный файл изменился. Повторите предпросмотр.".into());
            }
            let j = parse_export(&data)?;
            let mode = val(p, "mode");
            if mode == "skip" {
                return Ok(Json::obj().with("imported", 0));
            }
            let n = package_import(core, &j, mode == "replace")?;
            Ok(Json::obj().with("imported", n))
        }
        _ => Err("Неизвестная команда истории диалогов".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_bad_bundle() {
        assert!(validate_bundle(&Json::obj()).is_err());
        let bad = Json::obj()
            .with("kind", KIND)
            .with("schema_version", 1)
            .with("threads", vec![Json::obj().with("id", "../outside")]);
        assert!(validate_bundle(&bad).is_err());
    }
    #[test]
    fn detects_corrupt_attachment() {
        let a = Json::obj()
            .with("id", "12345678901234567890123456789012")
            .with("name", "file.txt")
            .with("size", 5)
            .with("data", api::b64(b"bad"))
            .with("digest", digest(b"abcde"));
        let t = Json::obj()
            .with("id", "12345678901234567890123456789013")
            .with("mode", "global")
            .with("refs", Json::arr())
            .with("messages", Json::arr())
            .with("attachments", vec![a]);
        assert!(validate_bundle(
            &Json::obj()
                .with("kind", KIND)
                .with("schema_version", 1)
                .with("threads", vec![t])
        )
        .is_err());
    }
    fn instance() -> (PathBuf, Arc<Core>) {
        let dir = std::env::temp_dir().join(format!("pz-chat-store-{}", fresh_id().unwrap()));
        let core = Core::new(
            dir.clone(),
            Arc::new(super::super::super::http::StdHttp),
            Arc::new(|_, _| {}),
        );
        (dir, core)
    }
    #[test]
    fn attachment_history_transfer_retention_and_encryption() {
        let (dir, core) = instance();
        let t = handle(
            &core,
            "chat_history_new",
            &Json::obj().with("mode", "global"),
        )
        .unwrap();
        let tid = val(&t, "id");
        let p = dir.join("lesson.txt");
        fs::write(&p, "Проверка вложения").unwrap();
        let a = handle(
            &core,
            "chat_attach",
            &Json::obj()
                .with("thread_id", &tid)
                .with("paths", vec![p.to_string_lossy().to_string()]),
        )
        .unwrap();
        let aid = val(a.get("attachments").idx(0), "id");
        assert!(
            val(&attachment(&core, &tid, &aid).unwrap(), "excerpt").contains("Проверка вложения")
        );
        append(
            &core,
            &tid,
            Json::obj()
                .with("id", "message1")
                .with("role", "user")
                .with("body", "Разбери")
                .with("attachments", vec![aid.clone()]),
        )
        .unwrap();
        let before = get(&core, &tid).unwrap();
        assert_eq!(before.get("messages").as_arr().len(), 1);
        let export = package_export(&core, None, None, true).unwrap();
        validate_bundle(&export).unwrap();
        let (dir2, other) = instance();
        let n = package_import(&other, &export, false).unwrap();
        assert_eq!(n, 1);
        assert_eq!(package_import(&other, &export, false).unwrap(), 0);
        let reopened = get(&other, &tid).unwrap();
        assert!(reopened.get("detached").bool_or(false));
        assert_eq!(
            attachment_bytes(&other, &tid, &aid).unwrap().1,
            "Проверка вложения".as_bytes()
        );
        let no_files = package_export(&core, None, None, false).unwrap();
        assert!(no_files
            .get("threads")
            .idx(0)
            .get("attachments")
            .idx(0)
            .get("data")
            .is_null());
        let fork = handle(
            &other,
            "chat_history_fork",
            &Json::obj()
                .with("thread_id", &tid)
                .with("confirmed", true)
                .with("copy_messages", true),
        )
        .unwrap();
        assert_ne!(val(&fork, "id"), tid);
        assert!(
            fork.get("refs").as_arr().is_empty() && fork.get("attachments").as_arr().is_empty()
        );
        assert_eq!(
            fork.get("messages").idx(0).get("body").as_str(),
            Some("Разбери")
        );
        assert!(fork
            .get("messages")
            .idx(0)
            .get("attachments")
            .as_arr()
            .is_empty());

        let code = vault::enable_in(&dir).unwrap();
        assert!(!code.is_empty());
        vault::migrate(&dir);
        assert!(vault::is_sealed(&fs::read(state(&core)).unwrap()));
        let a = attachment(&core, &tid, &aid).unwrap();
        assert!(vault::is_sealed(
            &fs::read(blob(&core, &val(&a, "blob_id")).unwrap()).unwrap()
        ));
        // Даже после блокировки Core не использует оставшийся plaintext кэш.
        core.forget_data();
        assert!(get(&core, &tid).is_err());
        core.reload_after_unlock();
        assert!(get(&core, &tid).is_ok());
        let prefs = Json::obj().with("retention_days", 7);
        handle(&core, "chat_prefs_set", &prefs).unwrap();
        {
            let _guard = lock(&core).unwrap();
            let mut d = load(&core).unwrap();
            find_mut(&mut d, &tid).unwrap().set("updated_at", 1);
            save(&core, &d).unwrap();
        }
        prune(&core).unwrap();
        assert!(get(&core, &tid).is_err());
        assert!(p.exists());
        fs::remove_dir_all(dir).unwrap();
        fs::remove_dir_all(dir2).unwrap();
    }

    #[test]
    fn revision_and_cascade_preserve_global_chat() {
        let (dir, core) = instance();
        {
            let mut ws = core.ws.lock().unwrap();
            ws.works.push(core::Work {
                id: "w1".into(),
                submission_id: "submission-1".into(),
                revision: "bytes-A".into(),
                name: "Тест".into(),
                ..Default::default()
            });
            ws.outcomes.insert(
                "w1".into(),
                Outcome {
                    status: "done".into(),
                    checked_at: 1,
                    chat_check_id: "check-1".into(),
                    grade: Some(4.0),
                    ..Default::default()
                },
            );
        }
        let refs = vec![Json::obj().with("kind", "work").with("id", "w1")];
        let bound = handle(
            &core,
            "chat_history_new",
            &Json::obj()
                .with("mode", "review")
                .with("refs", refs.clone()),
        )
        .unwrap();
        let global = handle(
            &core,
            "chat_history_new",
            &Json::obj().with("mode", "global").with("refs", refs),
        )
        .unwrap();
        let bound = val(&bound, "id");
        let global = val(&global, "id");
        {
            let mut ws = core.ws.lock().unwrap();
            let outcome = ws.outcomes.get_mut("w1").unwrap();
            outcome.chat_check_id = "check-2".into();
            outcome.grade = Some(5.0);
        }
        let archive = get(&core, &bound).unwrap();
        assert!(archive.get("archived").bool_or(false));
        assert_eq!(
            archive
                .get("owner")
                .get("work")
                .get("snapshot")
                .get("grade")
                .as_f64(),
            Some(4.0)
        );
        delete_owners(&core, &["submission-1".into()], &[]).unwrap();
        assert!(get(&core, &bound).is_err());
        let surviving = get(&core, &global).unwrap();
        assert_eq!(
            surviving.get("refs").idx(0).get("status").as_str(),
            Some("removed")
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn speech_preferences_do_not_reveal_or_swap_key() {
        let (dir, core) = instance();
        let reply = handle(
            &core,
            "chat_stt_set",
            &Json::obj()
                .with("mode", "api")
                .with("url", "https://speech.example.test/v1")
                .with("model", "speech")
                .with("api_key", "fixture-secret"),
        )
        .unwrap();
        assert_eq!(reply.get("has_api_key").as_bool(), Some(true));
        assert!(!reply.to_string().contains("fixture-secret"));
        assert!(!fs::read_to_string(dir.join("settings.json"))
            .unwrap()
            .contains("fixture-secret"));
        handle(
            &core,
            "chat_stt_set",
            &Json::obj()
                .with("mode", "api")
                .with("url", "https://other.example.test/v1")
                .with("model", "speech"),
        )
        .unwrap();
        assert_eq!(
            core.settings().get("chat_stt").get("api_key").as_str(),
            Some("")
        );
        assert!(handle(
            &core,
            "chat_stt_set",
            &Json::obj()
                .with("mode", "api")
                .with("url", "http://other.example.test/v1")
                .with("model", "speech")
        )
        .is_err());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn speech_windows_fallback_persists_without_endpoint() {
        let (dir, core) = instance();
        let reply = handle(
            &core,
            "chat_stt_set",
            &Json::obj().with("mode", "windows"),
        )
        .unwrap();
        assert_eq!(reply.get("mode").as_str(), Some("windows"));
        let saved = handle(&core, "chat_stt_get", &Json::obj()).unwrap();
        assert_eq!(saved.get("mode").as_str(), Some("windows"));
        assert_eq!(saved.get("url").as_str(), Some(""));
        assert!(!saved.get("has_api_key").as_bool().unwrap_or(false));
        fs::remove_dir_all(dir).unwrap();
    }
    #[cfg(not(feature = "checking-only"))]
    #[test]
    fn manual_history_transfer_in_journal_mode_is_blocked() {
        let (dir, core) = instance();
        core.set_app_mode("journal").unwrap();
        let parts = super::super::super::transfer::Parts {
            chat_history: true,
            ..Default::default()
        };
        let output = dir.join("should-not-exist.proverka");
        assert!(
            super::super::super::transfer::export(&core, &output.to_string_lossy(), &parts)
                .is_err()
        );
        assert!(!output.exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
