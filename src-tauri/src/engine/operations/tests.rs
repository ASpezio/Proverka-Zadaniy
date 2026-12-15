use super::super::{core::Outcome, http::StdHttp, zip::ZipWriter};
use super::*;

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "pv-ops-{name}-{}-{}",
            std::process::id(),
            core::now_s()
        ));
        fs::create_dir_all(path.join("works")).unwrap();
        Self(path)
    }
    fn open(&self) -> Arc<Core> {
        Core::new(self.0.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}))
    }
    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> String {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path.to_string_lossy().into_owned()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn call(c: &Arc<Core>, method: &str, p: &Json) -> Result<Json, String> {
    json::parse(&api::dispatch(c, method, &p.to_string())?)
}
fn prepared(c: &Arc<Core>, method: &str, params: &Json) -> Json {
    let payload = Json::obj()
        .with("target", method)
        .with("params", params.clone());
    let data = call(c, "operation_preview", &payload).unwrap();
    payload.with("revision", data.get("revision").clone())
}
fn intake(c: &Arc<Core>, d: &Fixture) -> Json {
    let params = Json::obj()
        .with("group", "Т-1")
        .with("semester", "Семестр 2")
        .with(
            "paths",
            vec![d.0.join("works").to_string_lossy().into_owned()],
        );
    let plan = call(c, "intake_plan", &params).unwrap();
    Json::obj()
        .with("target", "import_planned")
        .with("params", params.with("rows", plan.get("rows").clone()))
        .with("revision", plan.get("revision").clone())
}
fn restore(c: &Arc<Core>, result: &Json) -> Result<Json, String> {
    call(
        c,
        "operation_restore",
        &Json::obj().with("id", result.get("operation_id").clone()),
    )
}

#[test]
fn folder_dry_then_word_excel_access_one_work_one_mark() {
    let d = Fixture::new("mixed");
    let c = d.open();
    let task = d.write(
        "ПР3.txt",
        "Вариант 1\nПостройте таблицу с расчётом и сдайте отчёт.",
    );
    call(
        &c,
        "add_paths",
        &Json::obj()
            .with("kind", "tasks")
            .with("paths", vec![task])
            .with("semester", "Семестр 2"),
    )
    .unwrap();
    call(
        &c,
        "journal_roster",
        &Json::obj().with("group", "Т-1").with(
            "names",
            vec!["Лесовиков Тихон".to_string(), "Медовая Яна".to_string()],
        ),
    )
    .unwrap();
    let mut doc = ZipWriter::new();
    doc.add_str("word/document.xml","<w:document><w:body><w:p><w:r><w:t>Описание вычисления</w:t></w:r></w:p></w:body></w:document>");
    d.write("works/Лесовиков ПР3 Отчёт.docx", doc.finish());
    let mut book = ZipWriter::new();
    book.add_str(
        "xl/workbook.xml",
        r#"<workbook><sheets><sheet name="Смета" r:id="s"/></sheets></workbook>"#,
    );
    book.add_str(
        "xl/_rels/workbook.xml.rels",
        r#"<Relationships><Relationship Id="s" Target="worksheets/sheet1.xml"/></Relationships>"#,
    );
    book.add_str("xl/worksheets/sheet1.xml",r#"<worksheet><sheetData><row r="1"><c r="A1"><f>1+2</f><v>3</v></c></row></sheetData></worksheet>"#);
    d.write("works/Лесовиков ПР3 Смета.xlsx", book.finish());
    d.write("works/Лесовиков ПР3 База.accdb", b"Mock database: inert");
    d.write("works/ведомость.xlsx", b"not a student");
    let prior = fs::read(d.0.join("session.json")).unwrap();
    let p = intake(&c, &d);
    let rows = p.get("params").get("rows").as_arr();
    assert_eq!(rows.len(), 3);
    assert!(
        rows.iter()
            .all(|r| r.get("student").as_str() == Some("Лесовиков Тихон")
                && r.get("warnings").as_arr().is_empty()
                && r.get("code").str_or("").starts_with("ПР3")),
        "{rows:?}"
    );
    assert!(rows
        .iter()
        .all(|r| r.get("bundle") == rows[0].get("bundle")));
    assert!(c.ws.lock().unwrap().works.is_empty());
    assert_eq!(fs::read(d.0.join("session.json")).unwrap(), prior);
    assert!(entries(&c).is_empty());
    let applied = call(&c, "operation_apply", &p).unwrap();
    assert_eq!(applied.get("added_ids").as_arr().len(), 1);
    let id = applied.get("added_ids").idx(0).clone();
    let detail = call(&c, "work", &Json::obj().with("id", id.clone())).unwrap();
    let text = detail.get("text").str_or("");
    assert!(
        text.contains("1+2")
            && text.contains("Описание вычисления")
            && text.contains("Microsoft Access"),
        "{text}"
    );
    assert_eq!(c.ws.lock().unwrap().works[0].xlsx.len(), 1);
    assert_eq!(detail.get("source_paths").as_arr().len(), 2);
    drop(c);
    let c = d.open();
    let state = call(&c, "state", &Json::obj()).unwrap();
    assert_eq!(state.get("works").as_arr().len(), 1);
    let w = state.get("works").idx(0);
    assert_eq!(w.get("sources").as_arr().len(), 2);
    assert!(w.get("confirmed_student").bool_or(false));
    assert!(call(&c, "operation_history", &Json::obj())
        .unwrap()
        .get("list")
        .idx(0)
        .get("can_restore")
        .bool_or(false));
    call(
        &c,
        "set_override",
        &Json::obj().with("id", w.get("id").clone()).with("grade", 4),
    )
    .unwrap();
    call(&c, "journal_add", &Json::obj()).unwrap();
    assert_eq!(c.journal.lock().unwrap().entries.len(), 1);
    assert!(restore(&c, &applied).unwrap_err().contains("другие правки"));
    assert_eq!(c.ws.lock().unwrap().works.len(), 1);
}

#[test]
fn stale_source_and_conflicting_semesters_are_rejected_as_a_whole() {
    let d = Fixture::new("stale");
    let c = d.open();
    d.write("works/Студент А.txt", "Первый файл");
    let b = d.write("works/Студент Б.txt", "Второй файл");
    let p = intake(&c, &d);
    let mut invalid = p.clone();
    if let Some(Json::Arr(rows)) = invalid.get_mut("params").unwrap().get_mut("rows") {
        rows[1].set("semester", "Семестр 1");
        for r in rows {
            r.set("student", "Лесовиков");
            r.set("bundle", 1);
        }
    }
    assert!(call(&c, "operation_apply", &invalid).is_err());
    fs::write(&b, "Изменено позже").unwrap();
    assert!(call(&c, "operation_apply", &p)
        .unwrap_err()
        .contains("изменились"));
    assert!(c.ws.lock().unwrap().works.is_empty());
    assert!(entries(&c).is_empty());
    let p = intake(&c, &d);
    let result = call(&c, "operation_apply", &p).unwrap();
    drop(c);
    let c = d.open();
    let original_theme = c.settings().get("theme").clone();
    let chosen = if original_theme.as_str() == Some("paper") {
        "dark"
    } else {
        "paper"
    };
    call(
        &c,
        "set_settings",
        &Json::obj().with("settings", Json::obj().with("theme", chosen)),
    )
    .unwrap();
    restore(&c, &result).unwrap();
    assert!(c.ws.lock().unwrap().works.is_empty());
    assert_eq!(c.settings().get("theme").as_str(), Some(chosen));
    assert!(Path::new(&b).is_file());
}

#[test]
fn journal_preview_persists_no_artifacts_and_restore_is_specific_and_guarded() {
    let d = Fixture::new("journal");
    let c = d.open();
    let rows = Json::obj().with("group", "Т-1").with(
        "names",
        vec!["Лесовиков Тихон".to_string(), "Медовая Яна".to_string()],
    );
    let before = snapshot(&c).unwrap();
    let p = prepared(&c, "journal_roster", &rows);
    assert_eq!(before, snapshot(&c).unwrap());
    let op = call(&c, "operation_apply", &p).unwrap();
    assert!(call(&c, "operation_apply", &p)
        .unwrap_err()
        .contains("изменились"));
    assert_eq!(c.journal.lock().unwrap().rosters["Т-1"].len(), 2);
    drop(c);
    let c = d.open();
    restore(&c, &op).unwrap();
    assert!(!c.journal.lock().unwrap().rosters.contains_key("Т-1"));
    let p = prepared(&c, "journal_roster", &rows);
    let op = call(&c, "operation_apply", &p).unwrap();
    call(
        &c,
        "journal_set",
        &Json::obj()
            .with("group", "Т-1")
            .with("student", "Лесовиков Тихон")
            .with("code", "ПР1")
            .with("grade", 5),
    )
    .unwrap();
    assert!(restore(&c, &op).is_err());
    assert_eq!(c.journal.lock().unwrap().entries.len(), 1);
    assert!(call(
        &c,
        "operation_restore",
        &Json::obj().with("id", "../session.json")
    )
    .is_err());
    assert!(call(
        &c,
        "operation_preview",
        &Json::obj().with("target", "clear")
    )
    .is_err());
}

#[test]
fn recalc_dry_run_then_guarded_undo_does_not_save_secrets() {
    let d = Fixture::new("recalc");
    let c = d.open();
    let path = d.write(
        "works/Студент.txt",
        "Пример развёрнутого ответа с расчётами.",
    );
    let state = call(
        &c,
        "add_paths",
        &Json::obj()
            .with("paths", vec![path])
            .with("free_check", true),
    )
    .unwrap();
    let id = state.get("added_ids").idx(0).str_or("");
    let half = c.settings().get("half_grades").bool_or(true);
    c.settings.lock().unwrap().set(
        "providers",
        Json::Arr(vec![Json::obj().with("key", "token-do-not-copy")]),
    );
    c.ws.lock().unwrap().outcomes.insert(
        id.clone(),
        Outcome {
            status: "done".into(),
            grade: Some(4.5),
            llm: Json::obj().with("grade", 4.5),
            ..Default::default()
        },
    );
    c.refinalize_all();
    c.try_save_session().unwrap();
    let initial = snapshot(&c).unwrap();
    let request = prepared(
        &c,
        "set_settings",
        &Json::obj().with("settings", Json::obj().with("half_grades", !half)),
    );
    assert_eq!(initial, snapshot(&c).unwrap());
    let op = call(&c, "operation_apply", &request).unwrap();
    assert_eq!(c.settings().get("half_grades").as_bool(), Some(!half));
    let copy = load(&entries(&c)[0]).unwrap().to_string();
    assert!(!copy.contains("token-do-not-copy") && !copy.contains("providers"));
    restore(&c, &op).unwrap();
    assert_eq!(c.settings().get("half_grades").as_bool(), Some(half));
}

#[test]
fn failed_merge_does_not_erase_the_original_submissions() {
    let d = Fixture::new("manual-bundle");
    let c = d.open();
    let a = d.write("works/Отчёт.txt", "Студент, отчёт");
    let b = d.write("works/Таблица.txt", "Сводные данные");
    let r = call(
        &c,
        "add_paths",
        &Json::obj()
            .with("kind", "works")
            .with("paths", vec![a, b.clone()])
            .with("free_check", true)
            .with("group", "Т-1"),
    )
    .unwrap();
    let ids = r.get("added_ids").str_list();
    assert_eq!(ids.len(), 2);
    let p = Json::obj().with("ids", ids.clone());
    let old = snapshot(&c).unwrap();
    assert!(call(
        &c,
        "merge_works",
        &Json::obj().with("ids", vec![ids[0].clone(), ids[0].clone()])
    )
    .is_err());
    fs::remove_file(&b).unwrap();
    assert!(call(&c, "merge_works", &p).is_err());
    assert_eq!(old, snapshot(&c).unwrap());
    fs::write(&b, "Сводные данные").unwrap();
    call(&c, "merge_works", &p).unwrap();
    let ws = c.ws.lock().unwrap();
    assert_eq!(ws.works.len(), 1);
    assert!(ws.works[0].visible.contains("Сводные данные"));
}

#[test]
fn moodle_grade_preview_checks_source_changes_and_restore_after_restart() {
    let d = Fixture::new("csv");
    let c = d.open();
    let csv="Идентификатор;Полное имя;Адрес электронной почты;Статус;Оценка;Максимальная оценка;Отзыв в виде комментария\nУчастник 1;Лесовиков Тихон;;Отправлено;85,00;100,00;<p>Хорошо</p>\n";
    let path = d.write("grades.csv", csv);
    let p = Json::obj().with("target", "moodle_import_grades").with(
        "params",
        Json::obj()
            .with("group", "Т-1")
            .with("code", "ПР2")
            .with("path", &path),
    );
    let plan = call(&c, "operation_preview", &p).unwrap();
    assert!(
        plan.get("lines")
            .str_list()
            .iter()
            .any(|s| s.contains("новых оценок — 1")),
        "{plan:?}"
    );
    let p = p.with("revision", plan.get("revision").clone());
    assert!(c.journal.lock().unwrap().entries.is_empty());
    fs::write(&path, csv.replace("85,00", "75,00")).unwrap();
    assert!(call(&c, "operation_apply", &p)
        .unwrap_err()
        .contains("изменились"));
    fs::write(&path, csv).unwrap();
    let op = call(&c, "operation_apply", &p).unwrap();
    assert_eq!(c.journal.lock().unwrap().entries.len(), 1);
    drop(c);
    let c = d.open();
    restore(&c, &op).unwrap();
    assert!(c.journal.lock().unwrap().entries.is_empty());
    assert!(Path::new(&path).is_file());
}
