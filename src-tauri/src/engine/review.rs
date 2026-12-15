//! Личные метки и фильтры преподавателя. Живут в сессии, а не в оценке
//! или тексте работы: повторная проверка не меняет их и не видит в запросе.
use super::{core::Core, json::Json};

const TAGS: [&str; 3] = ["retake", "clarify", "manual"];
const MAX_PRESETS: usize = 16;

pub(super) fn tags(raw: &Json) -> Vec<String> {
    TAGS.into_iter().filter(|key| raw.as_arr().iter().any(|item| item.as_str() == Some(*key)))
        .map(str::to_owned).collect()
}

pub(super) fn set_tag(core: &Core, p: &Json) -> Result<Json, String> {
    let id = p.get("id").str_or("");
    let key = p.get("tag").as_str().filter(|k| TAGS.contains(k)).ok_or("Неизвестная метка")?;
    let Json::Bool(on) = p.get("on") else { return Err("Не указано состояние метки".into()) };
    let mut ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    let i = ws.works.iter().position(|w| w.id == id).ok_or("Работа не найдена")?;
    let current = &ws.works[i].review_tags;
    if current.iter().any(|tag| tag == key) != *on {
        let next = TAGS.into_iter().filter(|k| if *k == key { *on } else { current.iter().any(|t| t == k) })
            .map(str::to_owned).collect();
        let before = std::mem::replace(&mut ws.works[i].review_tags, next);
        if let Err(e) = core.write_session_locked(&ws) {
            ws.works[i].review_tags = before;
            return Err(e);
        }
    }
    Ok(Json::obj().with("review_tags", ws.works[i].review_tags.clone()))
}

// Сохраняем только критерии. Ни перечня работ, ни результатов, ни произвольных
// полей из импортированной сессии в фильтрах нет.
fn preset(raw: &Json) -> Result<Json, String> {
    let name = raw.get("name").as_str().unwrap_or("").trim();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err("Введите название фильтра длиной до 64 символов".into());
    }
    let view = raw.get("view").str_or("");
    let status = raw.get("status").str_or("all");
    let issue = raw.get("issue").str_or("");
    let valid = match view.as_str() {
        "works" => matches!(status.as_str(), "all" | "new" | "done" | "signs" | "viol" | "look"),
        "check" => matches!(status.as_str(), "all" | "active" | "done" | "error" | "look" | "pending"),
        "report" => matches!(status.as_str(), "all" | "5" | "4" | "3" | "2" | "viol" | "look" | "quotes" | "none"),
        _ => false,
    };
    if !valid || !(issue.is_empty() || (view == "check" && matches!(issue.as_str(), "files" | "variant" | "assignment" | "student" | "prep"))) {
        return Err("Неизвестное условие фильтра".into());
    }
    let selected = tags(raw.get("tags"));
    if selected.len() != raw.get("tags").as_arr().len() || !matches!(raw.get("tags"), Json::Arr(_)) {
        return Err("Проверьте метки фильтра".into());
    }
    let mut out = Json::obj().with("name", name).with("view", view).with("status", status)
        .with("issue", issue).with("tags", selected);
    for field in ["group", "set", "q"] {
        let value = raw.get(field).as_str().ok_or("Отсутствует условие фильтра")?;
        if value.chars().count() > 512 {
            return Err("Слишком длинное условие фильтра (более 512 символов)".into());
        }
        out.set(field, value);
    }
    Ok(out)
}

fn same(a: &Json, b: &Json) -> bool {
    a.get("view") == b.get("view") && a.get("name") == b.get("name")
}

pub(super) fn restore(raw: &Json) -> Vec<Json> {
    let mut out = Vec::new();
    for item in raw.as_arr().iter().filter_map(|p| preset(p).ok()) {
        if !out.iter().any(|p| same(p, &item)) && out.iter().filter(|p| p.get("view") == item.get("view")).count() < MAX_PRESETS {
            out.push(item);
        }
    }
    out
}

pub(super) fn edit_preset(core: &Core, p: &Json) -> Result<Json, String> {
    if core.settings().get("blind_review").bool_or(false) {
        return Err("Именованные фильтры недоступны в режиме слепой проверки".into());
    }
    let mut ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    let mut next = ws.review_presets.clone();
    let item = preset(p.get("preset"))?;
    let index = next.iter().position(|x| same(x, &item));
    match (p.get("action").as_str(), index) {
        (Some("delete"), Some(i)) => { next.remove(i); }
        (Some("replace"), Some(i)) => next[i] = item,
        (Some("add"), None) => {
            if next.iter().filter(|x| x.get("view") == item.get("view")).count() >= MAX_PRESETS {
                return Err(format!("В этом разделе уже {MAX_PRESETS} фильтров. Удалите ненужный или замените существующий."));
            }
            next.push(item);
        }
        _ => return Err("Список фильтров изменился. Обновите страницу.".into()),
    }
    let before = std::mem::replace(&mut ws.review_presets, next);
    if let Err(e) = core.write_session_locked(&ws) {
        ws.review_presets = before;
        return Err(e);
    }
    Ok(Json::obj().with("review_presets", ws.review_presets.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{api, http::StdHttp, json, transfer, vault, zip::ZipArchive};
    use std::sync::Arc;

    fn filter() -> Json {
        Json::obj().with("name", "Уточнить у Лесовикова").with("view", "check")
            .with("status", "pending").with("issue", "").with("tags", vec!["clarify".to_string()])
            .with("group", "Т-1").with("set", "__free").with("q", "Лесовиков")
    }

    #[test]
    fn only_known_tags_and_valid_filter_shapes_survive_import() {
        let bad = json::parse(r#"["manual","manual","новая",null,8]"#).unwrap();
        assert_eq!(tags(&bad), ["manual"]);
        let good = filter();
        let mixed = Json::Arr(vec![good.clone(), good.clone(), good.clone().with("tags", bad),
            good.clone().with("view", "unknown"), good.clone().with("status", "bad"),
            good.clone().with("q", "а".repeat(513))]);
        assert_eq!(restore(&mixed), vec![good]);
        assert!(restore(&Json::Null).is_empty());
    }

    #[test]
    fn local_marks_survive_restart_merge_and_undo_without_altering_grades_or_prompts() {
        let dir = std::env::temp_dir().join(format!("pv-review-{}-{}", std::process::id(), super::super::core::now_s()));
        let open = || Core::new(dir.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
        let core = open();
        let paths: Vec<_> = ["А", "Б"].iter().map(|s| {
            let p = dir.join(s).join("Работа.txt");
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, format!("Текст для проверки {s}")).unwrap();
            p.to_string_lossy().into_owned()
        }).collect();
        let call = |c: &Arc<Core>, method: &str, p: Json| {
            json::parse(&api::dispatch(c, method, &p.to_string()).unwrap()).unwrap()
        };
        let f = Json::obj().with("paths", paths.clone()).with("kind", "works").with("group", "Т-1").with("free_check", true);
        call(&core, "add_paths", f);
        let pick = |c: &Arc<Core>, i: usize| {
            let ws = c.ws.lock().unwrap();
            Json::obj().with("id", ws.works.iter().find(|w| w.path == paths[i]).unwrap().id.clone())
        };
        call(&core, "set_override", pick(&core, 0).with("grade", 4));
        let old = vault::read_to_string(dir.join("session.json")).unwrap();
        assert!(!old.contains("review_tags") && !old.contains("review_presets"));
        core.reload_from_disk();
        assert!(core.state_json().get("review_presets").as_arr().is_empty());
        let fp = || { let ws = core.ws.lock().unwrap(); core.fingerprint(&ws, &ws.works[0]) };
        let initial = fp();
        let prompt = call(&core, "prompt_preview", pick(&core, 0));
        let mark = |i, tag: &str| pick(&core, i).with("tag", tag).with("on", true);
        call(&core, "set_work_tag", mark(0, "retake"));
        call(&core, "set_work_tag", mark(0, "clarify"));
        call(&core, "set_work_tag", mark(1, "manual"));
        let add = Json::obj().with("action", "add").with("preset", filter());
        call(&core, "review_preset", add.clone());
        assert_eq!(fp(), initial);
        assert_eq!(call(&core, "prompt_preview", pick(&core, 0)), prompt);
        assert!(!std::fs::read_to_string(dir.join("settings.json")).unwrap().contains("Лесовиков"));
        assert!(set_tag(&core, &mark(0, "несуществующая")).is_err());
        let tmp = dir.join("session.json.tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(set_tag(&core, &mark(0, "manual")).is_err());
        assert!(edit_preset(&core, &add.clone().with("action", "delete")).is_err());
        std::fs::remove_dir(&tmp).unwrap();
        assert_eq!(core.state_json().get("review_presets").as_arr().len(), 1);
        assert_eq!(call(&core, "work", pick(&core, 0)).get("review_tags").str_list(), ["retake", "clarify"]);
        drop(core);
        let core = open();
        assert_eq!(core.state_json().get("review_presets").idx(0), &filter());
        assert_eq!(call(&core, "work", pick(&core, 0)).get("outcome").get("final_grade").as_f64(), Some(4.));
        assert_eq!(call(&core, "work", pick(&core, 1)).get("review_tags").str_list(), ["manual"]);
        core.settings.lock().unwrap().set("blind_review", true);
        assert!(core.state_json().get("review_presets").as_arr().is_empty());
        assert!(edit_preset(&core, &add.clone().with("action", "delete")).is_err());
        core.settings.lock().unwrap().set("blind_review", false);
        let partial = dir.join("часть.proverka");
        let parts = transfer::Parts { session: true, works: Some(vec![paths[0].clone()]), encrypt: Some(false), ..Default::default() };
        transfer::export(&core, &partial.to_string_lossy(), &parts).unwrap();
        let bytes = std::fs::read(&partial).unwrap();
        assert!(!ZipArchive::open(&bytes).unwrap().read_string("session.json").unwrap().contains("review_presets"));
        let ids: Vec<_> = (0..2).map(|i| pick(&core, i).get("id").str_or("")).collect();
        call(&core, "merge_works", Json::obj().with("ids", ids));
        assert_eq!(call(&core, "work", pick(&core, 0)).get("review_tags").str_list(), TAGS);
        call(&core, "undo", Json::obj());
        assert_eq!(call(&core, "work", pick(&core, 0)).get("review_tags").str_list(), ["retake", "clarify"]);
        call(&core, "set_work_tag", pick(&core, 0).with("tag", "retake").with("on", false));
        call(&core, "review_preset", add.with("action", "delete"));
        core.reload_from_disk();
        assert_eq!(call(&core, "work", pick(&core, 0)).get("review_tags").str_list(), ["clarify"]);
        assert!(core.state_json().get("review_presets").as_arr().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
