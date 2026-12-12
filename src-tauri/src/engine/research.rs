//! Исследовательский экспорт по разрешённым полям. Не сериализуем Work,
//! Outcome, пользовательские названия и фрагменты ответа целиком.
use super::{
    core::{Core, Outcome},
    evidence,
    json::Json,
    moodle,
};
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::sync::OnceLock;

const SUBJECTS: &[&str] = &[
    "Математика",
    "Алгебра",
    "Геометрия",
    "Информатика",
    "Русский язык",
    "Литература",
    "История",
    "Английский язык",
    "Обществознание",
    "Физика",
    "Химия",
    "Биология",
    "География",
    "Экономика",
    "Программирование",
    "Базы данных",
    "Компьютерные сети",
    "Право",
    "Статистика",
    "Математический анализ",
    "Высшая математика",
    "Инженерная графика",
];
const MODELS: &[&str] = &[
    "qwen4-35b-a3b",
    "qwen3.5-35b-a3b",
    "qwen3.5-9b",
    "qwen3-vl-8b-instruct",
    "qwen3:8b",
    "qwen3:14b",
    "qwen3:32b",
    "qwen2.5:7b",
    "qwen2.5:14b",
    "qwen2.5vl:7b",
    "qwen3-vl:8b",
    "qwen3.5:9b",
    "qwen4:35b",
    "gemma3:12b",
    "gemma3:4b",
    "gemma3:27b",
    "gpt-4o",
    "gpt-4o-mini",
    "gpt-5",
    "gpt-5-mini",
    "deepseek-chat",
    "deepseek-reasoner",
];

#[derive(Default)]
struct Labels(HashMap<String, usize>);
impl Labels {
    fn get(&mut self, value: &str, known: &[&str], prefix: &str) -> Option<String> {
        let key = value.trim().to_lowercase();
        if key.is_empty() {
            return None;
        }
        if let Some(name) = known.iter().find(|x| x.to_lowercase() == key) {
            return Some(name.to_string());
        }
        let next = self.0.len() + 1;
        let id = self.0.entry(key).or_insert(next);
        Some(format!("{prefix}-{id}"))
    }
}

fn record(id: u64, o: &Outcome, subject: Option<String>, level: Option<String>, model: Option<String>) -> Json {
    let llm = &o.llm;
    let criteria = llm
        .get("rubric")
        .as_arr()
        .iter()
        .enumerate()
        .map(|(i, c)| {
            Json::obj()
                .with("id", i + 1)
                .with("points", c.get("points").as_f64())
                .with("model_points", c.get("raw_points").as_f64())
                .with("max", c.get("max").as_f64())
        })
        .collect::<Vec<_>>();
    let types = evidence::TYPES
        .iter()
        .filter(|&&kind| {
            llm.get("error_details")
                .as_arr()
                .iter()
                .any(|e| !evidence::rejected(e) && e.get("type").as_str() == Some(kind))
                || (kind == "следы ИИ" && o.violation == "ai")
        })
        .map(|t| t.to_string())
        .collect::<Vec<_>>();
    let raw = llm
        .get("raw_grade")
        .as_f64()
        .or_else(|| llm.get("model_grade").as_f64())
        .or_else(|| llm.get("grade").as_f64());
    let version = llm.get("prompt_version").as_str().filter(|v| *v == evidence::PROMPT_VERSION || *v == "quotes-v1");
    let checked = llm.get("quotes_checked").as_f64();
    let bad = llm.get("hallucinations").as_f64();
    let ratio = checked.filter(|n| *n > 0.0).zip(bad).map(|(n, b)| b / n);
    let final_grade = o.final_grade();
    let edited = o.override_grade.is_some() || !o.override_violation.is_empty() || !o.ai_decision.is_empty();
    Json::obj()
        .with("work_id", format!("W{id:016x}"))
        .with("subject", subject)
        .with("education_level", level)
        .with("model", model)
        .with("prompt_version", version)
        .with("criteria", criteria)
        .with("error_types", types)
        .with("quotes_checked", checked)
        .with("hallucinations", bad)
        .with("hallucination_rate", ratio)
        .with("model_grade", raw)
        .with("automatic_grade", o.grade)
        .with("teacher_grade", final_grade.filter(|_| edited))
        .with("final_grade", final_grade)
        .with("grade_delta", final_grade.zip(raw).map(|(f, r)| f - r))
        .with("manual_delta", final_grade.filter(|_| edited).zip(o.grade).map(|(f, a)| f - a))
}

fn records(core: &Core, ids: &[String]) -> Vec<Json> {
    let selected: HashSet<_> = ids.iter().collect();
    let st = core.settings();
    let levels = super::settings::defaults().get("programs").str_list();
    let levels = levels.iter().map(String::as_str).collect::<Vec<_>>();
    let (mut subjects, mut programs, mut models) = (Labels::default(), Labels::default(), Labels::default());
    let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    // Ключ живёт только до закрытия приложения. Одинаковые ID в JSON и CSV,
    // но нельзя восстановить порядок поимённого списка по номеру строки.
    static KEY: OnceLock<RandomState> = OnceLock::new();
    let key = KEY.get_or_init(RandomState::new);
    let mut works: Vec<_> = ws
        .works
        .iter()
        .filter(|w| selected.contains(&w.id))
        .map(|w| (key.hash_one(&w.id), w))
        .collect();
    works.sort_by_key(|(id, _)| *id);
    let mut rows = vec![];
    for (id, w) in works {
        let Some(o) = ws
            .outcomes
            .get(&w.id)
            .filter(|o| o.status == "done" && o.llm.get("grade").as_f64().is_some())
        else {
            continue;
        };
        let subject = core
            .set_for_work(&ws, w)
            .and_then(|set| st.get("set_subjects").get(&set.id).as_str())
            .unwrap_or("");
        rows.push(record(
            id,
            o,
            subjects.get(subject, SUBJECTS, "Предмет"),
            programs.get(&core.program_of(&w.group), &levels, "Уровень"),
            models.get(&o.model, MODELS, "Модель"),
        ));
    }
    rows
}

fn encode(rows: Vec<Json>, format: &str) -> Result<String, String> {
    let first = rows.first().ok_or("Среди выбранных работ нет завершённых проверок модели")?;
    match format {
        "json" => Ok(Json::Arr(rows).pretty()),
        "csv" => {
            let mut table = vec![first.as_obj().iter().map(|(k, _)| k.clone()).collect()];
            for r in rows {
                table.push(
                    r.as_obj()
                        .iter()
                        .map(|(_, v)| match v {
                            Json::Null => String::new(),
                            Json::Str(s) => s.clone(),
                            _ => v.to_string(),
                        })
                        .collect(),
                );
            }
            Ok(moodle::write_csv(&table, ';'))
        }
        _ => Err("Выберите формат JSON или CSV".into()),
    }
}

pub fn export(core: &Core, p: &Json) -> Result<Json, String> {
    let path = p.get("path").as_str().filter(|s| !s.trim().is_empty()).ok_or("Не указан путь")?;
    let format = p.get("format").str_or("");
    if !path.to_lowercase().ends_with(&format!(".{format}")) {
        return Err("Проверьте расширение файла".into());
    }
    let rows = records(core, &p.get("ids").str_list());
    let n = rows.len();
    let body = encode(rows, &format)?;
    super::vault::write_atomic(std::path::Path::new(path), body.as_bytes()).map_err(|e| format!("Не удалось сохранить выборку: {e}"))?;
    Ok(Json::obj().with("count", n))
}

#[cfg(test)]
mod tests {
    use super::super::{http::StdHttp, json::parse};
    use super::*;
    use std::sync::Arc;

    #[test]
    fn json_and_csv_are_anonymous_and_equivalent() {
        let dir = std::env::temp_dir().join(format!("pv-research-{}", std::process::id()));
        let core = Core::new(dir.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
        let path = dir.join("Громобоева Вариант 1.txt");
        std::fs::write(&path, "Персональный текст").unwrap();
        core.add_works(&[path.to_string_lossy().into_owned()], None, "Пряничков");
        let id = core.ws.lock().unwrap().works[0].id.clone();
        let llm = parse(
            r#"{"grade":4,"raw_grade":3,"quotes_checked":4,"hallucinations":1,
            "summary":"Громобоева","prompt_version":"quotes-v1",
            "rubric":[{"name":"Пряничков","points":4,"max":5,"comment":"secret@example.org"}],
            "error_details":[{"text":"Громобоева","type":"фактическая"},{"type":"Пряничков"},{"type":"логическая","hallucinated":true}]
        }"#,
        )
        .unwrap();
        let outcome = Outcome {
            status: "done".into(),
            llm,
            grade: Some(4.0),
            override_grade: Some(4.5),
            model: "=Пряничков@example.org".into(),
            override_comment: "секрет".into(),
            ..Outcome::default()
        };
        core.ws.lock().unwrap().outcomes.insert(id.clone(), outcome);
        assert!(records(&core, &[]).is_empty());
        let mut exported_id = String::new();
        for fmt in ["json", "csv"] {
            let path = dir.join(format!("export.{fmt}"));
            let p = Json::obj()
                .with("path", path.to_string_lossy().to_string())
                .with("format", fmt)
                .with("ids", vec![id.clone(), id.clone()]);
            assert_eq!(export(&core, &p).unwrap().get("count").as_f64(), Some(1.0));
            let s = std::fs::read_to_string(path).unwrap();
            for private in ["Громобоева", "Пряничков", "@", "секрет", "Персональный", ".txt", id.as_str()]
            {
                assert!(!s.contains(private), "{private}");
            }
            if fmt == "json" {
                let j = parse(&s).unwrap();
                let row = &j.as_arr()[0];
                exported_id = row.get("work_id").str_or("");
                assert_eq!(row.get("grade_delta").as_f64(), Some(1.5));
                assert_eq!(row.get("manual_delta").as_f64(), Some(0.5));
                assert_eq!(row.get("hallucination_rate").as_f64(), Some(0.25));
                assert_eq!(row.get("error_types").str_list(), vec!["фактическая"]);
                assert_eq!(row.get("model").as_str(), Some("Модель-1"));
            } else {
                let (table, sep) = moodle::parse_csv(&s);
                assert_eq!(sep, ';');
                assert_eq!(table.len(), 2);
                assert_eq!(table[0].len(), table[1].len());
                let field = |k: &str| &table[1][table[0].iter().position(|v| v == k).unwrap()];
                assert_eq!(field("work_id"), &exported_id);
                assert_eq!(field("teacher_grade"), "4.5");
                assert_eq!(field("hallucination_rate"), "0.25");
                assert_eq!(parse(field("criteria")).unwrap().as_arr()[0].get("points").as_f64(), Some(4.0));
                assert_eq!(parse(field("error_types")).unwrap().str_list(), vec!["фактическая"]);
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_metadata_and_untrusted_labels() {
        let mut labels = Labels::default();
        assert_eq!(labels.get("математика", SUBJECTS, "Предмет").as_deref(), Some("Математика"));
        assert_eq!(
            labels.get("Математика (Пряничков)", SUBJECTS, "Предмет").as_deref(),
            Some("Предмет-1")
        );
        assert_eq!(
            labels.get("Математика (Пряничков)", SUBJECTS, "Предмет").as_deref(),
            Some("Предмет-1")
        );
        let o = Outcome {
            llm: Json::obj().with("grade", 4).with("prompt_version", "Пряничков"),
            grade: Some(4.0),
            ..Outcome::default()
        };
        let r = record(1, &o, None, None, None);
        for key in ["teacher_grade", "manual_delta", "prompt_version", "hallucination_rate"] {
            assert!(r.get(key).is_null());
        }
        assert!(encode(vec![], "csv").is_err());
    }
}
