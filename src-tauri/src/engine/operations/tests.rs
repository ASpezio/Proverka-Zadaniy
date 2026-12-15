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

// Проверяем тот же диспетчер, которым пользуются Tauri и браузерный стенд.
fn batch_decisions(c: &Arc<Core>, d: &Fixture, pair: bool) -> Vec<String> {
    let mut request = intake(c, d);
    let params = request.get_mut("params").unwrap();
    let Json::Arr(rows) = params.get_mut("rows").unwrap() else {
        panic!()
    };
    for row in rows {
        row.set("student", "Бирюзов Тихон");
        if pair {
            row.set("partner", "Песочная Зоя");
            row.set("confirmed", true);
        }
    }
    let ids = call(c, "operation_apply", &request)
        .unwrap()
        .get("added_ids")
        .str_list();
    for (i, id) in ids.iter().enumerate() {
        call(
            c,
            "set_override",
            &Json::obj().with("id", id).with("grade", (i + 3) as i32),
        )
        .unwrap();
    }
    ids
}

#[test]
fn submission_batch_filters_actual_ids_and_preserves_distinct_free_grades() {
    let d = Fixture::new("batch-ids");
    let c = d.open();
    let old = d.write("Старая.txt", "Ранее импортированная работа");
    let st = call(
        &c,
        "add_paths",
        &Json::obj()
            .with("paths", vec![old])
            .with("group", "Т-1")
            .with("semester", "Семестр 2")
            .with("free_check", true),
    )
    .unwrap();
    let old_id = st.get("added_ids").idx(0).str_or("");
    call(
        &c,
        "set_override",
        &Json::obj().with("id", &old_id).with("grade", 5),
    )
    .unwrap();
    d.write("works/А.txt", "Первое самостоятельное решение");
    d.write("works/Б.txt", "Второе самостоятельное решение");
    let ids = batch_decisions(&c, &d, false);
    assert_eq!(ids.len(), 2);
    let scope = format!("__batch:{}", ids.join(","));
    let preview = call(&c, "report_preview", &Json::obj().with("set", &scope)).unwrap();
    assert_eq!(preview.get("rows").as_arr().len(), 2);
    assert!(preview
        .get("rows")
        .as_arr()
        .iter()
        .all(|w| ids.contains(&w.get("id").str_or(""))));
    let params = Json::obj()
        .with("only_set", scope)
        .with("choices", Json::obj());
    let conflict = call(&c, "journal_add", &params)
        .unwrap()
        .get("conflict")
        .clone();
    assert_ne!(conflict.get("old_grade"), conflict.get("new_grade"));
    assert!(
        c.journal.lock().unwrap().entries.is_empty(),
        "отмена диалога не меняет ни одной ячейки"
    );
    let choices = Json::obj().with(&conflict.get("key").str_or(""), "new");
    let r = call(&c, "journal_add", &params.with("choices", choices)).unwrap();
    assert_eq!(r.get("added").i64_or(-1), 2);
    let before = c.journal.lock().unwrap().document();
    let cells = before.get("entries").as_arr();
    assert_eq!(cells.len(), 2);
    assert_ne!(cells[0].get("code"), cells[1].get("code"));
    assert_ne!(
        cells[0].get("origin").get("submission_id"),
        cells[1].get("origin").get("submission_id")
    );
    assert_eq!(
        cells[0].get("origin").get("student_id"),
        cells[1].get("origin").get("student_id")
    );
    assert!(cells
        .iter()
        .all(|e| e.get("origin").get("semester").str_or("") == "Семестр 2"));
    drop(c);
    let c = d.open();
    let ids: Vec<_> =
        c.ws.lock()
            .unwrap()
            .works
            .iter()
            .filter(|w| w.student == "Бирюзов Тихон")
            .map(|w| w.id.clone())
            .collect();
    let repeat = Json::obj()
        .with("only_set", format!("__batch:{}", ids.join(",")))
        .with("choices", Json::obj());
    let result = call(&c, "journal_add", &repeat).unwrap();
    assert!(result.get("conflict").is_null());
    assert_eq!(before, c.journal.lock().unwrap().document());
}

#[test]
fn submission_retake_and_replace_keep_a_single_current_grade_after_replay() {
    for (action, attempt) in [("retake", 2), ("replace", 1)] {
        let d = Fixture::new(action);
        let c = d.open();
        d.write("works/А.txt", "Исходная работа");
        d.write("works/Б.txt", "Исправленная работа");
        batch_decisions(&c, &d, false);
        let params = Json::obj().with("choices", Json::obj());
        let conflict = call(&c, "journal_add", &params)
            .unwrap()
            .get("conflict")
            .clone();
        let key = conflict.get("key").str_or("");
        let saved = call(
            &c,
            "journal_add",
            &Json::obj().with("choices", Json::obj().with(&key, action)),
        )
        .unwrap();
        assert_eq!(saved.get("added").i64_or(-1), 1);
        let before = c.journal.lock().unwrap().document();
        let cell = before.get("entries").idx(0);
        assert_eq!(cell.get("grade"), conflict.get("new_grade"));
        assert_eq!(cell.get("origin").get("attempt").i64_or(-1), attempt);
        assert_eq!(
            cell.get("origin").get("history").idx(0).get("grade"),
            conflict.get("old_grade")
        );
        drop(c);
        let c = d.open();
        assert!(call(&c, "journal_add", &params)
            .unwrap()
            .get("conflict")
            .is_null());
        assert_eq!(before, c.journal.lock().unwrap().document());
    }
}

#[test]
fn submission_legacy_manual_and_changed_source_never_silently_replace_a_grade() {
    let d = Fixture::new("legacy-grades");
    let c = d.open();
    // В старой ячейке нет ID, даже совпадающее имя файла не доказывает тождество.
    let code = format!("{} · Семестр 2", core::FREE_LABEL);
    let p = Json::obj()
        .with("group", "Т-1")
        .with("student", "Бирюзов Тихон")
        .with("code", &code);
    call(
        &c,
        "journal_set",
        &p.clone().with("grade", 5).with("comment", "Сохранить"),
    )
    .unwrap();
    let path = d.write("works/А.txt", "Версия 1");
    let ids = batch_decisions(&c, &d, false);
    call(&c, "journal_add", &Json::obj()).unwrap();
    let original = c.journal.lock().unwrap().document();
    assert_eq!(original.get("entries").as_arr().len(), 2);
    assert_eq!(
        original.get("entries").idx(0).get("comment").str_or(""),
        "Сохранить"
    );
    call(
        &c,
        "remove",
        &Json::obj().with("kind", "works").with("id", &ids[0]),
    )
    .unwrap();
    fs::write(&path, "Версия 2").unwrap();
    batch_decisions(&c, &d, false);
    let dialog = Json::obj().with("choices", Json::obj());
    let old_key = call(&c, "journal_add", &dialog)
        .unwrap()
        .get("conflict")
        .get("key")
        .str_or("");
    call(&c, "journal_set", &p.with("grade", 4)).unwrap();
    let stale = call(
        &c,
        "journal_add",
        &Json::obj().with("choices", Json::obj().with(&old_key, "replace")),
    )
    .unwrap();
    assert_eq!(stale.get("conflict").get("old_grade").i64_or(0), 4);
    call(&c, "journal_add", &Json::obj()).unwrap();
    assert_eq!(c.journal.lock().unwrap().entries.len(), 3);
}

#[test]
fn submission_mentions_do_not_add_authors_and_approved_pair_follows_profile_merge() {
    for pair in [false, true] {
        let d = Fixture::new(if pair {
            "confirmed-pair"
        } else {
            "mention-only"
        });
        let c = d.open();
        let group = "Т-1";
        let names = vec!["Бирюзов Тихон".to_owned(), "Песочная Зоя".to_owned()];
        call(
            &c,
            "journal_roster",
            &Json::obj()
                .with("group", group)
                .with("names", names.clone()),
        )
        .unwrap();
        d.write(
            "works/Бирюзов.txt",
            "Пример, который составила Песочная Зоя.\nТекст решения.",
        );
        let plan = intake(&c, &d);
        let row = plan.get("params").get("rows").idx(0);
        assert_eq!(row.get("student").str_or(""), names[0]);
        assert!(row.get("warnings").to_string().contains(&names[1]));
        if pair {
            let mut forged = plan.clone();
            if let Some(Json::Arr(rows)) = forged.get_mut("params").unwrap().get_mut("rows") {
                rows[0].set("partner", &names[1]);
            }
            assert!(call(&c, "operation_apply", &forged).is_err());
        }
        let ids = batch_decisions(&c, &d, pair);
        let packet = |c: &Arc<Core>, ids: Vec<String>| {
            call(c, "feedback_packet", &Json::obj().with("ids", ids))
                .unwrap()
                .get("recipients")
                .clone()
        };
        let expected = if pair { 2 } else { 1 };
        assert_eq!(packet(&c, ids).as_arr().len(), expected);
        call(&c, "journal_add", &Json::obj()).unwrap();
        assert_eq!(c.journal.lock().unwrap().entries.len(), expected);
        let rename = |from: &str, to: &str| {
            call(
                &c,
                "journal_student",
                &Json::obj()
                    .with("group", group)
                    .with("student", from)
                    .with("to", to)
                    .with("action", "rename"),
            )
            .unwrap();
        };
        rename(&names[0], "Кедров Тихон");
        if pair {
            rename(&names[1], "Кедров Тихон");
        }
        call(
            &c,
            "journal_student",
            &Json::obj()
                .with("group", group)
                .with("student", "Кедров Тихон")
                .with("action", "aliases")
                .with("aliases", Json::arr()),
        )
        .unwrap();
        drop(c);
        let c = d.open();
        let id = c.ws.lock().unwrap().works[0].id.clone();
        let packets = packet(&c, vec![id]);
        assert_eq!(packets.as_arr().len(), 1);
        assert_eq!(packets.idx(0).get("name").str_or(""), "Кедров Тихон");
        call(&c, "journal_add", &Json::obj()).unwrap();
        let j = c.journal.lock().unwrap();
        assert_eq!(j.entries.len(), 1);
        assert_eq!(j.entries[0].student, "Кедров Тихон");
    }
}

fn grade_bundle(c: &Arc<Core>, main: &str, extra: &str) -> (String, String) {
    let params = Json::obj()
        .with("group", "Тест")
        .with("free_check", true)
        .with("paths", vec![main.to_owned(), extra.to_owned()]);
    call(c, "add_paths", &params).unwrap();
    let ids = {
        let ws = c.ws.lock().unwrap();
        [main, extra].map(|p| ws.works.iter().find(|w| w.path == p).unwrap().id.clone())
    };
    call(c, "merge_works", &Json::obj().with("ids", ids.to_vec())).unwrap();
    call(
        c,
        "set_override",
        &Json::obj().with("id", &ids[0]).with("grade", 4),
    )
    .unwrap();
    call(c, "journal_add", &Json::obj()).unwrap();
    let ws = c.ws.lock().unwrap();
    (
        ids[0].clone(),
        ws.works
            .iter()
            .find(|w| w.id == ids[0])
            .unwrap()
            .submission_id
            .clone(),
    )
}

#[test]
fn revision_same_size_attachment_restart_and_teacher_cell() {
    let d = Fixture::new("revision-restore");
    let main = d.write("works/Рассказ.txt", "Текст основной работы");
    let extra = d.write("works/Расчёт.txt", "Итого: 123");
    let c = d.open();
    let (id, submission) = grade_bundle(&c, &main, &extra);
    let params = Json::obj().with("ids", vec![id.clone()]);
    let packet = call(&c, "feedback_packet", &params).unwrap();
    let token = packet.get("recipients").idx(0).get("token").clone();
    let request = params
        .with("token", token)
        .with("verified", true)
        .with("dir", d.0.to_string_lossy().to_string())
        .with("pdf", api::b64(b"%PDF-1.7\n%%EOF"));
    let file_time = fs::metadata(&extra).unwrap().modified().unwrap();
    fs::write(&extra, "Итого: 321").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&extra)
        .unwrap()
        .set_modified(file_time)
        .unwrap();
    assert!(call(&c, "feedback_pdf", &request).is_err());
    let card = call(&c, "work", &Json::obj().with("id", &id)).unwrap();
    assert!(card.get("stale_grade").bool_or(false));
    assert!(card.get("text").str_or("").contains("321"));
    assert_eq!(card.get("prior_grades").idx(0).as_f64(), Some(4.0));
    {
        let j = c.journal.lock().unwrap();
        assert_eq!(j.entries.len(), 1);
        assert!(j.entries[0].stale_grade());
        assert_eq!(j.entries[0].origin.as_ref().unwrap().history.len(), 1);
    }
    call(
        &c,
        "set_override",
        &Json::obj().with("id", &id).with("grade", 5),
    )
    .unwrap();
    call(&c, "journal_add", &Json::obj()).unwrap();
    {
        let j = c.journal.lock().unwrap();
        assert_eq!(j.entries.len(), 1);
        assert_eq!(j.entries[0].grade, Some(5.0));
        assert_eq!(j.entries[0].origin.as_ref().unwrap().history.len(), 1);
    }
    drop(c);
    // Меняются байты без смены имени, размера или даты, пока приложение закрыто.
    fs::write(&extra, "Итого: 231").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&extra)
        .unwrap()
        .set_modified(file_time)
        .unwrap();
    let c = d.open();
    let id = {
        let ws = c.ws.lock().unwrap();
        let w = &ws.works[0];
        assert_eq!(w.submission_id, submission);
        assert_eq!(w.sources, vec![extra.clone()]);
        assert!(w.visible.contains("231"));
        assert_eq!(w.past_grades.len(), 2);
        assert_eq!(ws.outcomes[&w.id].final_grade(), None);
        w.id.clone()
    };
    let cell = {
        let j = c.journal.lock().unwrap();
        let e = &j.entries[0];
        assert!(e.stale_grade());
        assert_eq!(e.origin.as_ref().unwrap().history.len(), 2);
        Json::obj()
            .with("group", &e.group)
            .with("student", &e.student)
            .with("code", &e.code)
    };
    call(&c, "journal_set", &cell.with("grade", 3)).unwrap();
    fs::write(&main, "Заменено основное содержимое").unwrap();
    call(&c, "work", &Json::obj().with("id", &id)).unwrap();
    assert_eq!(c.journal.lock().unwrap().entries[0].grade, Some(3.0));
}

#[test]
fn revision_edit_excel_attachment_then_primary_and_restore_in_app() {
    let d = Fixture::new("revision-edit");
    let main = d.write("works/Программа.py", "print(12)");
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
    let extra = d.write("works/Смета.xlsx", book.finish());
    let c = d.open();
    let (id, submission) = grade_bundle(&c, &main, &extra);
    let req = Json::obj().with("id", &id);
    let token = call(&c, "work", &req).unwrap().get("review_token").clone();
    let x = Json::obj().with("path", &extra);
    assert!(call(&c, "doc_view", &x).unwrap().get("work").bool_or(false));
    let edits = json::parse(r#"[{"sheet":0,"cells":{"A1":"=2+5"}}]"#).unwrap();
    let saved = call(&c, "doc_save", &x.with("edits", edits)).unwrap();
    assert_eq!(saved.get("refreshed").i64_or(-1), 1);
    let card = call(&c, "work", &req).unwrap();
    assert!(card.get("stale_grade").bool_or(false));
    assert!(card.get("outcome").get("final_grade").is_null());
    assert!(call(
        &c,
        "set_override",
        &req.clone().with("grade", 4).with("review_token", token)
    )
    .is_err());
    {
        let ws = c.ws.lock().unwrap();
        let w = &ws.works[0];
        assert_eq!(w.sources, vec![extra.clone()]);
        assert_eq!(w.xlsx.len(), 1);
        assert_eq!(w.submission_id, submission);
        assert!(
            w.visible.contains("print(12)") && w.visible.contains("2+5"),
            "{}",
            w.visible
        );
        w.require_current().unwrap();
    }
    call(&c, "set_override", &req.clone().with("grade", 5)).unwrap();
    call(&c, "journal_add", &Json::obj()).unwrap();
    let main_edit = Json::obj()
        .with("path", &main)
        .with("edits", vec![Json::obj().with("text", "print(34)")]);
    let copy = d.0.join("Копия.py").to_string_lossy().to_string();
    call(&c, "doc_save", &main_edit.clone().with("out", copy)).unwrap();
    assert_eq!(c.journal.lock().unwrap().entries[0].grade, Some(5.0));
    let save_main = call(&c, "doc_save", &main_edit).unwrap();
    assert!(c.journal.lock().unwrap().entries[0].stale_grade());
    let current = call(&c, "work", &req).unwrap();
    assert!(current.get("text").str_or("").contains("print(34)"));
    call(&c, "doc_restore", &save_main).unwrap();
    call(&c, "doc_restore", &saved).unwrap();
    let restored = call(&c, "work", &req).unwrap();
    assert!(restored.get("text").str_or("").contains("print(12)"));
    assert!(restored.get("text").str_or("").contains("1+2"));
    assert_eq!(restored.get("prior_grades").as_arr().len(), 2);
    assert!(restored.get("outcome").get("final_grade").is_null());
}

#[test]
fn revision_missing_file_preserves_links_and_portable_copy_does_not_invalidate() {
    let _vault = super::super::vault::TEST_VAULT_ROTATION
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let d = Fixture::new("revision-portable");
    let main = d.write("works/Основной.txt", "Сводка и пояснения");
    let extra = d.write("works/Вложение.txt", "Подробности решения");
    let c = d.open();
    let (_, submission) = grade_bundle(&c, &main, &extra);
    let parts = Json::obj()
        .with("files", true)
        .with("encrypt", false)
        .with("session", true)
        .with("journal", true);
    let pack = Json::obj().with("parts", parts).with(
        "path",
        d.0.join("Копия.proverka").to_string_lossy().to_string(),
    );
    call(&c, "export_all", &pack).unwrap();
    drop(c);
    let hidden = d.0.join("Скрытый.txt");
    fs::rename(&extra, &hidden).unwrap();
    let c = d.open();
    let id = {
        let ws = c.ws.lock().unwrap();
        let w = &ws.works[0];
        assert!(!w.unavailable.is_empty());
        assert_eq!(w.sources, vec![extra.clone()]);
        assert_eq!(ws.outcomes[&w.id].final_grade(), Some(4.0));
        w.id.clone()
    };
    assert!(call(
        &c,
        "feedback_packet",
        &Json::obj().with("ids", vec![id.clone()])
    )
    .is_err());
    fs::rename(&hidden, &extra).unwrap();
    let card = call(&c, "work", &Json::obj().with("id", &id)).unwrap();
    assert!(!card.get("source_unavailable").bool_or(true));
    assert_eq!(card.get("outcome").get("final_grade").as_f64(), Some(4.0));
    let target = Fixture::new("revision-target");
    let restored = target.open();
    call(&restored, "import_all", &pack).unwrap();
    let ws = restored.ws.lock().unwrap();
    let w = &ws.works[0];
    assert_ne!(w.path, main);
    assert_ne!(w.sources, vec![extra]);
    assert_eq!(w.submission_id, submission);
    w.require_current().unwrap();
    assert_eq!(ws.outcomes[&w.id].final_grade(), Some(4.0));
    assert_eq!(restored.journal.lock().unwrap().entries[0].grade, Some(4.0));

    let managed = w.path.clone();
    let source = w.sources[0].clone();
    drop(ws);
    drop(restored);
    // Даже при недоступном главном файле из папки импортированной копии
    // не потерять строку сдачи и не записать все вложения как «лишние».
    let hold = target.0.join("временно.txt");
    fs::rename(&managed, &hold).unwrap();
    let restored = target.open();
    restored.cleanup_moodle();
    restored.try_save_session().unwrap();
    {
        let ws = restored.ws.lock().unwrap();
        let w = &ws.works[0];
        assert_eq!(w.path, managed);
        assert_eq!(w.sources, vec![source.clone()]);
        assert!(Path::new(&source).is_file() && !w.unavailable.is_empty());
    }
    drop(restored);
    fs::rename(&hold, &managed).unwrap();
    fs::write(&managed, "Другой текст").unwrap();
    let restored = target.open();
    assert!(restored.journal.lock().unwrap().entries[0].stale_grade());
}

#[test]
fn same_term_assignment_change_is_scoped_confirmed_and_reversible() {
    let d = Fixture::new("change-assignment");
    let c = d.open();
    let task = d.write("ПР1.txt", "Рассчитайте периметр.");
    let other = d.write("ПР2.txt", "Решите уравнение.");
    let file = d.write("works/ПР1 Лесовиков.txt", "Ответ: пять.");
    let alt = d.write("works/ПР2 Кедров.txt", "Ответ: шесть.");
    let add = Json::obj().with("kind", "tasks").with("paths", vec![task, other]);
    call(&c, "add_paths", &add).unwrap();
    let added = call(&c, "add_paths", &Json::obj().with("paths", vec![file, alt])).unwrap();
    let id = |code: &str| added.get("works").as_arr().iter()
        .find(|w| w.get("assignment").as_str() == Some(code)).unwrap().get("id").str_or("");
    let a = id("ПР1");
    let b = id("ПР2");
    let save = |id: &str, grade: i32| {
        call(&c, "set_override", &Json::obj().with("id", id).with("grade", grade)).unwrap();
    };
    save(&a, 5);
    save(&b, 4);
    let same = Json::obj().with("id", &a).with("code", "ПР1");
    call(&c, "set_work_assignment", &same).unwrap();
    assert_eq!(c.journal_add_scoped("", "ПР1").unwrap(), 1);
    let params = Json::obj().with("ids", vec![a.clone(), b.clone()]).with("code", "ПР2");
    assert!(call(&c, "set_work_assignment", &params).is_err());
    let ask = params.clone().with("confirm_if_needed", true);
    assert_eq!(call(&c, "set_work_assignment", &ask).unwrap().get("needs_reset").as_f64(), Some(1.));
    let before = snapshot(&c).unwrap();
    let request = prepared(&c, "set_work_assignment", &params.with("reset_results", true));
    assert_eq!(before, snapshot(&c).unwrap());
    let result = call(&c, "operation_apply", &request).unwrap();
    let rows = result.get("works").as_arr();
    let row = |id: &str| rows.iter().find(|w| w.get("id").as_str() == Some(id)).unwrap();
    assert_eq!(row(&a).get("prior_grades").idx(0).as_f64(), Some(5.));
    assert!(row(&a).get("outcome").get("final_grade").is_null());
    assert_eq!(row(&b).get("outcome").get("final_grade").as_f64(), Some(4.));
    assert_eq!(c.journal.lock().unwrap().entries[0].grade, Some(5.));
    drop(c);
    let c = d.open();
    let restored = restore(&c, &result).unwrap();
    assert!(restored.get("works").as_arr().iter().any(|w|
        w.get("assignment").as_str() == Some("ПР1") && w.get("outcome").get("final_grade").as_f64() == Some(5.)));
    call(&c, "remove", &Json::obj().with("kind", "set").with("id", "ПР1")).unwrap();
    assert_eq!(c.journal_add_scoped("", "ПР2").unwrap(), 1);
    assert_eq!(c.journal.lock().unwrap().entries.len(), 2);
    let undone = call(&c, "undo", &Json::obj()).unwrap();
    assert!(undone.get("works").as_arr().iter().any(|w|
        w.get("assignment").as_str() == Some("ПР1") && w.get("outcome").get("final_grade").as_f64() == Some(5.)));
}

#[test]
fn auto_without_sets_is_not_free_check_even_with_empty_note() {
    let d = Fixture::new("empty-note");
    let c = d.open();
    let path = d.write("works/Лесовиков.txt", "Ответ: пять.");
    let state = call(&c, "add_paths", &Json::obj().with("paths", vec![path])).unwrap();
    let work = Json::obj().with("id", state.get("added_ids").idx(0).clone());
    call(&c, "set_override", &work.clone().with("grade", 5)).unwrap();
    let free = work.clone().with("free_check", true);
    assert!(call(&c, "set_work_assignment", &free).is_err());
    let changed = call(&c, "set_work_assignment", &free.clone().with("reset_results", true)).unwrap();
    let row = changed.get("works").idx(0);
    assert_eq!(row.get("free_note").as_str(), Some(""));
    assert_eq!(row.get("prior_grades").idx(0).as_f64(), Some(5.));
    assert!(row.get("outcome").get("final_grade").is_null());
    let token = call(&c, "work", &work).unwrap().get("review_token").clone();
    call(&c, "set_work_assignment", &free.clone().with("free_note", "Формат")).unwrap();
    assert!(call(&c, "set_override", &work.clone().with("review_token", token).with("grade", 4)).is_err());
    call(&c, "set_override", &work.clone().with("grade", 3)).unwrap();
    call(&c, "set_work_assignment", &free.with("free_note", " Формат ")).unwrap();
    assert!(call(&c, "set_work_assignment", &work.with("code", "")).is_err());
}

#[test]
fn moving_between_groups_with_different_auto_tasks_never_duplicates_a_mark() {
    let d = Fixture::new("move-auto");
    let c = d.open();
    for (group, code) in [("Т-1", "ПР1"), ("Т-2", "ПР2")] {
        let task = d.write(&format!("{code}.txt"), format!("Условия задания {code}"));
        let add = Json::obj().with("kind", "tasks").with("paths", vec![task]).with("scope", group);
        call(&c, "add_paths", &add).unwrap();
    }
    let file = d.write("works/ПР1 Лесовиков.txt", "Решение задания 1.");
    let input = Json::obj().with("group", "Т-1").with("paths", vec![file]);
    let state = call(&c, "add_paths", &input).unwrap();
    let ids = state.get("added_ids").str_list();
    call(&c, "set_override", &Json::obj().with("id", &ids[0]).with("grade", 5)).unwrap();
    assert_eq!(c.journal_add_scoped("", "").unwrap(), 1);
    let params = Json::obj().with("ids", ids).with("group", "Т-2");
    assert!(call(&c, "set_work_group", &params).is_err());
    let request = prepared(&c, "set_work_group", &params.with("reset_results", true));
    let moved = call(&c, "operation_apply", &request).unwrap();
    assert_eq!(moved.get("works").idx(0).get("assignment").as_str(), Some("ПР2"));
    assert_eq!(moved.get("works").idx(0).get("group").as_str(), Some("Т-2"));
    assert_eq!(c.journal_add_scoped("Т-2", "").unwrap(), 0);
    {
        let journal = c.journal.lock().unwrap();
        assert_eq!(journal.entries.len(), 1);
        assert_eq!(journal.entries[0].group, "Т-1");
        assert_eq!(journal.entries[0].code, "ПР1");
    }
    let restored = restore(&c, &moved).unwrap();
    assert_eq!(restored.get("works").idx(0).get("outcome").get("final_grade").as_f64(), Some(5.));
}
