use super::super::{
    api,
    core::Core,
    evidence,
    http::StdHttp,
    json::parse,
    mcp::{preview_grade, McpClient},
    zip::ZipWriter,
};
use super::*;
use std::fs;
use std::sync::Arc;

fn answer() -> Json {
    parse(r#"{"grade":5,"summary":"Вычисление верно.","tasks":[{"n":"1","status":"верно","comment":"Проверено"}],"completeness":100,"ai_detected":false,"ai_confidence":0,"ai_evidence":[],"errors":[]}"#).unwrap()
}

fn api(c: &Arc<Core>, method: &str, data: Json) -> Json {
    parse(&api::dispatch(c, method, &data.to_string()).unwrap()).unwrap()
}

fn fixture(case: &str) -> Arc<Core> {
    let dir = std::env::temp_dir().join(format!("pv-gate-{case}-{}", std::process::id()));
    Core::new(dir, Arc::new(StdHttp), Arc::new(|_, _| {}))
}

fn add(c: &Arc<Core>, path: &str, data: impl AsRef<[u8]>, free: bool) -> String {
    let f = c.data_dir.join(path);
    fs::write(&f, data).unwrap();
    let result = api(
        c,
        "add_paths",
        Json::obj()
            .with("group", "Тестовая")
            .with("free_check", free)
            .with("paths", vec![f.to_string_lossy().to_string()]),
    );
    result.get("added_ids").idx(0).as_str().unwrap().to_owned()
}

fn outcome(c: &Arc<Core>, id: &str) -> Outcome {
    c.ws.lock().unwrap().outcomes[id].clone()
}

#[test]
fn shared_word_and_different_workbooks_are_not_copies_even_with_same_extracted_text() {
    let c = fixture("bundles");
    let mut doc = ZipWriter::new();
    let boilerplate = (0..100)
        .map(|i| format!("пункт{i}"))
        .collect::<Vec<_>>()
        .join(" ");
    doc.add_str("word/document.xml",&format!("<w:document><w:body><w:p><w:r><w:t>{boilerplate}</w:t></w:r></w:p></w:body></w:document>"));
    let bytes = doc.finish();
    let submit = |name: &str, n: usize, reverse: bool| {
        let mut book = ZipWriter::new();
        book.add_str(
            "xl/workbook.xml",
            r#"<workbook><sheets><sheet name="Расчёт" r:id="s"/></sheets></workbook>"#,
        );
        book.add_str("xl/_rels/workbook.xml.rels",r#"<Relationships><Relationship Id="s" Target="worksheets/sheet1.xml"/></Relationships>"#);
        book.add_str("xl/worksheets/sheet1.xml",&format!(r#"<worksheet><sheetData><row r="1"><c r="A1"><f>1+{n}</f><v>{}</v></c></row></sheetData></worksheet>"#,n+1));
        let word = add(&c, &format!("{name}.docx"), &bytes, true);
        let xls = add(&c, &format!("{name}.xlsx"), book.finish(), true);
        let ids = if reverse {
            vec![xls, word]
        } else {
            vec![word, xls]
        };
        api(&c, "merge_works", Json::obj().with("ids", ids.clone()));
        ids[0].clone()
    };
    let a = submit("Лесовиков", 2, false);
    let b = submit("Громобоева", 3, false);
    let m = McpClient::new(c.clone(), "тест");
    m.call("submit_grade", answer().with("work_id", &a))
        .unwrap();
    assert_eq!(outcome(&c, &a).journal_grade(), Some(5.));
    {
        let ws = c.ws.lock().unwrap();
        assert!(ws.plag.is_empty());
        assert!(ws.shared_files.contains(&a) && ws.shared_files.contains(&b));
    }
    let d = submit("Карамелькин", 2, true);
    let checked = outcome(&c, &a);
    assert_eq!(checked.grade, Some(5.));
    assert!(checked.violation.is_empty() && checked.manual_review());
    assert_eq!(checked.journal_grade(), None);
    let ws = c.ws.lock().unwrap();
    assert_eq!(ws.plag.len(), 1);
    let (left, right, score) = &ws.plag[0];
    assert!((left == &a && right == &d) || (left == &d && right == &a));
    assert_eq!(*score, 1.);
    drop(ws);
    c.save_session();
    let reopened = fixture("bundles");
    let ws = reopened.ws.lock().unwrap();
    let saved = ws
        .works
        .iter()
        .find(|w| w.name == "Лесовиков.docx")
        .unwrap();
    assert!(ws.outcomes[&saved.id].manual_review());
    assert_eq!(ws.plag.len(), 1);
    drop(ws);
    fs::remove_dir_all(&c.data_dir).unwrap();
}

#[test]
fn both_models_reject_non_numbers_out_of_range_and_incomplete_second_opinions() {
    let c = fixture("strict");
    let id = add(&c, "Медовая.txt", "Результат 2 + 3 = 5.", true);
    let m = McpClient::new(c.clone(), "тест");
    c.settings
        .lock()
        .unwrap()
        .set("double_check", Json::obj().with("policy", "min"));
    for score in [
        Json::Null,
        Json::from("4"),
        Json::from("отлично"),
        Json::Bool(true),
        Json::from(1),
        Json::from(5.1),
    ] {
        let bad = answer().with("grade", score).with("work_id", &id);
        assert!(m.call("submit_grade", bad.clone()).is_err());
        assert!(preview_grade(&c, &id, &bad, &Json::Null).is_err());
        m.call("submit_grade", answer().with("work_id", &id))
            .unwrap();
        c.attach_second_opinion(&id, &bad, "вторая");
        let o = outcome(&c, &id);
        assert_eq!(o.grade, Some(5.));
        assert!(o.llm.get("opinions").as_arr().is_empty());
        assert!(o.manual_review());
        assert_eq!(o.journal_grade(), None);
    }
    for bad in [
        Json::obj().with("grade", 2),
        answer().with("grade", 2).with("completeness", 101),
        answer().with("grade", 3).with("salvaged", true),
    ] {
        m.call("submit_grade", answer().with("work_id", &id))
            .unwrap();
        c.attach_second_opinion(&id, &bad, "вторая");
        let o = outcome(&c, &id);
        assert!(o.manual_review());
        assert_eq!(o.grade, Some(5.));
        assert_eq!(
            api(&c, "journal_add", Json::obj()).get("added").as_f64(),
            Some(0.)
        );
    }
    fs::remove_dir_all(&c.data_dir).unwrap();
}

#[test]
fn unsupported_remarks_and_ambiguous_evidence_need_a_teacher() {
    let text = "10 + 3 = 13. A1 / B1. Изменение −12,7%. Пример ответа. Пример ответа.";
    let result = |q: &str| {
        let raw = answer().with("grade", 4).with(
            "errors",
            vec![Json::obj()
                .with("description", "Ошибка")
                .with("quote", q)
                .with("deduction", 1)],
        );
        Outcome {
            status: "done".into(),
            grade: Some(4.),
            llm: evidence::prepare(text, &raw, true),
            ..Default::default()
        }
    };
    let exact = result("10 + 3 = 13");
    assert_eq!(exact.journal_grade(), Some(4.));
    for (q, status) in [
        ("10 + 3 = 14", "similar"),
        ("A1 * B1", "similar"),
        ("12,7%", "similar"),
        ("Пример ответа", "multiple"),
        ("Фрагмент без опоры", "missing"),
    ] {
        let o = result(q);
        let quote = o.llm.get("error_details").idx(0).get("quotes").idx(0);
        assert_eq!(quote.get("match").as_str(), Some(status), "{q}");
        assert_eq!(
            quote.get("locations").as_arr().len(),
            if status == "multiple" { 2 } else { 0 }
        );
        assert!(o.manual_review());
        assert_eq!(o.journal_grade(), None);
    }
    assert!(result("").manual_review());
    let partial = evidence::prepare(text, &answer().with("completeness", 20), true);
    assert!(partial.get("unverified_completeness").bool_or(false));
    assert!(unsupported(&partial));
    let raw = answer()
        .with("grade", 2)
        .with("summary", "Снижение за «несуществующую строку»");
    let unverified = evidence::prepare(text, &raw, true);
    assert_eq!(grade(&unverified), Some(2.)); // Не превращаем отсутствие разбивки в пятёрку.
    assert!(unsupported(&unverified));
}

#[test]
fn recompute_both_rubrics_before_every_merge_and_after_restart() {
    for free in [false, true] {
        let c = fixture(if free { "free" } else { "regular" });
        let path = c.data_dir.join("ПР1.txt");
        fs::write(&path, "Вариант 1\nОпишите метод контрольного расчёта.").unwrap();
        c.add_tasks(&[path.to_string_lossy().to_string()], None, "");
        let id = add(
            &c,
            "Лесовиков ПР1 Вариант 1.txt",
            "Вариант 1. Контрольный расчёт принят.",
            free,
        );
        let sid = c.ws.lock().unwrap().sets[0].id.clone();
        let mut st = c.settings.lock().unwrap();
        if free {
            st.get_mut("free_rubric").unwrap().set("mode", "report");
        } else {
            st.set(
                "rubrics",
                Json::obj().with(
                    &sid,
                    parse(r#"{"items":[{"name":"Итог","max":100}]}"#).unwrap(),
                ),
            );
        }
        drop(st);
        let rows = |low: bool| {
            let points = if low {
                if free {
                    vec![10, 15, 20, 10]
                } else {
                    vec![55]
                }
            } else if free {
                vec![40, 30, 20, 10]
            } else {
                vec![100]
            };
            let rubric = points
                .into_iter()
                .map(|n| {
                    Json::obj()
                        .with("points", n)
                        .with("quote", "Контрольный расчёт")
                })
                .collect::<Vec<_>>();
            answer().with("work_id", &id).with("rubric", rubric)
        };
        let m = McpClient::new(c.clone(), "тест");
        m.call("submit_grade", rows(false)).unwrap();
        c.attach_second_opinion(&id, &rows(true), "другой проверяющий");
        for (policy, expected) in [("min", 3.), ("max", 5.), ("median", 4.), ("avg", 4.)] {
            c.settings
                .lock()
                .unwrap()
                .set("double_check", Json::obj().with("policy", policy));
            c.refinalize(&id).unwrap();
            let o = outcome(&c, &id);
            assert_eq!(o.grade, Some(expected), "{free} {policy}: {:?}", o.review);
            assert!(o.manual_review());
            assert!(o.journal_grade().is_none());
        }
        c.save_settings();
        c.save_session();
        c.reload_from_disk();
        let id = c.ws.lock().unwrap().works[0].id.clone();
        c.refinalize(&id).unwrap();
        assert_eq!(outcome(&c, &id).grade, Some(4.));
        assert!(outcome(&c, &id).manual_review());
        api(
            &c,
            "set_override",
            Json::obj()
                .with("id", &id)
                .with("grade", 4)
                .with("confirm_grade", true),
        );
        assert_eq!(outcome(&c, &id).journal_grade(), Some(4.));
        assert_eq!(
            api(&c, "journal_add", Json::obj()).get("added").as_f64(),
            Some(1.)
        );
        m.call(
            "submit_grade",
            Json::obj().with("work_id", &id).with("grade", 4),
        )
        .unwrap();
        assert!(outcome(&c, &id).manual_review()); // Старое подтверждение не одобряет новый ответ.
        fs::remove_dir_all(&c.data_dir).unwrap();
    }
}

#[test]
fn cache_is_not_a_source_of_teacher_approval_or_feedback() {
    let c = fixture("cache");
    let a = add(&c, "Лесовиков.txt", "Полный ответ.", true);
    let b = add(&c, "Полянкина.txt", "Полный ответ.", true);
    let mut ws = c.ws.lock().unwrap();
    let key = c.fingerprint(&ws, &ws.works[0]);
    let source = ws.outcomes.get_mut(&a).unwrap();
    source.llm = evidence::prepare("Полный ответ.", &answer(), true);
    source.fingerprint = key;
    source.status = "done".into();
    source.grade = Some(5.);
    source.override_grade = Some(3.);
    source.override_violation = "ai".into();
    source.feedback = "Личный отзыв".into();
    source.override_comment = "Личное решение".into();
    source.confirm_review();
    drop(ws);
    c.cache_store(&a);
    assert!(c.cache_restore(&b));
    let target = outcome(&c, &b);
    assert!(target.override_grade.is_none());
    assert!(target.feedback.is_empty() && target.override_comment.is_empty());
    assert!(target.override_violation.is_empty() && target.review_confirmation.is_empty());
    assert!(target.manual_review() && target.journal_grade().is_none());
    fs::remove_dir_all(&c.data_dir).unwrap();
}

#[test]
fn old_draft_requires_confirmation_but_the_teacher_grade_survives_reload() {
    let record =
        parse(r#"{"status":"done","grade":4,"llm":{"grade":4,"summary":"Проверено"}}"#).unwrap();
    let mut old = Outcome::from_json(&record);
    assert_eq!(old.final_grade(), Some(4.));
    assert!(old.manual_review() && old.journal_grade().is_none());
    old.override_grade = Some(4.5);
    old.confirm_review();
    assert_eq!(
        Outcome::from_json(&old.to_json("w", "test")).journal_grade(),
        Some(4.5)
    );
}

#[test]
fn ai_decision_undo_and_checkpoint_never_insert_an_unconfirmed_grade() {
    use super::super::recovery;
    let c = fixture("ai-pending");
    c.settings.lock().unwrap().set("journal_auto", true);
    let id = add(
        &c,
        "Лесовиков.txt",
        "Контрольный результат. Пример в тексте ответа.",
        true,
    );
    let m = McpClient::new(c.clone(), "тест");
    m.call(
        "submit_grade",
        answer()
            .with("work_id", &id)
            .with("ai_detected", true)
            .with("ai_confidence", 1)
            .with("ai_evidence", vec!["Контрольный результат".to_owned()]),
    )
    .unwrap();
    assert!(outcome(&c, &id).manual_review());
    {
        let mut ws = c.ws.lock().unwrap();
        recovery::record(&c, &mut ws, &id);
        ws.paused.clear();
        ws.checkpoint.completed.insert(id.clone());
    }
    api(&c, "finish_checkpoint", Json::obj());
    assert!(c.journal.lock().unwrap().entries.is_empty());
    let action = |choice: &str| {
        api(
            &c,
            "ai_decide",
            Json::obj().with("id", &id).with("decision", choice),
        )
    };
    c.settings.lock().unwrap().set("journal_auto", false);
    action("keep");
    assert_eq!(outcome(&c, &id).journal_grade(), Some(5.));
    c.settings.lock().unwrap().set("journal_auto", true);
    assert_eq!(action("").get("journal_added").as_f64(), Some(0.));
    assert!(outcome(&c, &id).manual_review());
    assert!(c.journal.lock().unwrap().entries.is_empty());
    c.attach_second_opinion(&id, &answer().with("grade", 3), "второй проверяющий");
    assert_eq!(action("keep").get("journal_added").as_f64(), Some(0.));
    assert!(outcome(&c, &id).manual_review());
    assert!(c.journal.lock().unwrap().entries.is_empty());
    fs::remove_dir_all(&c.data_dir).unwrap();
}

#[test]
fn response_schema_validates_before_coercion_and_reports_only_field_paths() {
    use super::super::llm::{grade_schema, grade_schema_error};
    let schema = grade_schema();
    let base = answer()
        .with("variant", "")
        .with("rubric", Vec::<Json>::new());
    assert_eq!(grade_schema_error(&base, &schema, true), None);
    assert_eq!(
        grade_schema_error(&answer(), &schema, true).as_deref(),
        Some("$.variant")
    );
    let crit = Json::obj()
        .with("name", "Полнота")
        .with("points", 1)
        .with("quote", "")
        .with("comment", "");
    assert_eq!(
        grade_schema_error(
            &base.clone().with("rubric", vec![crit.clone()]),
            &schema,
            true
        ),
        None
    );
    assert_eq!(
        grade_schema_error(
            &base
                .clone()
                .with("rubric", vec![crit.clone().with("confidence", Json::Null)]),
            &schema,
            true
        ),
        None
    );
    for value in [Json::from("0.8"), Json::from(true), Json::from(1.1)] {
        let bad = base
            .clone()
            .with("rubric", vec![crit.clone().with("confidence", value)]);
        assert_eq!(
            grade_schema_error(&bad, &schema, true).as_deref(),
            Some("$.rubric[0].confidence")
        );
        let prepared = evidence::prepare("", &bad, false);
        assert!(prepared
            .get("response_issue")
            .as_str()
            .unwrap()
            .contains("$.rubric[0].confidence"));
        assert!(prepared.get("rubric").idx(0).get("confidence").is_null());
    }
    let bad = base.clone().with(
        "tasks",
        vec![Json::obj()
            .with("n", "1")
            .with("status", "неизвестно")
            .with("comment", "")],
    );
    assert_eq!(
        grade_schema_error(&bad, &schema, true).as_deref(),
        Some("$.tasks[0].status")
    );
    assert!(
        evidence::prepare("", &base.with("_structured_mismatch", true), false)
            .get("response_issue")
            .as_str()
            .is_some()
    );
}

#[test]
fn comparing_later_identical_submission_keeps_the_teachers_confirmed_decision() {
    let c = fixture("confirmed-compare");
    let a = add(&c, "Первая.txt", "Исходное короткое пояснение.", true);
    let m = McpClient::new(c.clone(), "тест");
    m.call("submit_grade", answer().with("work_id", &a))
        .unwrap();
    api(
        &c,
        "set_override",
        Json::obj()
            .with("id", &a)
            .with("grade", 4.5)
            .with("confirm_grade", true)
            .with("comment", "Оценка подтверждена преподавателем."),
    );
    let before = outcome(&c, &a);
    assert_eq!(before.journal_grade(), Some(4.5));
    let b = add(&c, "Вторая.txt", "Исходное короткое пояснение.", true);
    let pair = api(&c, "compare_works", Json::obj().with("a", &a).with("b", b));
    assert!(pair.get("exact").bool_or(false) && pair.get("score").is_null());
    let signal = m
        .call("check_plagiarism", Json::obj().with("work_id", &a))
        .unwrap();
    assert_eq!(
        signal.get("matches").idx(0).get("basis").as_str(),
        Some("identical_files")
    );
    c.compute_plagiarism();
    let after = outcome(&c, &a);
    assert_eq!(after.journal_grade(), Some(4.5));
    assert_eq!(before.review_confirmation, after.review_confirmation);
    assert_eq!(before.review, after.review);
    assert_eq!(before.plag, after.plag);
    assert_eq!(before.override_comment, after.override_comment);
    fs::remove_dir_all(&c.data_dir).unwrap();
}
