//! Упорядоченный остаток очереди и результаты живут в одном атомарном снимке.
//! Идентификаторы работ меняются при загрузке: метки пишем у самих работ,
//! а в корне сессии — только счётчики и отпечаток маршрута, без URL и ключей.
use super::core::{file_name, fnv, Core, Work, Workspace};
use super::json::Json;
use std::collections::{HashMap, HashSet};

#[derive(Default, Clone)]
pub struct Checkpoint {
    route: String,
    keys: HashMap<String, String>,
    pub completed: HashSet<String>,
    pub batch: HashMap<String, Json>,
    pub reason: String,
    missing: usize,
}

pub fn journal_auto_pending(core: &Core) -> bool {
    core.journal_auto_allowed()
}

fn signature(core: &Core, ws: &Workspace, w: &Work) -> String {
    // Распознанный текст и автоматически уточнённый размер контекста меняются
    // во время прогона; сравниваем исходники и привязку, а не временный OCR.
    let mut parts = vec![w.name.clone(), format!("{:x}", w.hash), w.group.clone(),
        w.student.clone(), w.semester.clone(), format!("{:?}", w.assignment),
        format!("{:?}", w.free_note)];
    for path in &w.sources {
        parts.push(file_name(path));
        parts.push(super::vault::read_document(path).map(|b| format!("{:x}", fnv(&b)))
            .unwrap_or_else(|_| "unavailable".into()));
    }
    if let Some(set) = core.set_for_work(ws, w) {
        parts.extend([set.id.clone(), set.semester.clone(), set.general_key.clone(), set.example.clone()]);
        for v in set.variants.values() {
            parts.extend([v.id.clone(), v.task_visible.clone(), v.key.clone(), v.ai_row.clone(), v.hidden.join("\n")]);
        }
    }
    format!("{:016x}", fnv(Json::from(parts).to_string().as_bytes()))
}

pub fn discard(ws: &mut Workspace) {
    ws.paused.clear();
    ws.paused_fresh = false;
    ws.checkpoint = Checkpoint::default();
}

pub fn record(core: &Core, ws: &mut Workspace, id: &str) {
    if let Some(w) = ws.works.iter().find(|w| w.id == id) {
        let key = signature(core, ws, w);
        ws.checkpoint.keys.insert(id.to_owned(), key);
        ws.checkpoint.completed.remove(id);
        if !ws.paused.iter().any(|i| i == id) {
            ws.paused.push(id.to_owned());
        }
    }
}

pub fn remove(ws: &mut Workspace, id: &str) {
    ws.paused.retain(|i| i != id);
    ws.checkpoint.completed.remove(id);
    ws.checkpoint.keys.remove(id);
    ws.checkpoint.batch.remove(id);
}

pub fn validate(core: &Core, ws: &Workspace, route: Option<&str>) -> Result<(), String> {
    let ck = &ws.checkpoint;
    if ck.missing > 0 {
        return Err("Не все файлы очереди восстановлены. Верните исходники и перезапустите приложение или сбросьте очередь.".into());
    }
    if route.is_some_and(|key| !ck.route.is_empty() && key != ck.route) {
        return Err("Модель, проверяющие, критерии или настройки передачи изменились. Верните прежние настройки или сбросьте очередь и начните новую проверку.".into());
    }
    for (id, key) in &ck.keys {
        let found = ws.works.iter().find(|w| w.id == *id);
        if !found.is_some_and(|w| signature(core, ws, w) == *key
            && super::vault::read_document(&w.path).is_ok_and(|bytes| fnv(&bytes) == w.hash))
            || (ck.completed.contains(id) && !ws.outcomes.get(id).is_some_and(|o| o.status == "done")) {
            return Err("Файлы, студенты или задания в очереди изменились. Проверьте привязки и семестр. Для нового запуска сначала сбросьте очередь.".into());
        }
    }
    Ok(())
}

impl Checkpoint {
    pub fn has_missing(&self) -> bool { self.missing > 0 }

    pub fn start(&mut self, route: String) {
        self.route = route;
        self.reason = "active".into();
    }

    pub fn save_work(&self, id: &str, item: &mut Json) {
        if let Some(key) = self.keys.get(id) {
            item.set("run_key", key.as_str());
            if self.completed.contains(id) {
                item.set("run_done", true);
            } else if let Some(partial) = self.batch.get(id) {
                item.set("run_batch", partial.clone());
            }
        }
    }

    pub fn summary(&self) -> Json {
        if self.reason.is_empty() {
            return Json::Null;
        }
        Json::obj().with("reason", self.reason.as_str()).with("completed", self.completed.len())
            .with("missing", self.missing)
    }

    pub fn save(&self, doc: &mut Json) {
        if !self.reason.is_empty() {
            doc.set("checkpoint", self.summary().with("route", self.route.as_str())
                .with("count", self.keys.len() + self.missing));
        }
    }

    pub fn read(doc: &Json, ids: &HashMap<&String, &String>) -> Self {
        let saved = doc.get("checkpoint");
        if saved.is_null() {
            return Self::default(); // ручная пауза старой версии
        }
        let mut ck = Self { route: saved.get("route").str_or(""), reason: saved.get("reason").str_or("active"), ..Self::default() };
        for item in doc.get("works").as_arr() {
            let Some(key) = item.get("run_key").as_str() else { continue };
            let Some(&id) = ids.get(&item.get("path").str_or("")) else { continue };
            if item.get("run_done").bool_or(false) {
                ck.completed.insert(id.clone());
            } else if !item.get("paused").bool_or(false) {
                continue;
            }
            ck.keys.insert(id.clone(), key.to_owned());
            let partial = item.get("run_batch");
            if item.get("paused").bool_or(false) && partial.get("pass").i64_or(0) > 0 {
                ck.batch.insert(id.clone(), partial.clone());
            }
        }
        ck.missing = (saved.get("count").i64_or(0).max(0) as usize).saturating_sub(ck.keys.len());
        ck
    }
}
