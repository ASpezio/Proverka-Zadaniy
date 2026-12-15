//! Формат сохранённых ответов и версия протокола, без запуска сервера.
use super::json::Json;

pub const PROTOCOL_VERSION: &str = "2025-06-18";
pub const SERVER_NAME: &str = "proverka-zadaniy";

/// Модель иногда присылает ошибки и признаки ИИ объектами ({"error": "…", "quote": "…"})
/// вместо строк — приводим к строкам: «текст — «цитата»».
pub fn as_text_items(j: &Json) -> Json {
    let one = |x: &Json| -> String {
        match x {
            Json::Str(s) => s.clone(),
            Json::Num(n) => format!("{}", n),
            Json::Obj(items) => {
                let pick = |keys: &[&str]| keys.iter().find_map(|k| items.iter().find(|(kk, v)| kk.eq_ignore_ascii_case(k) && !v.str_or("").trim().is_empty()).map(|(_, v)| v.str_or("")));
                let main = pick(&["text", "error", "what", "description", "issue", "problem", "message", "ошибка", "описание", "comment", "reason", "evidence"]);
                let quote = pick(&["quote", "citation", "fragment", "snippet", "цитата", "фрагмент"]);
                let task = pick(&["task", "n", "задание"]);
                match (main, quote) {
                    (Some(m), Some(q)) => format!("{}{} — «{}»", task.map(|t| format!("Задание {}: ", t)).unwrap_or_default(), m, q.trim_matches(|c| c == '«' || c == '»' || c == '"')),
                    (Some(m), None) => format!("{}{}", task.map(|t| format!("Задание {}: ", t)).unwrap_or_default(), m),
                    (None, Some(q)) => format!("«{}»", q),
                    // неизвестные поля — все значения через «; »
                    (None, None) => items.iter().map(|(_, v)| v.as_str().map(|s| s.to_string()).unwrap_or_else(|| v.to_string())).filter(|s| !s.trim().is_empty()).collect::<Vec<_>>().join("; "),
                }
            }
            Json::Null => String::new(),
            other => other.to_string(),
        }
    };
    match j {
        Json::Arr(a) => Json::Arr(a.iter().map(one).filter(|s| !s.trim().is_empty()).map(Json::Str).collect()),
        Json::Str(s) if !s.trim().is_empty() => Json::Arr(vec![Json::Str(s.clone())]),
        _ => Json::Arr(vec![]),
    }
}

/// Пункты разбора: номер и статус — строками, пояснение — строкой.
pub fn norm_tasks(j: &Json) -> Json {
    Json::Arr(
        j.as_arr()
            .iter()
            .map(|t| {
                let s = |k: &str| match t.get(k) {
                    Json::Str(x) => x.clone(),
                    Json::Num(n) => format!("{}", n),
                    Json::Null => String::new(),
                    o => as_text_items(&Json::Arr(vec![o.clone()])).as_arr().first().map(|x| x.str_or("")).unwrap_or_default(),
                };
                Json::obj().with("n", s("n")).with("status", s("status")).with("comment", s("comment"))
            })
            .collect(),
    )
}
