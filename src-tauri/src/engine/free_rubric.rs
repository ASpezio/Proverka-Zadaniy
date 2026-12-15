//! Шаблоны для режима «Без задания». Определения и правила расчёта одни
//! для интерфейса, прямого запроса, MCP, второго мнения и пересчёта.
use super::{
    core::{ext_of, fnv, Work},
    json::Json,
};

const KINDS: [&str; 3] = ["report", "excel", "access"];
const REPORT: [(&str, i32, &str); 4] = [
    ("Содержание", 40, "Понятна цель; факты верны; термины употреблены точно; нет противоречий."),
    ("Обоснование", 30, "Метод подходит; ход решения прослеживается; рассуждения или расчёты верны; вывод следует из результатов."),
    ("Полнота", 20, "Есть исходные данные; раскрыты существенные этапы; приведён результат; дан ответ на поставленный вопрос."),
    ("Оформление", 10, "Структура понятна; текст читаем; иллюстрации и таблицы понятны; обозначения единообразны."),
];
const EXCEL: [(&str, i32, &str); 4] = [
    ("Формулы", 40, "Вычисления не подменены числами; функции выбраны верно; ссылки и диапазоны корректны; при копировании формулы сохраняют смысл."),
    ("Результаты", 30, "Расчёты верны; итоги согласуются с исходными данными; отсутствуют ошибки вычислений; округление уместно."),
    ("Данные", 20, "Исходные значения полны; типы данных подходят; таблица имеет ясную структуру; нет случайных дублей."),
    ("Читаемость", 10, "Есть заголовки; понятны единицы; форматы значений уместны; итог отличим от исходных данных."),
];
const ACCESS: [(&str, i32, &str); 4] = [
    ("Структура базы", 35, "Сущности выделены верно; поля относятся к сущности; типы полей подходят; нет лишнего дублирования данных."),
    ("Связи и ключи", 30, "Записи идентифицируемы; внешние ключи согласованы; кратность связей обоснована; целостность данных соблюдена."),
    ("Работа с данными", 25, "Данные достаточны; выборки по смыслу верны; результаты согласованы; назначение имеющихся объектов понятно."),
    ("Оформление базы", 10, "Названия объектов понятны; поля подписаны; обозначения единообразны; результаты читаемы."),
];

fn definition(
    kind: &str,
) -> (
    &'static str,
    &'static [(&'static str, i32, &'static str); 4],
) {
    match kind {
        "excel" => ("Excel", &EXCEL),
        "access" => ("Access", &ACCESS),
        _ => ("Отчёт", &REPORT),
    }
}

pub fn defaults() -> Json {
    let mut cfg = Json::obj().with("mode", "off");
    for kind in KINDS {
        let weights = definition(kind)
            .1
            .iter()
            .map(|(_, max, _)| Json::from(*max))
            .collect();
        cfg.set(
            kind,
            Json::obj().with("weights", Json::Arr(weights)).with(
                "scale",
                Json::obj().with("5", 85).with("4", 70).with("3", 50),
            ),
        );
    }
    cfg
}

pub fn validate(cfg: &Json) -> Result<(), String> {
    if !matches!(
        cfg.get("mode").as_str(),
        Some("off" | "auto" | "report" | "excel" | "access")
    ) {
        return Err("Неизвестный шаблон свободной проверки.".into());
    }
    let percent = |n: &Json| {
        n.as_f64()
            .filter(|x| (1.0..=100.0).contains(x) && x.fract() == 0.0)
    };
    for kind in KINDS {
        let (title, items) = definition(kind);
        let weights = cfg.get(kind).get("weights").as_arr();
        if weights.len() != items.len()
            || weights.iter().filter_map(percent).count() != weights.len()
            || weights.iter().filter_map(percent).sum::<f64>() != 100.0
        {
            return Err(format!(
                "«{title}»: нужны четыре целых положительных веса с суммой 100 %."
            ));
        }
        let scale = cfg.get(kind).get("scale");
        let p = ["3", "4", "5"].map(|k| percent(scale.get(k)).unwrap_or(0.0));
        if !(p[0] > 0.0 && p[0] < p[1] && p[1] < p[2]) {
            return Err(format!(
                "«{title}»: задайте возрастающие целые пороги для «3», «4» и «5» от 1 до 100 %."
            ));
        }
    }
    Ok(())
}

fn template(kind: &str, cfg: &Json) -> Json {
    let (title, items) = definition(kind);
    let weights = cfg.get(kind).get("weights").as_arr();
    let rows = items
        .iter()
        .zip(weights)
        .map(|((name, _, desc), max)| {
            Json::obj()
                .with("name", *name)
                .with("max", max.clone())
                .with("desc", *desc)
        })
        .collect();
    let mut out = Json::obj()
        .with("title", title)
        .with("kind", kind)
        .with("items", Json::Arr(rows))
        .with("scale", cfg.get(kind).get("scale").clone());
    // Изменение хотя бы одного веса или описания даёт другую версию и ключ кэша.
    let version = format!("1.{:08x}", fnv(out.to_string().as_bytes()) as u32);
    out.set("version", version);
    out
}

pub fn catalog() -> Json {
    let defaults = defaults();
    Json::Arr(KINDS.iter().map(|kind| template(kind, &defaults)).collect())
}

fn choose(mode: &str, path: &str, sources: &[String]) -> &'static str {
    if mode == "auto" {
        for file in std::iter::once(path).chain(sources.iter().map(String::as_str)) {
            match ext_of(file).as_str() {
                "mdb" | "accdb" => return "access",
                "xlsx" | "xlsm" | "xls" | "ods" => return "excel",
                _ => {}
            }
        }
        return "report";
    }
    KINDS.into_iter().find(|k| *k == mode).unwrap_or("")
}

pub fn selected(w: &Work, cfg: &Json) -> Json {
    if !w.free_check() {
        return Json::Null;
    }
    let kind = choose(&cfg.get("mode").str_or("off"), &w.path, &w.sources);
    if kind.is_empty() || validate(cfg).is_err() {
        Json::Null
    } else {
        template(kind, cfg)
    }
}

/// Каждый критерий содержит ровно четыре признака. Модель не выбирает
/// произвольный размер штрафа. Сумма весов равна 100, четверти точны в f64.
pub fn instruction(snapshot: &Json) -> String {
    let title = snapshot.get("title").str_or("");
    let scale = snapshot.get("scale");
    format!("Свободная проверка, шаблон «{title}». У каждого критерия четыре признака, разделённые точкой с запятой. Каждый подтверждённый недостаток снимает ровно четверть максимума критерия. Один и тот же недостаток учитывай один раз, даже если его следствие повторяется. Не требуй не предусмотренных целью работы объектов. В points запиши максимум, ¾, ½, ¼ или 0 от максимума в баллах. Для каждого снижения объясни причину в comment и приведи точное подтверждение (цитату в quote, лист и ячейку, объект БД). Если данных недостаточно для оценки критерия, пропусти его и объясни это в summary. Пороги: «5» от {} %, «4» от {} %, «3» от {} %.",
        scale.get("5").f64_or(85.0), scale.get("4").f64_or(70.0), scale.get("3").f64_or(50.0))
}

pub fn normalize(points: f64, max: f64) -> Option<f64> {
    if !(0.0..=max).contains(&points) || max <= 0.0 {
        return None;
    }
    let aligned = (points / max * 4.0).round() * max / 4.0;
    // Не придумывать, какой признак не выполнен, если модель не соблюла шкалу.
    ((aligned - points).abs() < 0.000_001).then_some(aligned)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn templates_weigh_one_hundred_and_follow_files() {
        let mut cfg = defaults();
        assert!(validate(&cfg).is_ok());
        assert_eq!(
            choose("auto", "Отчёт.docx", &["таблица.XLSX".into()]),
            "excel"
        );
        assert_eq!(choose("auto", "База.ACCDB", &[]), "access");
        assert_eq!(choose("auto", "Отчёт.docx", &[]), "report");
        assert_eq!(choose("report", "База.mdb", &[]), "report");
        for t in catalog().as_arr() {
            assert_eq!(
                t.get("items")
                    .as_arr()
                    .iter()
                    .map(|x| x.get("max").f64_or(0.0))
                    .sum::<f64>(),
                100.0
            );
            assert!(t.get("items").as_arr().iter().all(|x| x
                .get("desc")
                .str_or("")
                .split(';')
                .count()
                == 4));
        }
        assert_eq!(normalize(26.25, 35.0), Some(26.25));
        assert_eq!(normalize(15.0, 30.0), Some(15.0));
        for n in [-1.0, 19.0, 31.0, f64::NAN] {
            assert!(normalize(n, 30.0).is_none());
        }
        for w in [
            "[40,30,20,11]",
            "[40,30,30,0]",
            "[50,50]",
            "[35,35.5,20,9.5]",
        ] {
            cfg.get_mut("report")
                .unwrap()
                .set("weights", super::super::json::parse(w).unwrap());
            assert!(validate(&cfg).is_err());
        }
        cfg = defaults();
        cfg.get_mut("excel")
            .unwrap()
            .get_mut("scale")
            .unwrap()
            .set("4", 85);
        assert!(validate(&cfg).is_err());
    }
}

#[cfg(all(test, not(feature = "journal-only")))]
mod integration_tests {
    use super::super::{api, core::Core, http::StdHttp, json::parse, mcp::McpClient};
    use super::*;
    use std::{fs, sync::Arc};

    #[test]
    fn weighted_and_blind_workflow_keeps_real_identity_and_grade_history() {
        let dir = std::env::temp_dir().join(format!("pv-rubric-blind-{}", std::process::id()));
        let core = Core::new(dir.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
        let request = |method: &str, body: Json| {
            api::dispatch(&core, method, &body.to_string()).and_then(|s| parse(&s))
        };
        let configure = |patch: Json| request("set_settings", Json::obj().with("settings", patch));
        let name = "Пробников Макар";
        let path = dir.join("Пробников_Макар.txt");
        fs::write(
            &path,
            "Площадь квадрата вычислена верно, но вывод не соответствует результату.",
        )
        .unwrap();
        request(
            "journal_roster",
            Json::obj()
                .with("group", "Т-1")
                .with("names", vec![name.to_string()]),
        )
        .unwrap();
        let data = request(
            "add_paths",
            Json::obj()
                .with("paths", vec![path.to_string_lossy().to_string()])
                .with("kind", "works")
                .with("group", "Т-1")
                .with("free_check", true),
        )
        .unwrap();
        let id = data.get("added_ids").str_list().remove(0);
        let fp = || {
            let ws = core.ws.lock().unwrap();
            core.fingerprint(&ws, &ws.works[0])
        };
        let initial = fp();
        let patch = |kind: &str| Json::obj().with("free_rubric", Json::obj().with("mode", kind));
        assert!(configure(patch("missing")).is_err());
        assert!(
            configure(parse(r#"{"free_rubric":{"excel":{"weights":[0,10,40,50]}}}"#).unwrap())
                .is_err()
        );
        configure(
            patch("auto")
                .with("blind_review", true)
                .with("journal_auto", true),
        )
        .unwrap();
        assert_ne!(fp(), initial);
        assert!(!core.journal_auto_allowed());
        let pick = Json::obj().with("id", &id);
        let prompt = request("prompt_preview", pick.clone())
            .unwrap()
            .get("user")
            .str_or("");
        assert!(
            prompt.contains("Содержание")
                && prompt.contains("четверть")
                && !prompt.contains("ловуш")
        );
        let client = McpClient::new(core.clone(), "тест");
        let compact =
            super::super::grader::build_direct_prompt_with(&client, &id, 5200, "dense", None)
                .unwrap();
        assert!(
            compact.contains("четверть")
                && compact.contains("Оформление")
                && compact.contains("результату")
        );
        let complete = |j:Json| j.with("summary","Проверено").with("completeness",100)
            .with("ai_detected",false).with("ai_confidence",0).with("ai_evidence",Json::arr())
            .with("tasks",Json::arr()).with("errors",Json::arr());
        let answer = complete(parse(r#"{"grade":2,"rubric":[{"name":"Содержание","points":30,"comment":"Неверный вывод","quote":"вывод не соответствует результату"},{"name":"Обоснование","points":22.5},{"name":"Полнота","points":20},{"name":"Оформление","points":10}]}"#).unwrap()).with("work_id", &id);
        client.call("submit_grade", answer.clone()).unwrap();
        let work = || request("work", pick.clone()).unwrap();
        let state = work();
        let result = state.get("outcome").get("llm");
        assert_eq!(result.get("rubric_total").as_f64(), Some(82.5));
        assert_eq!(result.get("rubric_grade").as_f64(), Some(4.5));
        assert_eq!(
            result.get("free_rubric").get("kind").as_str(),
            Some("report")
        );
        assert_eq!(state.get("student").as_str(), Some(name));
        assert!(request("journal_add", Json::obj()).is_err());
        assert!(core.journal.lock().unwrap().entries.is_empty());
        configure(parse(r#"{"double_check":{"policy":"min"}}"#).unwrap()).unwrap();
        let other = parse(r#"{"grade":5,"rubric":[{"name":"Содержание","points":10},{"name":"Обоснование","points":15},{"name":"Полнота","points":20},{"name":"Оформление","points":10}]}"#).unwrap();
        core.attach_second_opinion(&id, &complete(other), "другая модель");
        assert_eq!(work().get("outcome").get("final_grade").as_f64(), Some(3.0));
        // Смена весов не меняет уже проверенную работу при пересчёте других правил.
        let prior = fp();
        configure(parse(r#"{"free_rubric":{"report":{"weights":[20,20,20,40]}}}"#).unwrap())
            .unwrap();
        assert_ne!(fp(), prior);
        configure(patch("excel")).unwrap();
        core.refinalize(&id).unwrap();
        assert_eq!(
            work()
                .get("outcome")
                .get("llm")
                .get("rubric_total")
                .as_f64(),
            Some(82.5)
        );
        configure(Json::obj().with("blind_review", false)).unwrap();
        assert!(core.journal_auto_allowed());
        assert!(work().get("outcome").get("manual_review").bool_or(false));
        request("journal_add", Json::obj()).unwrap();
        assert!(core.journal.lock().unwrap().entries.is_empty());
        request("set_override", pick.clone().with("grade",3)).unwrap();
        request("journal_add", Json::obj()).unwrap();
        let entry = core.journal.lock().unwrap().entries[0].clone();
        assert_eq!(entry.student, name);
        assert_eq!(entry.grade, Some(3.0));
        // Ответ не по действующей рубрике: без произвольного нуля за пропуски.
        client
            .call("submit_grade", answer.with("grade", 4))
            .unwrap();
        let after = work();
        let review = after.get("outcome").get("llm");
        assert!(review.get("rubric_incomplete").bool_or(false));
        assert!(review.get("rubric_total").is_null());
        assert_eq!(review.get("grade").as_f64(), Some(4.0));
        fs::remove_dir_all(dir).unwrap();
    }
}
