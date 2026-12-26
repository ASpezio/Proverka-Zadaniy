//! Настройки по умолчанию и их слияние с сохранёнными.

use super::json::Json;

pub const DEFAULT_CRITERIA: &str = "Критерии оценивания (5-балльная шкала):
«5» — все задания выполнены полностью и самостоятельно, ответы верные; единичные опечатки и мелкие неточности классификации не снижают оценку.
«4» — работа выполнена полностью и самостоятельно, но есть 2–3 явные содержательные ошибки или один пункт не доделан.
«3» — выполнена примерно половина работы (около 50–60 %) или много ошибок в классификации / пропущены целые пункты.
«2» — выполнено менее трети работы, взят чужой вариант без выполнения своего, либо работа выполнена нейросетью (сработали скрытые ловушки, кодовые слова, вымышленные программы, следы запроса к ИИ).
Использование ИИ определяется по совокупности признаков: ответы, повторяющие скрытые приписки условия; вымышленные программы; кодовые слова; характерные фразы чат-бота. Одна случайная ошибка, совпавшая с ловушкой, сама по себе не доказывает использование ИИ.
Ограничения «максимум 3» (сдано позже срока, не указан номер варианта, отсутствие на паре) применяет приложение автоматически — оценивай содержание.";

pub fn defaults() -> Json {
    let prov = |id: &str, kind: &str, name: &str, url: &str| {
        Json::obj()
            .with("id", id)
            .with("kind", kind)
            .with("name", name)
            .with("base_url", url)
            .with("api_key", "")
            .with("model", "")
            .with("temperature", 0.1)
            .with("max_tokens", 3000)
            .with("num_ctx", 8192)
            .with("structured", true)
            .with("timeout_s", 600)
            .with("local", true)
    };
    let cap = |pattern: &str, max: i64, label: &str| Json::obj().with("pattern", pattern).with("max", max).with("label", label).with("enabled", true).with("mode", "max");
    let mut defaults = Json::obj()
        .with(
            "providers",
            Json::Arr(vec![
                prov("lmstudio", "lmstudio", "LM Studio", "http://localhost:1234/v1"),
                prov("ollama", "ollama", "Ollama", "http://localhost:11434"),
                prov("llamacpp", "llamacpp", "llama.cpp (llama-server)", "http://localhost:8080/v1"),
            ]),
        )
        .with("active_provider", "lmstudio")
        .with("mode", "direct")
        .with("concurrency", 1)
        // почти одинаковые работы получают разбор уже проверенной (без нейросети)
        .with("reuse_copies", true)
        // full — подробный разбор, short — до 5 ошибок и итог в 1–2 предложения (быстрее)
        .with("answer_style", "full")
        // учиться на правках преподавателя: примеры похожих исправленных работ в запросе
        .with("learn", Json::obj().with("enabled", true).with("examples", 3))
        .with("max_work_chars", 16000)
        // открывать ссылки из работ студентов (Google Документы, Диски, GitHub, сайты)
        .with("links", Json::obj().with("enabled", false).with("max", 15))
        // картинки внутри Word/PowerPoint/Excel: описывает модель с поддержкой изображений
        .with("media", Json::obj().with("images", true).with("max_images", 20).with("max_side", 1600))
        .with(
            "penalties",
            Json::obj()
                .with("enabled", true)
                .with("ai_markers", true)
                .with("ai_model", true)
                .with("plagiarism", true)
                .with("ai_confidence", 0.7)
                .with("ai_multi", true)
                .with("ai_multi_count", 2)
                .with("injection", true)
                .with("decide", "ask")
                .with("plagiarism_threshold", 0.6)
                // сколько одинаковых работ можно зачесть; если больше — «2» всем
                // ("all") или всем, кроме первых сданных ("first")
                .with("plagiarism_allowed", 1)
                .with("plagiarism_over", "all"),
        )
        .with(
            "caps",
            Json::Arr(vec![
                cap("позже срок|после срок|опоздан|просроч|не в срок", 3, "Сдано позже срока — максимум «3»"),
                cap("не было на паре|не был на паре|отсутствовал", 3, "Не было на паре — максимум «3»"),
                cap("не написан вариант|не указан вариант|без варианта", 3, "Не указан номер варианта — максимум «3»"),
            ]),
        )
        .with("variant_missing_cap", 0)
        .with(
            "rules",
            Json::obj()
                .with("min_words", Json::obj().with("enabled", false).with("words", 150).with("max", 3))
                .with("screenshots", Json::obj().with("enabled", false).with("max", 4))
                .with("wrong_variant", Json::obj().with("enabled", false).with("max", 2))
                // условие требует файлы (например, docx и xlsx), а одного нет
                .with("missing_files", Json::obj().with("enabled", true).with("max", 3))
                // Excel: значения без формул, где их требует условие; нет диаграммы нужного вида
                .with("excel_checks", Json::obj().with("enabled", true).with("max", 4)),
        )
        .with("completeness_rules", true)
        .with("criteria", DEFAULT_CRITERIA)
        .with("custom_markers", Json::arr())
        .with("extra_instructions", "")
        .with("discipline", "")
        .with("group_name", "")
        .with("teacher", "")
        .with("sound_scheme", "academic")
        .with("sound_bindings", Json::obj())
        .with("sound_library", Json::arr())
        .with(
            "double_check",
            Json::obj().with("enabled", false).with("provider", "").with("model", "").with("checkers", Json::arr()).with("policy", "primary").with("max_diff", 2),
        )
        .with("journal_auto", false)
        .with("journal_manual", true)
        // журнал: тесты 0–1,9 → «2», какие столбцы выгружать
        .with("journal_opts", Json::obj().with("tests_min2", false))
        .with("attestation_rules", Json::obj())
        // предметы (дисциплины) и предмет каждого набора заданий
        .with("subjects", Json::arr())
        .with("set_subjects", Json::obj())
        .with("set_instructions", Json::obj())
        .with("learning_catalogs", Json::obj())
        .with("learning_links", Json::obj())
        // рубрики по наборам заданий: {id набора: {items: [{name, max, desc}], scale: {"5": 85, "4": 70, "3": 50}}}
        .with("rubrics", Json::obj())
        .with("free_rubric", super::free_rubric::defaults())
        .with("blind_review", false)
        .with("subject_checks", Json::obj())
        // архив работ прошлых лет: класть проверенные работы, сравнивать с той же работой (или со всеми)
        .with("archive", Json::obj().with("enabled", true).with("all_codes", false))
        // напоминания о сроках из календаря журнала: за сколько дней
        // копия в свою папку (Яндекс.Диск, флешка): файл экспорта раз в день
        .with("backup", Json::obj().with("dir", "").with("keep", 10).with("files", false))
        .with("reminders", Json::obj().with("enabled", true).with("days", 2).with("sent", Json::obj()))
        // CSV: кодировка (utf8bom — понимают и Moodle, и Excel; utf8; cp1251) и разделитель
        .with("csv_encoding", "utf8bom")
        .with("csv_sep", ";")
        // прямое подключение к Moodle (веб-службы): адрес сайта и ключ; пароль не хранится
        .with("moodle_ws", Json::obj().with("url", "").with("token", "").with("site", "").with("user", "").with("userid", 0))
        .with("half_grades", true)
        .with("tray", Json::obj().with("close_to_tray", false).with("minimize_to_tray", false))
        .with("llama", Json::obj().with("bin_dir", "").with("models_dir", "").with("selected", Json::arr()).with("ctx", 16384).with("gpu", "gpu").with("kv_q8", true).with("extra", ""))
        .with("programs", vec!["Школа (1–4 класс)".to_string(), "Школа (5–9 класс)".into(), "Школа (10–11 класс)".into(), "СПО-9".into(), "СПО-11".into(), "Специалитет".into(), "Бакалавриат".into(), "Магистратура".into()])
        .with("theme", "paper")
        .with("cache_results", true)
        // длинные работы: как сжимать, если не помещаются в контекст модели
        .with("compress", "dense")
        // облачным нейросетям — без ФИО, почты и телефонов (152-ФЗ)
        .with("privacy", Json::obj().with("anonymize", true))
        // уведомления Windows: какие показывать и только ли когда окно в фоне
        .with("notify", Json::obj().with("enabled", true).with("only_background", true).with("kinds", Json::obj()))
        // проверка новой версии на GitHub: start | weekly | manual
        .with("updates", Json::obj().with("mode", "start").with("last_check", 0).with("skip", ""))
        // первый запуск: окно с основными настройками (папка данных, шифрование, обновления…)
        .with("onboarded", false)
        .with("animations", true);
    if !cfg!(feature="journal-only"){
        defaults.set("chat_layout","docked");
        defaults.set("chat_retention_days",0);
        defaults.set("chat_stt",Json::obj().with("mode","api").with("url","").with("model","").with("api_key",""));
    }
    defaults
}

/// Накладывает сохранённые значения на значения по умолчанию (новые ключи не теряются).
pub fn merge(base: &Json, saved: &Json) -> Json {
    match (base, saved) {
        (Json::Obj(b), Json::Obj(s)) => {
            let mut out = Json::Obj(b.clone());
            for (k, v) in s {
                let merged = match b.iter().find(|x| &x.0 == k) {
                    Some((_, bv)) if matches!(bv, Json::Obj(_)) => merge(bv, v),
                    _ => v.clone(),
                };
                out.set(k, merged);
            }
            out
        }
        (_, s) if !s.is_null() => s.clone(),
        (b, _) => b.clone(),
    }
}

const SEALED_SERVICES: &str = "protected_service_credentials";

pub fn same_provider(a: &Json, b: &Json) -> bool {
    use super::llm::{http_origin, Provider};
    let (a, b) = (Provider::from_json(a), Provider::from_json(b));
    let origin = http_origin(&a.base_url);
    a.id == b.id && a.kind == b.kind && origin.is_some() && origin == http_origin(&b.base_url)
}

/// В запросе из интерфейса отсутствие поля означает «оставить сохранённый ключ».
pub fn provider_with_saved_key(provider: &Json, saved: &[Json]) -> Json {
    let mut provider = provider.clone();
    provider.remove("has_api_key");
    provider.remove("private_endpoint");
    if provider.get("api_key").is_null() {
        if let Some(previous) = saved.iter().find(|row| same_provider(row, &provider)) {
            provider.set("api_key", previous.get("api_key").str_or(""));
        }
    }
    provider
}

fn public_value(value: &Json) -> Json {
    match value {
        Json::Obj(fields) => {
            let mut result = Json::obj();
            for (key, value) in fields {
                match key.as_str() {
                    "api_key" => result.set("has_api_key", !value.str_or("").is_empty()),
                    "token" => result.set("has_token", !value.str_or("").is_empty()),
                    SEALED_SERVICES | "has_api_key" | "has_token" => {}
                    _ => result.set(key, public_value(value)),
                }
            }
            result
        }
        Json::Arr(items) => Json::Arr(items.iter().map(public_value).collect()),
        value => value.clone(),
    }
}

pub fn public(st: &Json) -> Json {
    public_value(st)
}

fn service_credentials(st: &Json) -> Json {
    let providers: Vec<Json> = st.get("providers").as_arr().iter()
        .filter(|p| !p.get("api_key").str_or("").is_empty())
        .map(|p| {
            let mut row = Json::obj();
            for key in ["id", "kind", "base_url", "api_key"] {
                row.set(key, p.get(key).clone());
            }
            row
        })
        .collect();
    let moodle = st.get("moodle_ws");
    let stt=st.get("chat_stt");
    Json::obj().with("providers", Json::Arr(providers))
        .with("moodle_ws", Json::obj().with("url", moodle.get("url").clone()).with("token", moodle.get("token").clone()))
        .with("chat_stt", Json::obj().with("url",stt.get("url").clone()).with("api_key",stt.get("api_key").clone()))
}

pub fn has_credentials(st: &Json) -> bool {
    st.get("providers").as_arr().iter().any(|p| !p.get("api_key").str_or("").is_empty())
        || !st.get("moodle_ws").get("token").str_or("").is_empty()
        || !st.get("chat_stt").get("api_key").str_or("").is_empty()
}

pub fn disk_settings(st: &Json) -> Result<Json, String> {
    let mut disk = public(st);
    // Вне Windows devserver использует секреты только до завершения процесса.
    if cfg!(windows) {
        if has_credentials(st) {
            let secrets = service_credentials(st).to_string();
            let bytes = super::crypto::protect_key(secrets.as_bytes())
                .ok_or("Windows не удалось защитить ключи служб")?;
            disk.set(SEALED_SERVICES, super::vault::hex(&bytes));
        } else if let Some(opaque) = st.get(SEALED_SERVICES).as_str() {
            // Сохраняем копию DPAPI, если её открыли под другой учётной записью.
            disk.set(SEALED_SERVICES, opaque);
        }
    }
    Ok(disk)
}

pub fn open_disk_settings(mut st: Json) -> Json {
    if !cfg!(windows) {
        st.remove(SEALED_SERVICES);
        return st;
    }
    let Some(blob) = st.get(SEALED_SERVICES).as_str() else { return st };
    let Some(secrets) = super::crypto::unprotect_key(&super::vault::unhex(blob))
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| super::json::parse(&text).ok())
    else { return st };

    let rows = st.get("providers").as_arr().iter().map(|p| {
        provider_with_saved_key(p, secrets.get("providers").as_arr())
    }).collect();
    st.set("providers", Json::Arr(rows));
    let mut moodle = st.get("moodle_ws").clone();
    let saved = secrets.get("moodle_ws");
    if !moodle.get("url").str_or("").is_empty() && moodle.get("url").str_or("") == saved.get("url").str_or("") {
        moodle.set("token", saved.get("token").str_or(""));
        st.set("moodle_ws", moodle);
    }
    let mut speech=st.get("chat_stt").clone();
    let saved=secrets.get("chat_stt");
    if !speech.get("url").str_or("").is_empty() && speech.get("url")==saved.get("url") {
        speech.set("api_key",saved.get("api_key").str_or(""));
        st.set("chat_stt",speech);
    }
    st.remove(SEALED_SERVICES);
    st
}

pub fn discard_protected_credentials(st: &mut Json) {
    st.remove(SEALED_SERVICES);
}

#[cfg(test)]
mod credential_tests {
    use super::*;

    fn provider(url: &str) -> Json {
        Json::obj().with("id", "example").with("kind", "openai").with("base_url", url)
    }

    #[test]
    fn reuses_known_credentials_only_for_the_same_service() {
        let saved = [provider("https://models.example.test/v1").with("api_key", "fixture-provider-secret")];
        let keep = provider_with_saved_key(&provider("https://MODELS.example.test:443/v2"), &saved);
        assert_eq!(keep.get("api_key").as_str(), Some("fixture-provider-secret"));
        for url in ["https://other.example.test/v1", "http://models.example.test/v1", "https://models.example.test:8443/v1"] {
            assert!(provider_with_saved_key(&provider(url), &saved).get("api_key").is_null());
        }
        let clear = provider("https://models.example.test/v1").with("api_key", "");
        assert_eq!(provider_with_saved_key(&clear, &saved).get("api_key").as_str(), Some(""));
        let another = provider("https://models.example.test/v1").with("kind", "anthropic");
        assert!(provider_with_saved_key(&another, &saved).get("api_key").is_null());
    }

    #[test]
    fn settings_file_and_ui_exclude_plaintext_credentials() {
        let services = Json::obj()
            .with("providers", Json::Arr(vec![provider("https://models.example.test/v1").with("api_key", "fixture-provider-secret")]))
            .with("moodle_ws", Json::obj().with("url", "https://moodle.example.test").with("token", "fixture-moodle-secret"));
        let public = public(&services);
        assert!(public.get("providers").as_arr()[0].get("has_api_key").bool_or(false));
        assert!(public.get("moodle_ws").get("has_token").bool_or(false));
        assert!(!public.to_string().contains("fixture-"));

        let disk = disk_settings(&services).unwrap();
        assert!(!disk.to_string().contains("fixture-"));
        assert!(!self::public(&disk).to_string().contains(SEALED_SERVICES));
        if cfg!(windows) {
            assert!(has_credentials(&open_disk_settings(disk.clone())));
            let changed = disk.with("providers", Json::Arr(vec![provider("https://other.example.test/v1")]));
            let opened = open_disk_settings(changed);
            assert!(opened.get("providers").as_arr()[0].get("api_key").str_or("").is_empty());
            assert_eq!(opened.get("moodle_ws").get("token").as_str(), Some("fixture-moodle-secret"));
        } else {
            assert!(!has_credentials(&open_disk_settings(disk)));
        }
    }
}
