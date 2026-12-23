//! Один маршрут для предпросмотра, запуска и восстановления очереди.
//! Не вызывает модель и не открывает ссылки. Не отдаёт в UI URL с путями,
//! параметрами и ключами, не сохраняет тексты/адреса в контрольной точке.
use super::core::{file_name, fnv, Core, Work};
use super::grader;
use super::json::Json;
use super::llm::{self, Provider};
use std::collections::HashSet;

fn digest(value: &Json) -> String {
    super::crypto::to_code(&super::crypto::sha256(value.to_string().as_bytes()))
}

fn route(core: &Core, provider: &Provider, trial: bool) -> Vec<Provider> {
    let mut list = vec![provider.clone()];
    if !trial {
        list.extend(grader::checker_providers(core, provider).into_iter().map(|(_, p)| p));
    }
    list
}

fn route_signature(st: &Json, providers: &[Provider]) -> String {
    // num_ctx изучается автоматически, API-ключ может быть заменён после сбоя.
    let mut params = Json::obj().with("when", st.get("double_check").get("when").str_or("all"));
    params.set("policy", st.get("double_check").get("policy").str_or("primary"));
    params.set("max_diff", st.get("double_check").get("max_diff").i64_or(2));
    for key in ["privacy", "media", "links", "mode", "criteria", "free_rubric", "extra_instructions",
                "rubrics", "subject_checks", "compress", "rules", "caps", "answer_style", "half_grades",
                "penalties", "completeness_rules", "custom_markers", "variant_missing_cap", "set_subjects"] {
        params.set(key, st.get(key).clone());
    }
    // A resumed two-pass batch must not mix an old draft with a new teacher instruction.
    // Keep old checkpoints compatible when no scoped instructions exist.
    if !st.get("set_instructions").as_obj().is_empty() {
        params.set("set_instructions", st.get("set_instructions").clone());
    }
    let models = providers.iter().map(|p| Json::obj()
        .with("id", p.id.as_str()).with("kind", p.kind.as_str()).with("host", p.base_url.as_str())
        .with("model", p.model.as_str()).with("system", p.system_extra.as_str()).with("private", p.is_private())).collect();
    digest(&params.with("models", Json::Arr(models)))
}

pub fn route_key(core: &Core, provider: &Provider) -> String {
    route_signature(&core.settings(), &route(core, provider, false))
}

fn destination(p: &Provider) -> Result<Json, String> {
    let (scheme, host, port) = llm::http_origin(&p.base_url)
        .filter(|(_, _, port)| *port != 0)
        .ok_or("Не удалось определить адрес модели. Проверьте URL на шаге «Модель»; отправка остановлена.")?;
    let localhost = host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
    let place = if localhost { "device" } else if llm::local_http_address(&p.base_url) { "lan" } else { "external" };
    let label = if host.contains(':') { format!("[{host}]") } else { host };
    Ok(Json::obj().with("model", p.model.as_str()).with("kind", p.kind.as_str())
        .with("address", format!("{scheme}://{label}:{port}")).with("place", place)
        .with("cloud_hint", p.model.to_ascii_lowercase().contains("cloud"))
        .with("masked", !p.is_private()))
}

/// Тот же отбор работ используется при показе и запуске.
pub fn select(core: &Core, action: &str, p: &Json) -> Result<Vec<String>, String> {
    let mut ids = p.get("ids").str_list();
    if action == "trial_start" && ids.is_empty() {
        ids = grader::trial_pick(core, p.get("n").i64_or(5).clamp(1, 10) as usize);
    }
    let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    match action {
        "resume_check" => {
            ids = ws.paused.clone();
            if ids.is_empty() {
                return Err("Нет работ на паузе".into());
            }
        }
        "start_check" => {
            if !ws.paused.is_empty() || !ws.checkpoint.reason.is_empty() {
                return Err("Есть сохранённая очередь. Сначала продолжите или сбросьте её на шаге «Проверка».".into());
            }
            if ws.works.is_empty() {
                return Err("Сначала загрузите работы студентов".into());
            }
            if ids.is_empty() {
                let only_new = p.get("only_unchecked").bool_or(false);
                ids = ws.works.iter().filter(|w| !only_new || !ws.outcomes.get(&w.id).is_some_and(|o| o.status == "done"))
                    .map(|w| w.id.clone()).collect();
            }
        }
        "trial_start" => if ids.is_empty() {
            return Err("Нет проверенных работ: сначала проверьте хотя бы несколько.".into());
        },
        "enqueue" => {}
        _ => return Err("Неизвестный режим проверки".into()),
    }
    let mut seen = HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    if ids.is_empty() { return Err("Нет работ для проверки".into()); }
    for id in &ids {
        let w = ws.works.iter().find(|w| w.id == *id).ok_or("Состав работ изменился. Обновите список.")?;
        if action != "enqueue" && (w.needs_pdf
            || !w.pending_pdf.is_empty() || w.pages.iter().any(|page| !page.ready)) {
            return Err("PDF или изображения ещё читаются. Дождитесь подготовки файлов и повторите проверку.".into());
        }
    }
    Ok(ids)
}

/// Страницы, которые основная модель может получить для распознавания.
/// Лимит применим лишь к необязательным иллюстрациям внутри документа.
pub fn page_count(w: &Work, media: &Json) -> usize {
    if w.transcribed { return 0; }
    if w.embedded_pictures() && w.visible.split_whitespace().count() >= 40 {
        if !media.get("images").bool_or(true) { return 0; }
        w.pages.len().min(media.get("max_images").i64_or(20).clamp(1, 60) as usize)
    } else {
        w.pages.len()
    }
}

pub fn preview(core: &Core, action: &str, ids: &[String]) -> Result<Json, String> {
    let primary = grader::active_provider(core).filter(|p| !p.model.trim().is_empty())
        .ok_or("Выберите модель на шаге «Модель».")?;
    let st = core.settings();
    let trial = action == "trial_start";
    let providers = route(core, &primary, trial);
    let route_key = route_signature(&st, &providers);
    let destinations = providers.iter().map(destination).collect::<Result<Vec<_>, _>>()?;
    let masked = providers.iter().any(|p| !p.is_private());
    let off_device = destinations.iter().any(|d| d.get("place").as_str() != Some("device")
        || d.get("cloud_hint").bool_or(false));
    let image_access = grader::allows_work_images(core, &primary);
    let allow_links = !trial && st.get("links").get("enabled").bool_or(false);
    let anon = if masked { grader::anon_for(core) } else { None };
    let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    let mut files = Json::arr();
    let mut versions = Json::arr();
    let mut has_plugin = false;
    let mut has_photos = false;
    let mut any_links = false;
    for id in ids {
        let w = ws.works.iter().find(|w| w.id == *id).ok_or("Обновите список работ.")?;
        let names = std::iter::once(&w.path).chain(&w.sources).map(|p| file_name(p)).collect::<Vec<_>>();
        let pages = if trial { 0 } else { page_count(w, st.get("media")) };
        let urls = if allow_links { w.all_urls().len().min(st.get("links").get("max").i64_or(15).clamp(1, 100) as usize) } else { 0 };
        // URL могут обнаружиться и при OCR. Для MCP учитываем все варианты:
        // конкретный вариант уточняется после чтения изображений.
        any_links |= allow_links && (urls > 0 || pages > 0);
        let set = core.set_for_work(&ws, w);
        let set_id = set.map(|s| s.id.as_str()).unwrap_or("");
        let plugin = st.get("subject_checks").get(set_id).as_obj().iter().any(|(_, v)| !v.get("mcp").is_null());
        has_plugin |= plugin;
        has_photos |= pages > 0;
        let mut item = Json::obj().with("id", id.clone()).with("pages", pages)
            .with("links", urls).with("plugin", plugin).with("free", w.free_check());
        if let Some(a) = &anon {
            item.set("masked_names", names.iter().map(|n| a.apply(n)).collect::<Vec<_>>());
            item.set("masked_group", a.apply(&w.group));
        }
        files.push(item.with("names", names));
        versions.push(Json::obj().with("revision", &w.revision).with("hash", format!("{:x}:{:x}", w.hash, fnv(w.visible.as_bytes())))
            .with("group", w.group.as_str()).with("semester", w.semester.as_str())
            .with("assignment", set_id).with("note", w.free_note.clone()));
    }
    let dc = st.get("double_check");
    let ignored = if !trial && dc.get("enabled").bool_or(false) {
        grader::checkers_of(dc).len().saturating_sub(providers.len() - 1)
    } else { 0 };
    let plan = Json::obj().with("action", action).with("routes", Json::Arr(destinations)).with("files", files)
        .with("off_device", off_device).with("masked", masked).with("ignored", ignored)
        .with("only_disputed", dc.get("when").as_str() == Some("disputed"))
        .with("images", has_photos).with("image_access", image_access)
        .with("agent", !trial && st.get("mode").as_str() == Some("agent"))
        .with("links", any_links).with("plugin", has_plugin)
        .with("confirm", off_device || any_links || has_plugin || ignored > 0
            || (!primary.is_private() && has_photos && image_access));
    // Не разрешаем использовать показанный локальный план для иной облачной
    // модели, повторной проверки, другой группы или иного режима отправки.
    let proof = digest(&Json::obj().with("route", route_key).with("selection", versions).with("plan", plan.clone()));
    Ok(plan.with("proof", proof))
}

pub fn verify(core: &Core, action: &str, p: &Json) -> Result<Vec<String>, String> {
    let ids = select(core, action, p)?;
    let plan = preview(core, action, &ids)?;
    let proof = p.get("privacy_proof");
    if (plan.get("confirm").bool_or(true) || !proof.is_null()) && proof != plan.get("proof") {
        return Err("Изменился состав работ или маршрут передачи. Повторно проверьте конфиденциальность перед запуском.".into());
    }
    Ok(ids)
}
