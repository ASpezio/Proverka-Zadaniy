use super::*;
use crate::engine::{api, http::StdHttp};
use std::fs;
use std::sync::Arc;

fn open(dir: &Path) -> Arc<Core> {
    Core::new(dir.into(), Arc::new(StdHttp), Arc::new(|_, _| {}))
}

fn call(c: &Arc<Core>, name: &str, data: Json) -> Result<Json, String> {
    json::parse(&api::dispatch(c, name, &data.to_string())?)
}

#[cfg(not(feature = "checking-only"))]
fn switch(c: &Arc<Core>, name: &str) {
    call(
        c,
        "journal_storage_switch",
        Json::obj().with("target", name).with("confirmed", true),
    )
    .unwrap();
}

#[cfg(not(feature = "checking-only"))]
fn put(c: &Arc<Core>, group: &str, grade: usize) {
    call(
        c,
        "journal_set",
        Json::obj()
            .with("group", group)
            .with("student", "Учебный Пример")
            .with("code", "ПР 1")
            .with("grade", grade),
    )
    .unwrap();
}

#[cfg(not(feature = "checking-only"))]
fn doc(c: &Arc<Core>) -> Json {
    let path = c.data_dir.join("journal.json");
    json::parse(&crate::engine::journal_store::read(&path).unwrap()).unwrap()
}

#[cfg(not(feature = "checking-only"))]
fn opts(path: &Path, merge: bool) -> Json {
    Json::obj()
        .with("path", path.to_string_lossy().as_ref())
        .with(
            "parts",
            Json::obj()
                .with("journal", true)
                .with("session", false)
                .with("settings", false)
                .with("looks", false)
                .with("curriculum", false)
                .with("results", false)
                .with("encrypt", false)
                .with("merge", merge),
        )
}

#[cfg(not(feature = "checking-only"))]
#[test]
fn old_daily_restore_sql_undo_and_portable_package_roundtrip() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("profile");
    fs::create_dir(&data).unwrap();
    let initial = r#"{"entries":[],"future_extension":{"level":12}}"#;
    fs::write(data.join("journal.json"), initial).unwrap();
    let core = open(&data);
    put(&core, "Гр-А", 3);
    let before = doc(&core);
    let day = call(&core, "backup_now", Json::obj())
        .unwrap()
        .get("list")
        .idx(0)
        .get("name")
        .str_or("");
    assert!(!day.is_empty());
    switch(&core, "sqlite");
    let marker = fs::read(data.join("journal.json")).unwrap();
    put(&core, "Гр-А", 5);
    let latest = doc(&core);
    assert_eq!(
        latest.get("future_extension").get("level").as_f64(),
        Some(12.0)
    );

    let backup_dir = data.join("backups").join(&day);
    assert!(!backup_dir.join("journal-storage.lock").exists());
    #[cfg(unix)]
    let old_permissions = {
        use std::os::unix::fs::PermissionsExt;
        let old = fs::metadata(&backup_dir).unwrap().permissions();
        fs::set_permissions(&backup_dir, fs::Permissions::from_mode(0o555)).unwrap();
        old
    };
    call(
        &core,
        "backup_restore",
        Json::obj().with("name", day.as_str()),
    )
    .unwrap();
    assert!(!backup_dir.join("journal-storage.lock").exists());
    #[cfg(unix)]
    fs::set_permissions(&backup_dir, old_permissions).unwrap();
    assert_eq!(doc(&core), before);
    assert_eq!(fs::read(data.join("journal.json")).unwrap(), marker);
    let saved = fs::read_to_string(data.join("undo/journal.json")).unwrap();
    assert_eq!(json::parse(&saved).unwrap(), latest);
    call(&core, "undo", Json::obj()).unwrap();
    assert_eq!(doc(&core), latest);

    call(&core, "backup_now", Json::obj()).unwrap();
    let path = data.join("backups").join(&day).join("journal.json");
    assert_eq!(
        json::parse(&fs::read_to_string(path).unwrap()).unwrap(),
        latest
    );
    let pack = tmp.path().join("журнал.proverka");
    call(&core, "export_all", opts(&pack, false)).unwrap();
    let bytes = fs::read(&pack).unwrap();
    let z = ZipArchive::open(&bytes).unwrap();
    assert_eq!(
        json::parse(&z.read_string("journal.json").unwrap()).unwrap(),
        latest
    );
    assert!(!z.names().iter().any(|name| name.contains("sqlite3")));

    let target = open(&tmp.path().join("new"));
    call(&target, "import_all", opts(&pack, false)).unwrap();
    assert_eq!(doc(&target), latest);
    switch(&target, "sqlite");
    put(&target, "Гр-Б", 4);
    let before_merge = doc(&target);
    call(&target, "import_all", opts(&pack, true)).unwrap();
    assert_eq!(doc(&target).get("entries").as_arr().len(), 2);
    call(&target, "import_all", opts(&pack, false)).unwrap();
    assert_eq!(doc(&target), latest);
    call(&target, "undo", Json::obj()).unwrap();
    let after = doc(&target);
    assert_eq!(
        after.get("entries").as_arr().len(),
        before_merge.get("entries").as_arr().len()
    );
    assert_eq!(
        after
            .get("entries")
            .as_arr()
            .iter()
            .find(|r| r.get("group").as_str() == Some("Гр-Б"))
            .unwrap()
            .get("grade")
            .as_f64(),
        Some(4.0)
    );
    assert_eq!(
        fs::read(target.data_dir.join("journal.json")).unwrap(),
        marker
    );
    switch(&target, "json");
    assert_eq!(
        json::parse(&fs::read_to_string(target.data_dir.join("journal.json")).unwrap()).unwrap(),
        after
    );
}

#[cfg(not(feature = "checking-only"))]
#[test]
fn uninstall_snapshot_is_portable_and_profile_move_fails_before_touching_destination() {
    let tmp = tempfile::tempdir().unwrap();
    let core = open(&tmp.path().join("profile"));
    put(&core, "Группа", 4);
    switch(&core, "sqlite");
    put(&core, "Группа", 5);
    let expected = doc(&core);
    for whole in [true, false] {
        let out = tmp.path().join(format!("backup-{whole}"));
        backup_snapshot(&out, &[(core.data_dir.clone(), whole)], &[]).unwrap();
        let data = out.join("Данные-1");
        assert_eq!(
            json::parse(&fs::read_to_string(data.join("journal.json")).unwrap()).unwrap(),
            expected
        );
        assert!(!data.join("backups/.undo-publish.lock").exists());
        assert!(!data.join("backups/.daily-publish.lock").exists());
        assert!(fs::read_dir(data)
            .unwrap()
            .all(|e| !crate::engine::core::sqlite_physical(&e.unwrap().file_name())));
    }
    let to = tmp.path().join("new-location");
    assert!(call(
        &core,
        "data_dir_move",
        Json::obj().with("dir", to.to_string_lossy().as_ref())
    )
    .is_err());
    assert!(!to.exists());
    assert!(call(&core, "portable_enable", Json::obj()).is_err());
    assert_eq!(doc(&core), expected);

    // Потерянный маркер не превращает резервную копию в «успешную» без оценок.
    fs::rename(
        core.data_dir.join("journal.json"),
        tmp.path().join("saved-marker"),
    )
    .unwrap();
    let out = tmp.path().join("broken");
    assert!(backup_snapshot(&out, &[(core.data_dir.clone(), true)], &[]).is_err());
    assert!(!out.exists());
    assert!(call(&core, "backup_now", Json::obj()).is_err());
}

#[cfg(feature = "checking-only")]
#[test]
fn checking_edition_reads_only_roster_and_preserves_every_hidden_row() {
    use crate::engine::journal_store;
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("profile");
    fs::create_dir_all(data.join("undo")).unwrap();
    let original=json::parse(r#"{
        "entries":[{"group":"Тест","student":"Студент 01","code":"ПР 1","grade":5,"comment":"HIDDEN-GRADE"}],
        "groups":[{"name":"Тест","program":"","note":""}],"rosters":{"Тест":["Студент 01"]},
        "attendance":{"Тест":{"Студент 01":{"2026-01-01":"HIDDEN-ATTENDANCE"}}},
        "future_extension":{"evidence":"HIDDEN-EXTENSION"}
    }"#).unwrap();
    journal_store::seed_test_store(&data, &original).unwrap();
    fs::write(data.join("session.json"), br#"{"tasks":[],"works":[]}"#).unwrap();
    fs::write(data.join("undo/journal.json"), b"existing undo grade bytes").unwrap();
    let hidden = || {
        let db = rusqlite::Connection::open_with_flags(
            data.join("journal-storage.sqlite3"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let mut all = Vec::new();
        for table in [
            "structure",
            "grade_entries",
            "attendance_cells",
            "study_topics",
        ] {
            let mut query=db.prepare(&format!("SELECT section, depth,k1,k2,k3,ord,kind,value FROM {table}
                WHERE section NOT IN ('groups','rosters','assigned','teams','emails','aliases','profile_names','variant_is_number')
                ORDER BY section, depth,k1,k2,k3")).unwrap();
            let rows = query
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, i64>(5)?,
                        r.get::<_, i64>(6)?,
                        r.get::<_, Option<String>>(7)?,
                    ))
                })
                .unwrap();
            all.extend(rows.map(|r| r.unwrap()));
        }
        all
    };
    let before = hidden();
    assert!(before.len() >= 7);
    let core = open(&data);
    assert!(core.journal.lock().unwrap().ensure_readable().is_ok());
    let visible = journal_store::read(&data.join("journal.json")).unwrap();
    assert!(visible.contains("Студент 01"));
    assert!(!visible.contains("HIDDEN-"));
    assert!(json::parse(&visible)
        .unwrap()
        .get("entries")
        .as_arr()
        .is_empty());
    let params = Json::obj().with("group", "Тест").with(
        "names",
        vec!["Студент 01".to_string(), "Студент 02".to_string()],
    );
    let plan = call(
        &core,
        "operation_preview",
        Json::obj()
            .with("target", "journal_roster")
            .with("params", params.clone()),
    )
    .unwrap();
    call(
        &core,
        "operation_apply",
        Json::obj()
            .with("target", "journal_roster")
            .with("params", params)
            .with("revision", plan.get("revision").str_or("")),
    )
    .unwrap();
    assert!(journal_store::read(&data.join("journal.json"))
        .unwrap()
        .contains("Студент 02"));
    assert_eq!(hidden(), before);
    assert!(call(&core, "backups", Json::obj()).is_err());
    assert!(call(&core, "backup_now", Json::obj()).is_err());
    assert!(call(&core, "undo", Json::obj()).is_err());
    let out = tmp.path().join("backup");
    assert!(backup_snapshot(&out, &[(data.clone(), true)], &[]).is_err());
    assert!(!out.exists());
    assert_eq!(
        fs::read(data.join("undo/journal.json")).unwrap(),
        b"existing undo grade bytes"
    );
    assert_eq!(hidden(), before);
}

#[cfg(not(feature = "checking-only"))]
#[test]
fn older_window_cannot_undo_over_a_later_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("profile");
    let older = open(&data);
    put(&older, "Тестовая", 3);
    switch(&older, "sqlite");
    let newer = open(&data);
    older.snapshot("проверочный снимок").unwrap();
    put(&newer, "Тестовая", 5);
    let latest = doc(&newer);
    let e = call(&older, "undo", Json::obj()).unwrap_err();
    assert!(e.contains("другим окном"), "{e}");
    assert_eq!(doc(&newer), latest);
    assert!(data.join("undo/journal.json").is_file());
}

#[cfg(not(feature = "checking-only"))]
#[test]
fn interrupted_undo_publication_keeps_last_complete_snapshot() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("profile");
    let core = open(&data);
    put(&core, "Гр-А", 3);
    switch(&core, "sqlite");
    let before = doc(&core);
    core.snapshot("предыдущая копия").unwrap();
    put(&core, "Гр-А", 5);
    drop(core);
    // Внезапное завершение между rename(undo,previous) и rename(stage,undo).
    fs::rename(data.join("undo"), data.join("backups/.undo-previous")).unwrap();
    fs::create_dir(data.join("backups/.undo-stage")).unwrap();
    fs::write(data.join("backups/.undo-stage/journal.json"), b"{").unwrap();
    let restarted = open(&data);
    assert!(!data.join("backups/.undo-stage").exists());
    call(&restarted, "undo", Json::obj()).unwrap();
    assert_eq!(doc(&restarted), before);
}

#[cfg(not(feature = "checking-only"))]
#[test]
fn partial_sql_package_contains_no_other_group_or_unscoped_extension() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("profile");
    fs::create_dir(&data).unwrap();
    let shared = json::parse(
        r#"{
        "entries":[{"group":"Тест-А","student":"Студент 01","code":"ПР 1","grade":5},
                   {"group":"Тест-Б","student":"Студент 02","code":"ПР 1","grade":4}],
        "groups":[{"name":"Тест-А"},{"name":"Тест-Б"}],"extension":{"Тест-Б":"PRIVATE-OTHER"},
        "semester_periods":[{"name":"Тестовый","start":"2026-09-01","end":"2026-12-01",
                              "groups":["Тест-А","Тест-Б"]}]
    }"#,
    )
    .unwrap();
    fs::write(data.join("journal.json"), shared.pretty()).unwrap();
    let core = open(&data);
    switch(&core, "sqlite");
    let full = tmp.path().join("full.proverka");
    let one = tmp.path().join("one.proverka");
    fs::write(data.join("calibration.json"), b"PRIVATE-CALIBRATION").unwrap();
    call(&core, "export_all", opts(&full, false)).unwrap();
    let mut p = opts(&one, false);
    p.get_mut("parts")
        .unwrap()
        .set("groups", vec!["Тест-А".to_owned()]);
    call(&core, "export_all", p).unwrap();
    let all = fs::read(full).unwrap();
    let z = ZipArchive::open(&all).unwrap();
    assert!(z
        .read_string("journal.json")
        .unwrap()
        .contains("PRIVATE-OTHER"));
    let bytes = fs::read(&one).unwrap();
    let z = ZipArchive::open(&bytes).unwrap();
    let text = z.read_string("journal.json").unwrap();
    assert!(text.contains("Тест-А"));
    assert!(!text.contains("Тест-Б"));
    assert!(!text.contains("PRIVATE-OTHER"));
    assert!(!z.names().contains(&"data/calibration.json"));
    call(&core, "import_all", opts(&one, true)).unwrap();
    let after = doc(&core);
    let groups = after
        .get("semester_periods")
        .idx(0)
        .get("groups")
        .str_list();
    assert!(groups.contains(&"Тест-А".to_owned()) && groups.contains(&"Тест-Б".to_owned()));
    assert_eq!(after.get("semester_periods").as_arr().len(), 1);
    assert_eq!(after.get("extension"), shared.get("extension"));
    assert_eq!(after.get("entries").as_arr().len(), 2);
}
