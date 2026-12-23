//! Проверка ответа до применения рубрики и правил преподавателя.
//! Поля модели с результатами верификации не принимаем, вычисляем их сами.
use super::{
    core::norm_grade,
    detect::{normalize_quote, quote_matches},
    json::Json,
    mcp,
};
use std::collections::HashMap;

pub const PROMPT_VERSION: &str = "rubric-v2";
pub const TYPES: [&str; 6] = [
    "фактическая",
    "логическая",
    "вычислительная",
    "оформление",
    "неполный ответ",
    "следы ИИ",
];

/// Одна схема для прямой проверки и инструмента MCP.
pub fn rubric_schema() -> Json {
    let string = |desc: &str| Json::obj().with("type", "string").with("description", desc);
    let props = Json::obj()
        .with("name", string("Точное название критерия"))
        .with(
            "points",
            Json::obj().with("type", "number").with("minimum", 0),
        )
        .with("comment", string("Почему столько баллов"))
        .with(
            "quote",
            string("Короткая дословная цитата из работы, при отсутствии фрагмента пустая строка"),
        )
        .with(
            "confidence",
            Json::obj()
                .with("type", vec!["number".to_string(), "null".into()])
                .with("minimum", 0)
                .with("maximum", 1)
                .with("description", "Необязательная самооценка модели по критерию, не измеренная вероятность правильности"),
        );
    let fields = props
        .as_obj()
        .iter()
        .filter(|(k, _)| k != "confidence")
        .map(|(k, _)| k.clone())
        .collect::<Vec<_>>();
    Json::obj()
        .with("type", "array")
        .with(
            "description",
            "Критерии в порядке рубрики преподавателя, без рубрики пустой массив",
        )
        .with(
            "items",
            Json::obj()
                .with("type", "object")
                .with("properties", props)
                .with("required", fields),
        )
}

pub fn error_schema() -> Json {
    let string = |desc: &str| Json::obj().with("type", "string").with("description", desc);
    let props = Json::obj()
        .with(
            "type",
            string("Тип ошибки").with("enum", TYPES.map(str::to_owned).to_vec()),
        )
        .with(
            "topic",
            string("Краткое название темы или умения без личных данных"),
        )
        .with("description", string("Одна ошибка, без повторения цитаты"))
        .with(
            "quote",
            string("Точный короткий фрагмент работы, пусто только для пропуска"),
        )
        .with(
            "deduction",
            Json::obj()
                .with("type", "number")
                .with("minimum", 0)
                .with("maximum", 3)
                .with("description", "Снижение оценки от 5 за эту ошибку, за ИИ 0"),
        )
        .with(
            "criterion",
            string("Точное название критерия рубрики или пустая строка"),
        )
        .with(
            "points_lost",
            Json::obj()
                .with("type", "number")
                .with("minimum", 0)
                .with("description", "Потеря баллов этого критерия, без рубрики 0"),
        );
    let fields = props
        .as_obj()
        .iter()
        .map(|(k, _)| k.clone())
        .collect::<Vec<_>>();
    Json::obj().with("type", "array").with(
        "items",
        Json::obj()
            .with("type", "object")
            .with("properties", props)
            .with("required", fields),
    )
}

fn fragments(s: &str, out: &mut Vec<String>) {
    for (open, close) in [
        ('«', '»'),
        ('"', '"'),
        ('„', '“'),
        ('“', '”'),
        ('‘', '’'),
        ('`', '`'),
        ('\'', '\''),
    ] {
        let mut rest = s;
        while let Some((_, tail)) = rest.split_once(open) {
            let Some((q, suffix)) = tail.split_once(close) else {
                break;
            };
            if !q.trim().is_empty() {
                out.push(q.trim().to_owned());
            }
            rest = suffix;
        }
    }
}

fn collect(value: &Json, literal: bool, out: &mut Vec<String>) {
    match value {
        Json::Arr(a) => {
            for v in a {
                collect(v, literal, out);
            }
        }
        Json::Obj(fields) => {
            for (key, v) in fields {
                match key.to_lowercase().as_str() {
                    "quote" | "quotes" | "citation" | "citations" | "fragment" | "fragments"
                    | "snippet" | "excerpt" | "evidence" | "student_quote" | "student_text"
                    | "student_fragment" | "snippets" | "excerpts" | "цитата" | "цитаты"
                    | "фрагмент" | "фрагменты" => collect(v, true, out),
                    "topic" | "competencies" | "type" | "name" | "criterion" | "n" | "task"
                    | "deduction" | "points" | "points_lost" | "hallucinated" => (),
                    _ => collect(v, literal, out),
                }
            }
        }
        Json::Str(_) | Json::Num(_) => {
            let s = value.str_or("");
            if literal && !s.trim().is_empty() {
                let q = s.trim();
                // Модель иногда заключает само поле quote в кавычки.
                let mut embedded = Vec::new();
                fragments(q, &mut embedded);
                if embedded.len() > 1 {
                    out.extend(embedded);
                    return;
                }
                let q = [('«', '»'), ('"', '"'), ('“', '”'), ('`', '`')]
                    .into_iter()
                    .find_map(|(a, b)| {
                        q.strip_prefix(a)?
                            .strip_suffix(b)
                            .filter(|v| !v.contains(b))
                    })
                    .unwrap_or(q);
                if !q.is_empty() {
                    out.push(q.to_owned());
                }
            } else {
                fragments(&s, out);
            }
        }
        _ => (),
    }
}

/// Похожий фрагмент помогает найти место, но не подтверждает слова модели.
/// Не принимаем, например, 12,7% внутри −12,7% или A1 внутри A10.
/// Координаты в UTF-16 в тексте после normalize_quote (как в окне сверки).
fn locate(text: &str, quote: &str) -> Json {
    let mut locations = Vec::new();
    if !quote.is_empty() {
        for (start, _) in text.match_indices(quote) {
            let end = start + quote.len();
            let left = &text[..start];
            let right = &text[end..];
            let digit = |c: char| c.is_ascii_digit();
            let word = |c: char| c.is_alphanumeric() || c == '$' || c == '_';
            let decimal = |mut chars: std::str::Chars<'_>| {
                matches!(chars.next(), Some(',' | '.')) && chars.next().is_some_and(digit)
            };
            if quote.starts_with(word) && left.ends_with(word)
                || quote.ends_with(word) && right.starts_with(word)
                || quote.starts_with(digit)
                    && (left.trim_end().ends_with(['-', '−', '+'])
                        || left
                            .strip_suffix([',', '.'])
                            .is_some_and(|s| s.ends_with(digit)))
                || quote.ends_with(digit) && (right.starts_with('%') || decimal(right.chars()))
            {
                continue;
            }
            let at = left.encode_utf16().count();
            locations.push(
                Json::obj()
                    .with("start", at)
                    .with("end", at + quote.encode_utf16().count()),
            );
            if locations.len() == 2 {
                break;
            }
        }
    }
    let status = match locations.len() {
        1 => "exact",
        0 if quote_matches(text, quote) => "similar",
        0 => "missing",
        _ => "multiple",
    };
    Json::obj()
        .with("match", status)
        .with("locations", locations)
        .with("hallucinated", status != "exact")
}

#[cfg(not(feature = "journal-only"))]
pub(super) fn chat_quote(text: &str, quote: &str) -> Json {
    locate(&normalize_quote(text), &normalize_quote(quote))
}

struct Audit {
    text: String,
    matches: HashMap<String, Json>,
    checked: usize,
    missing: usize,
}

impl Audit {
    fn new(text: &str) -> Self {
        Self {
            text: normalize_quote(text),
            matches: HashMap::new(),
            checked: 0,
            missing: 0,
        }
    }

    fn check(&mut self, src: &Json, mut row: Json, ai: bool) -> Json {
        let mut quotes = vec![];
        collect(src, false, &mut quotes);
        if ai && quotes.is_empty() {
            let text = row.get("text").str_or("");
            if !text.trim().is_empty() {
                quotes.push(text);
            }
        }
        let mut results = vec![];
        let mut failed = false;
        for q in quotes {
            let norm = normalize_quote(&q);
            let location = self
                .matches
                .entry(norm)
                .or_insert_with_key(|k| locate(&self.text, k));
            let found = !rejected(location);
            self.checked += 1;
            self.missing += usize::from(!found);
            failed |= !found;
            results.push(location.clone().with("text", q));
        }
        row.set("quotes", results);
        row.set("hallucinated", failed);
        row
    }

    fn details(&mut self, value: &Json, ai: bool) -> Vec<Json> {
        let items = match value {
            Json::Arr(a) => a.as_slice(),
            _ => std::slice::from_ref(value),
        };
        let mut rows = vec![];
        for item in items {
            let text = mcp::as_text_items(&Json::Arr(vec![item.clone()]))
                .str_list()
                .into_iter()
                .next()
                .unwrap_or_default();
            if text.trim().is_empty() {
                continue;
            }
            let mut row = Json::obj().with("text", text);
            if !ai {
                let typ = item.get("type").str_or("").to_lowercase();
                if let Some(t) = TYPES.iter().find(|t| t.to_lowercase() == typ) {
                    row.set("type", *t);
                }
                row.set(
                    "topic",
                    super::text::clip(item.get("topic").as_str().unwrap_or("").trim(), 100),
                );
                row.set("criterion", item.get("criterion").str_or(""));
                for k in ["deduction", "points_lost"] {
                    if let Some(n) = item.get(k).as_f64().filter(|v| v.is_finite() && *v >= 0.0) {
                        row.set(k, n);
                    }
                }
            }
            rows.push(self.check(item, row, ai));
        }
        rows
    }
}

pub fn rejected(row: &Json) -> bool {
    row.get("hallucinated").bool_or(false)
}

pub fn trusted_tasks(llm: &Json) -> Vec<Json> {
    llm.get("tasks")
        .as_arr()
        .iter()
        .filter(|t| !rejected(t))
        .cloned()
        .collect()
}

pub fn ai_details(text: &str, llm: &Json) -> Vec<Json> {
    if let Json::Arr(a) = llm.get("ai_details") {
        return a.clone();
    }
    Audit::new(text).details(llm.get("ai_evidence"), true)
}

/// Общая точка входа для MCP, обычного ответа, пробной и повторной проверки.
pub fn prepare(text: &str, args: &Json, half: bool) -> Json {
    let mut audit = Audit::new(text);
    let mut llm = Json::obj()
        .with("prompt_version", PROMPT_VERSION)
        .with("response_checked", true);
    if let Some(reason) = super::grading_gate::response_issue(args) {
        llm.set("response_issue", reason);
    } else if args.get("_structured_mismatch").bool_or(false) {
        llm.set(
            "response_issue",
            "Ответ не соответствует запрошенной JSON-схеме. Проверьте разбор вручную.",
        );
    } else if let Some(path) =
        super::llm::grade_schema_error(args, &super::llm::grade_schema(), false)
    {
        llm.set(
            "response_issue",
            format!("Ответ не соответствует JSON-схеме в {path}. Проверьте разбор вручную."),
        );
    }
    let Some(raw) = super::grading_gate::grade(args) else {
        return llm;
    };
    for k in ["variant", "ai_detected", "ai_confidence"] {
        llm.set(k, args.get(k).clone());
    }
    let errors = audit.details(args.get("errors"), false);
    let ai = audit.details(args.get("ai_evidence"), true);
    let tasks = mcp::norm_tasks(args.get("tasks"))
        .as_arr()
        .iter()
        .zip(args.get("tasks").as_arr())
        .map(|(t, src)| audit.check(src, t.clone(), false))
        .collect::<Vec<_>>();
    let summary = args.get("summary");
    let detail = audit.check(summary, Json::obj().with("text", summary.str_or("")), false);
    let rubric = args
        .get("rubric")
        .as_arr()
        .iter()
        .map(|r| {
            let row = Json::obj()
                .with("name", r.get("name").str_or(""))
                .with("points", r.get("points").clone())
                .with("quote", r.get("quote").as_str().unwrap_or("").trim())
                .with(
                    "confidence",
                    match r.get("confidence") {
                        Json::Num(n) if (0.0..=1.0).contains(n) => Some(*n),
                        _ => None,
                    },
                )
                .with("comment", r.get("comment").str_or(""));
            audit.check(r, row, false)
        })
        .collect::<Vec<_>>();
    let mut grade = raw;
    let bad_task = tasks.iter().any(rejected);
    let bad_content =
        bad_task || rejected(&detail) || errors.iter().any(rejected) || rubric.iter().any(rejected);
    if bad_content {
        let bad = errors.iter().filter(|x| rejected(x)).collect::<Vec<_>>();
        let refund: Option<f64> = bad.iter().map(|x| x.get("deduction").as_f64()).sum();
        let supported: f64 = errors
            .iter()
            .filter(|x| !rejected(x))
            .map(|x| x.get("deduction").f64_or(0.0))
            .sum();
        // Не складываем повтор одного довода в разборе, выводе и списке ошибок.
        // Без разбивки нет основания автоматически превращать «2» в «5».
        grade = match refund {
            Some(n) if !bad.is_empty() => (raw + n).min(5.0),
            _ => {
                llm.set("deductions_incomplete", (5.0 - supported - raw) > 0.001);
                raw
            }
        };
    }
    let completeness = args.get("completeness").i64_or(100).clamp(0, 100);
    // Нельзя снижать за «выполнено меньше половины», если в разборе
    // нет ни одного подтверждённого указания на пропуск или неполный ответ.
    let supported_gap = tasks
        .iter()
        .any(|t| t.get("status").as_str() != Some("верно") && super::grading_gate::has_quote(t))
        || errors.iter().any(|e| {
            e.get("type").as_str() == Some("неполный ответ") && super::grading_gate::has_quote(e)
        });
    let bad_completeness = (completeness < 60 && !supported_gap)
        || tasks
            .iter()
            .any(|t| rejected(t) && t.get("status").as_str() != Some("верно"))
        || errors
            .iter()
            .any(|e| rejected(e) && e.get("type").as_str() == Some("неполный ответ"));
    llm.set("completeness", completeness);
    llm.set("unverified_completeness", bad_completeness);
    llm.set("raw_grade", raw);
    llm.set("grade", norm_grade(grade, half));
    llm.set("tasks", tasks);
    llm.set(
        "summary",
        if rejected(&detail) {
            String::new()
        } else {
            summary.str_or("")
        },
    );
    llm.set("summary_detail", detail);
    if !rubric.is_empty() {
        llm.set("rubric", rubric);
    }
    // Прежние потребители строк (отзывы, аналитика, ведомость) видят только подтверждённые ошибки.
    llm.set(
        "errors",
        errors
            .iter()
            .filter(|x| !rejected(x))
            .map(|x| x.get("text").clone())
            .collect::<Vec<_>>(),
    );
    llm.set("error_details", errors);
    llm.set(
        "ai_evidence",
        ai.iter().map(|x| x.get("text").clone()).collect::<Vec<_>>(),
    );
    llm.set("ai_details", ai);
    llm.set("quotes_checked", audit.checked);
    llm.set("hallucinations", audit.missing);
    llm
}

pub fn counts(llm: &Json) -> (usize, usize) {
    std::iter::once(llm)
        .chain(llm.get("opinions").as_arr())
        .fold((0, 0), |(n, b), x| {
            (
                n + x.get("quotes_checked").i64_or(0) as usize,
                b + x.get("hallucinations").i64_or(0) as usize,
            )
        })
}

/// Нельзя позволять сумме по рубрике вернуть исключённый штраф, если
/// модель не указала, с какого критерия его сняла.
pub fn unallocated(llm: &Json, rows: &[Json]) -> bool {
    llm.get("error_details").as_arr().iter().any(|e| {
        if !rejected(e)
            || e.get("deduction").as_f64() == Some(0.0)
                && e.get("points_lost").as_f64() == Some(0.0)
        {
            return false;
        }
        let key = normalize_quote(&e.get("criterion").str_or(""));
        !rows.iter().any(|r| {
            (!key.is_empty() && normalize_quote(&r.get("name").str_or("")) == key)
                || r.get("quotes")
                    .as_arr()
                    .iter()
                    .any(|q| rejected(q) && e.get("quotes").as_arr().contains(q))
        })
    })
}

/// Если довод привязан к критерию, возвращаем только снятые за него баллы.
/// При отсутствии разбивки сохраняем подтверждённые потери этого критерия.
pub fn criterion_points(llm: &Json, row: &mut Json, original: f64, max: f64) -> f64 {
    let name = normalize_quote(&row.get("name").str_or(""));
    let related = llm.get("error_details").as_arr().iter().filter(|x| {
        let key = normalize_quote(&x.get("criterion").str_or(""));
        !key.is_empty() && key == name
    });
    let mut refund = 0.0;
    let mut valid = 0.0;
    let mut unknown = false;
    for x in related {
        let lost = x.get("points_lost").f64_or(0.0);
        if rejected(x) {
            row.set("hallucinated", true);
            refund += lost;
            unknown |= lost == 0.0;
        } else {
            valid += lost;
        }
    }
    let points = if rejected(row) && (unknown || refund == 0.0) {
        original.max(max - valid)
    } else {
        original + refund
    };
    points.clamp(0.0, max)
}

#[cfg(all(test, not(feature = "journal-only")))]
mod tests {
    use super::super::{
        core::{Core, Rubric},
        http::StdHttp,
        json::parse,
        mcp::McpClient,
        report,
    };
    use super::*;
    use std::sync::Arc;

    #[test]
    fn checks_all_fields_and_ignores_model_flags() {
        let args = parse(r#"{
            "grade":3, "completeness":20,
            "errors":[
                {"type":"фактическая","description":"два примера","quotes":["цвет морской волны","несуществующий вариант"],"deduction":1,"hallucinated":false},
                {"type":"логическая","description":"нет связи","fragment":"ЦВЕТ  морской вОлны","deduction":1,"hallucinated":true}
            ],
            "tasks":[{"n":1,"comment":"Неверно «придуманный текст»"}],
            "summary":"Вывод про «цвет морской волны» и «оранжевый круг»",
            "ai_evidence":["Следы «цвет морской волны» и «фальшивая улика»"],
            "hallucinations":0
        }"#).unwrap();
        let llm = prepare("Цвет морской\nволны.", &args, true);
        assert_eq!(counts(&llm), (8, 4));
        assert_eq!(llm.get("grade").as_f64(), Some(4.0));
        assert!(rejected(&llm.get("error_details").as_arr()[0]));
        assert!(!rejected(&llm.get("error_details").as_arr()[1]));
        assert_eq!(llm.get("errors").str_list().len(), 1);
        assert!(llm.get("summary").str_or("").is_empty());
        assert!(llm.get("unverified_completeness").bool_or(false));
        assert!(trusted_tasks(&llm).is_empty());
        assert!(rejected(&llm.get("ai_details").as_arr()[0]));
    }

    #[test]
    fn unlinked_reduction_does_not_return_via_rubric() {
        let rub = Rubric::from_json(
            &parse(r#"{"items":[{"name":"А","max":6},{"name":"Б","max":4}]}"#).unwrap(),
        );
        let args = parse(r#"{"grade":3,"errors":[{"description":"вывод","quote":"«фрагмент работы» и «ложный пример»","deduction":1}],"rubric":[{"name":"А","points":2},{"name":"Б","points":2}]}"#).unwrap();
        let mut llm = prepare("фрагмент работы", &args, true);
        assert_eq!(counts(&llm), (2, 1));
        for _ in 0..2 {
            rub.apply(&mut llm, true);
            assert_eq!(llm.get("grade").as_f64(), Some(4.0));
            assert!(llm.get("rubric_incomplete").bool_or(false));
        }
    }

    #[test]
    fn restores_criterion_once_and_keeps_other_deductions() {
        let rub = Rubric::from_json(
            &parse(r#"{"items":[{"name":"А","max":6},{"name":"Б","max":4}]}"#).unwrap(),
        );
        let args = parse(
            r#"{"grade":2,"errors":[
            {"type":"логическая","description":"вывод","quote":"ложный фрагмент","criterion":"А","points_lost":2,"deduction":1},
            {"type":"логическая","description":"аргумент","quote":"настоящая строка","criterion":"А","points_lost":1,"deduction":1}
        ],"rubric":[{"name":"Б","points":2,"comment":"«невозможная цитата»"},{"name":"А","points":3,"comment":"«настоящая строка»"}]}"#,
        )
        .unwrap();
        let mut llm = prepare("Настоящая строка", &args, true);
        for _ in 0..2 {
            assert!(rub.apply(&mut llm, true));
            assert_eq!(llm.get("rubric_total").as_f64(), Some(9.0));
            let items = llm.get("rubric").as_arr();
            assert_eq!(items[0].get("points").as_f64(), Some(5.0));
            assert_eq!(items[1].get("points").as_f64(), Some(4.0));
            assert!(items.iter().all(rejected));
        }
    }

    #[test]
    fn preview_submit_second_opinion_and_recalculation_agree() {
        let dir = std::env::temp_dir().join(format!("pv-quotes-{}", std::process::id()));
        let core = Core::new(dir.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
        let path = dir.join("Лесовиков Вариант 1.txt");
        std::fs::write(
            &path,
            "Вариант 1. В примере приведён проверяемый фрагмент ответа.",
        )
        .unwrap();
        core.add_works(&[path.to_string_lossy().into_owned()], None, "");
        let id = core.ws.lock().unwrap().works[0].id.clone();
        let mut args = parse(
            r#"{"grade":3,"completeness":100,"errors":[
            {"description":"неверный пример","quote":"фантастический рисунок","deduction":1},
            {"description":"нет обоснования","quote":"проверяемый фрагмент","deduction":1}
        ]}"#,
        )
        .unwrap();
        args.set("work_id", &id);
        assert_eq!(
            mcp::preview_grade(&core, &id, &args, &Json::Null).unwrap(),
            4.0
        );
        let client = McpClient::for_work(core.clone(), "тест", &id);
        let response = client.call("submit_grade", args).unwrap();
        assert_eq!(response.get("final_grade").as_f64(), Some(4.0));
        core.settings
            .lock()
            .unwrap()
            .set("double_check", Json::obj().with("policy", "min"));
        core.attach_second_opinion(
            &id,
            &parse(r#"{"grade":2,"errors":["Ошибка «вымысел модели»"]}"#).unwrap(),
            "вторая",
        );
        core.ws
            .lock()
            .unwrap()
            .outcomes
            .get_mut(&id)
            .unwrap()
            .override_grade = Some(4.5);
        core.refinalize(&id).unwrap();
        let (rows, stats) = report::rows(&core, "", "");
        assert_eq!(rows[0].grade_num, Some(4.5));
        assert_eq!(stats.get("hallucinations").as_f64(), Some(2.0));
        assert_eq!(stats.get("quotes_checked").as_f64(), Some(3.0));
        assert!(!rows[0].comment.contains("фантастический"));
        assert_eq!(core.ws.lock().unwrap().outcomes[&id].grade, Some(4.0));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
