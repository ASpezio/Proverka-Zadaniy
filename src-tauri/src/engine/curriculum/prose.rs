//! Текстовые результаты СОО: только явные коды из документа.
//! Некодированные пункты под именованным заголовком получают служебную
//! метку, а не несуществующий код ФГОС. Сохранение — только после просмотра.
use super::Json;
use std::collections::BTreeMap;

fn unbullet(s: &str) -> &str {
    s.trim_start_matches(|c: char| c.is_whitespace() || "•·–—-−(«|▪●".contains(c))
}

// В PDF буква, дефис и номер результата могут оказаться разными фрагментами.
fn marker(s: &str) -> Option<(String, &str)> {
    let s = unbullet(s);
    let mut chars = s.chars();
    let first = chars.next()?.to_uppercase().next()?;
    if !matches!(first, 'Л' | 'М' | 'П' | 'О') {
        return None;
    }
    let mut tail = chars.as_str();
    let mut prefix = first.to_string();
    if let Some(ch @ ('Р' | 'К')) = chars.next().and_then(|c| c.to_uppercase().next()) {
        prefix.push(ch);
        tail = chars.as_str();
    }
    let spo = matches!(&*prefix, "ОК" | "ПК");
    if !spo && !matches!(&*prefix, "Л" | "М" | "П" | "ЛР" | "МР" | "ПР") {
        return None;
    }
    tail = tail.trim_start_matches([' ', '\u{a0}', '.', '–', '—', '-', '‑']);
    let mut n = tail.bytes().take_while(u8::is_ascii_digit).count();
    if n == 0 || n > 3 {
        return None;
    }
    if tail[n..].starts_with('.') && tail.as_bytes().get(n + 1).is_some_and(u8::is_ascii_digit) {
        n += 1 + tail[n + 1..].bytes().take_while(u8::is_ascii_digit).count();
    }
    if n > 7 || tail[n..].starts_with(char::is_alphanumeric) {
        return None;
    }
    Some((
        format!("{prefix}{}{}", if spo { " " } else { "" }, &tail[..n]),
        &tail[n..],
    ))
}

pub(crate) fn starts_with_code(s: &str) -> bool {
    marker(s).is_some_and(|(code, _)| !code.starts_with("ПР"))
}

// Не принимаем каждый номер абзаца РПД за код компетенции.
fn category(s: &str) -> Option<(char, &str)> {
    let line = unbullet(s).trim_start_matches(|c: char| c.is_ascii_digit() || ". )".contains(c));
    let lower = line.to_lowercase();
    for (prefix, letter) in [("личностн", 'Л'), ("метапредметн", 'М'), ("предметн", 'П')]
    {
        if lower.starts_with(prefix) && lower.contains("результат") {
            return Some((letter, line.split_once(':').map_or("", |(_, t)| t.trim())));
        }
    }
    None
}

fn numbered(s: &str) -> Option<&str> {
    let s = s.trim_start_matches('(');
    let n = s.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=3).contains(&n)
        && s[n..].starts_with(['.', ')'])
        && !s.as_bytes().get(n + 1).is_some_and(u8::is_ascii_digit)
    {
        Some(s[n + 1..].trim_start())
    } else {
        None
    }
}

pub(super) fn extract(section: &str) -> Result<Option<(Vec<Json>, bool)>, String> {
    // Колонки и дескрипторы вузовских РПД разбирает прежний обработчик.
    let lower = section.to_lowercase();
    if lower
        .split(|c: char| !c.is_alphabetic())
        .any(|s| matches!(s, "опк" | "идопк" | "ук" | "идук"))
        || lower.contains("на уровне знаний")
        || lower.contains("на уровне умений")
        || section.lines().any(|l| l.matches('|').count() >= 2)
    {
        return Ok(None);
    }
    let mut parts: Vec<(String, String)> = Vec::new();
    let mut group = None;
    let mut numbered_by_code = false;
    let mut counts = BTreeMap::<char, usize>::new();
    let mut has_school = false;
    let mut previous = None;
    for raw in section.lines() {
        let mut line = raw.trim();
        if let Some((letter, rest)) = category(line) {
            group = Some(letter);
            numbered_by_code = false;
            previous = None;
            line = rest;
        }
        if line.is_empty() || line.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        // Одно предложение может содержать несколько результатов. Разделяем
        // только явные начала пунктов, не ссылки на коды внутри описания.
        let mut offsets = vec![0];
        let mut split = false;
        for (i, c) in line.char_indices() {
            if split && !c.is_whitespace() && c != '«' && c != '(' {
                if i > 0 && marker(&line[i..]).is_some() {
                    if offsets.len() >= 400 {
                        return Err("В одной строке больше 400 пунктов РПД.".into());
                    }
                    offsets.push(i)
                }
                split = false;
            }
            if ".;:•".contains(c) {
                split = true;
            }
        }
        offsets.push(line.len());
        for pos in offsets.windows(2) {
            let item = line[pos[0]..pos[1]].trim();
            let list = numbered(item);
            let start = list.unwrap_or_else(|| unbullet(item));
            let (code, desc) = if let Some((code, rest)) = marker(start) {
                if code.starts_with("ПР") && group != Some('П') {
                    return Ok(None);
                }
                has_school |= !code.contains('К');
                numbered_by_code = true;
                (
                    code,
                    rest.trim_start_matches(|c: char| " .:;)–—-−|»".contains(c)),
                )
            } else if let Some(letter) =
                // Вложенные подпункты «Л1: — …; — …» относятся к Л1.
                group.filter(|_| {
                    !numbered_by_code && (list.is_some() || start != item || previous.is_none())
                })
            {
                let seq = counts.entry(letter).or_default();
                *seq += 1;
                (format!("ТЕКСТ-{letter}-{seq}"), start)
            } else {
                if let Some(index) = previous {
                    let (_, text): &mut (String, String) = &mut parts[index];
                    if !text.is_empty() {
                        text.push(' ');
                    }
                    text.push_str(item);
                }
                continue;
            };
            previous = Some(parts.len());
            parts.push((code, desc.to_owned()));
            if parts.len() > 400 {
                return Err("В разделе больше 400 пунктов. Выберите меньший фрагмент РПД.".into());
            }
        }
    }
    if parts.is_empty()
        || (!has_school && counts.is_empty() && parts.len() < 2)
        || parts
            .iter()
            .any(|(_, desc)| desc.chars().filter(|c| c.is_alphabetic()).count() < 3)
    {
        return Ok(None);
    }
    let mut rows = vec![];
    let mut seen = BTreeMap::new();
    for (code, desc) in parts {
        // Не перезаписываем два отличающихся определения одного кода.
        if let Some(old) = seen.insert(code.clone(), desc.clone()) {
            if old != desc {
                return Ok(None);
            }
            continue;
        }
        rows.push(Json::obj().with("code", code).with("description", desc));
    }
    Ok(Some((rows, !counts.is_empty())))
}

#[cfg(test)]
mod tests {
    use super::super::super::{
        api, core::Core, docx::learning_section, http::StdHttp, json, zip::ZipWriter,
    };
    use super::*;
    use std::{fs, sync::Arc};

    #[test]
    fn spo9_docx_through_api_without_model() {
        let root = std::env::temp_dir().join(format!("proverka-rpd9-{}", std::process::id()));
        let core = Core::new(root.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
        let path = root.join("РПД СПО-9.docx");
        let text = [
            "Оглавление",
            "1. Планируемые результаты ... 3",
            "2. Объём учебного предмета ... 9",
            "1.2. ПЛАНИРУЕМЫЕ РЕЗУЛЬТАТЫ",
            "Личностные результаты:",
            "Л 1. Критически оценивать",
            "качество материалов;",
            "Л‑2 — Соблюдать цифровую этику.",
            "Метапредметные результаты: М1. Сравнивать данные; М2. Проверять выводы.",
            "Предметные результаты",
            "П10) Строить диаграммы",
            "2. Объём и содержание",
            "3.1 Структура",
            "П11. Чужой результат",
        ];
        let body = text
            .iter()
            .map(|line| format!("<w:p><w:r><w:t>{line}</w:t></w:r></w:p>"))
            .collect::<String>();
        let mut zip = ZipWriter::new();
        zip.add(
            "word/document.xml",
            format!("<w:document><w:body>{body}</w:body></w:document>").as_bytes(),
        );
        fs::write(&path, zip.finish()).unwrap();
        let call = |method: &str, data: Json| {
            json::parse(&api::dispatch(&core, method, &data.to_string()).unwrap()).unwrap()
        };
        let text = call(
            "learning_text",
            Json::obj().with("path", path.to_string_lossy().to_string()),
        );
        let d = call("learning_parse", text);
        assert!(d.get("local").bool_or(false) && !d.get("temporary").bool_or(true));
        assert!(!d.get("section").str_or("").contains("Чужой"));
        let rows = d.get("items").as_arr();
        assert_eq!(
            rows.iter()
                .map(|r| r.get("code").str_or(""))
                .collect::<Vec<_>>(),
            ["Л1", "Л2", "М1", "М2", "П10"]
        );
        assert!(rows[0]
            .get("description")
            .str_or("")
            .contains("оценивать качество"));
        let st = call(
            "learning_save",
            Json::obj()
                .with("subject", "Информатика")
                .with("items", d.get("items").clone()),
        );
        assert_eq!(
            st.get("settings")
                .get("learning_catalogs")
                .get("Информатика")
                .as_arr()
                .len(),
            5
        );
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn unlabelled_school_items_are_not_official_codes() {
        let s=learning_section("Личностные результаты:\n1) Развивать самостоятельность;\n2) Отвечать за результат\nПредметные результаты:\n• Проектировать таблицы\n3.1. Структура дисциплины").unwrap();
        let (items, temporary) = extract(&s).unwrap().unwrap();
        assert!(
            temporary && items.len() == 3 && items[0].get("code").str_or("").starts_with("ТЕКСТ-")
        );
        assert!(!s.contains("Структура"));
    }
    #[test]
    fn extracts_inline_spo09_and_ignores_later_chapters() {
        let s=learning_section("Результаты обучения:\nОК 01. Выбирать инструменты; ПК 1.4 — Настраивать базу.\n2. Объём учебного предмета\n3.1. Структура дисциплины\nП1. Большой перечень тем, не являющийся результатами обучения. Продолжение тематического плана").unwrap();
        let (rows, temporary) = extract(&s).unwrap().unwrap();
        assert_eq!(rows.len(), 2);
        assert!(
            !temporary
                && rows[0].get("code").str_or("") == "ОК 01"
                && rows[1].get("code").str_or("") == "ПК 1.4"
        );
        assert!(!s.contains("тематического"));
    }
    #[test]
    fn explicit_codes_own_their_bullets() {
        let s = "Личностные результаты:\nЛ1. Ответственность:\n– проверять данные;\n– исправлять ошибки.\nЛ2. Самостоятельность";
        let (rows, temporary) = extract(s).unwrap().unwrap();
        assert_eq!(rows.len(), 2);
        assert!(
            !temporary
                && rows[0]
                    .get("description")
                    .str_or("")
                    .contains("исправлять ошибки")
        );
    }
    #[test]
    fn spo11_and_specialist_keep_model_descriptors() {
        use super::super::super::http::{HttpClient, HttpResponse};
        struct Model;
        impl HttpClient for Model {
            fn request(
                &self,
                _: &str,
                _: &str,
                _: &[(String, String)],
                body: Option<&str>,
                _: u64,
            ) -> Result<HttpResponse, String> {
                let body = body.unwrap();
                assert!(!body.contains("Тематический план"));
                let model_result = if body.contains("Фармацевт") {
                    Json::obj().with(
                        "items",
                        vec![
                            Json::obj().with("code", "ОПК-6"),
                            Json::obj()
                                .with("code", "ИДОПК-6.1")
                                .with("parent", "ОПК-6")
                                .with("master", "Анализ"),
                        ],
                    )
                } else {
                    assert!(body.contains("Сестринское дело"));
                    Json::obj()
                        .with(
                            "items",
                            vec![
                                Json::obj().with("code", "ОК 01"),
                                Json::obj().with("code", "ПК 1.4"),
                            ],
                        )
                        .with("common", Json::obj().with("know", "Общие знания"))
                };
                let response = Json::obj().with(
                    "choices",
                    vec![Json::obj().with(
                        "message",
                        Json::obj().with("content", model_result.to_string()),
                    )],
                );
                Ok(HttpResponse {
                    status: 200,
                    body: response.to_string(),
                })
            }
        }
        let root = std::env::temp_dir().join(format!("proverka-rpd11-{}", std::process::id()));
        let core = Core::new(root.clone(), Arc::new(Model), Arc::new(|_, _| {}));
        {
            let mut st = core.settings.lock().unwrap();
            st.set("active_provider", "fixture");
            st.set(
                "providers",
                vec![Json::obj()
                    .with("id", "fixture")
                    .with("kind", "openai")
                    .with("model", "example")],
            );
        }
        for (row, key, want) in [
            (
                "ОК 01 | ПК 1.4 | Сестринское дело | На уровне знаний",
                "know",
                "Общие знания",
            ),
            ("ОПК-6 | ИДОПК-6.1 | Фармацевт | Владеет", "parent", "ОПК-6"),
        ] {
            let data=Json::obj().with("text",format!("1. Перечень планируемых результатов обучения по дисциплине\n{row}\n3.1. Тематический план"));
            let parsed =
                json::parse(&api::dispatch(&core, "learning_parse", &data.to_string()).unwrap())
                    .unwrap();
            assert_eq!(parsed.get("items").as_arr()[1].get(key).str_or(""), want);
        }
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn preserve_tables_and_ignore_ordinary_pr_numbers() {
        for sample in [
            "ОК 01 | ПК 1.4 | На уровне знаний",
            "ОПК-6. Решает задачи. ИДОПК-6.1",
            "ПР1. Таблицы\nПР2. Диаграммы",
        ] {
            assert!(extract(sample).unwrap().is_none());
        }
        assert!(learning_section("ПР1. Таблицы\nПР2. Диаграммы").is_err());
    }
}
