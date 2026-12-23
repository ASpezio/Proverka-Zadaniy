use super::*;
use crate::engine::{api, assign, http::StdHttp};
use std::{fs, sync::Arc};

const SUBJECT: &str = "Синтетическая дисциплина";
const PROGRAM: &str = "Синтетическое направление";
const GROUP: &str = "ТЕСТ-3";
const TERM: &str = "Семестр 1";

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "pv-curriculum-{}-{}",
            std::process::id(),
            super::super::crypto::to_code(&super::super::crypto::random(8).unwrap())
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn core(dir: &Path) -> Arc<Core> {
    Core::new(dir.to_path_buf(), Arc::new(StdHttp), Arc::new(|_, _| {}))
}

fn call(core: &Arc<Core>, name: &str, data: &Json) -> Result<Json, String> {
    json::parse(&api::dispatch(core, name, &data.to_string())?)
}

fn req(path: &Path, parts: Json) -> Json {
    Json::obj()
        .with("path", path.to_string_lossy().as_ref())
        .with("parts", parts)
}

fn none() -> Json {
    [
        "settings",
        "curriculum",
        "session",
        "files",
        "journal",
        "looks",
        "results",
    ]
    .into_iter()
    .fold(Json::obj(), |p, k| p.with(k, false))
}

fn learning(core: &Arc<Core>, set: &str, subject: &str) {
    let code = "ИДОПК-6.1";
    call(
        core,
        "set_subject",
        &Json::obj().with("set", set).with("subject", subject),
    )
    .unwrap();
    let items = vec![
        Json::obj()
            .with("code", "ОПК-6")
            .with("description", "Синтетический результат"),
        Json::obj()
            .with("code", code)
            .with("parent", "ОПК-6")
            .with("description", "Индикатор"),
    ];
    call(
        core,
        "learning_save",
        &Json::obj()
            .with("set", set)
            .with("subject", subject)
            .with("items", items)
            .with("selected", vec![code.to_string()]),
    )
    .unwrap();
    let criteria = vec![Json::obj()
        .with("name", "Корректность")
        .with("max", 3)
        .with("competencies", vec![code.to_string()])];
    let rubric = Json::obj().with("items", criteria).with(
        "scale",
        Json::obj().with("3", 50).with("4", 70).with("5", 85),
    );
    call(
        core,
        "rubric_set",
        &Json::obj().with("set", set).with("rubric", rubric),
    )
    .unwrap();
}

fn task(core: &Arc<Core>, file: &Path, subject: &str, group: &str, term: &str) -> String {
    fs::write(
        file,
        format!("{subject}. Вариант 1. Запишите результат расчёта."),
    )
    .unwrap();
    let state = call(
        core,
        "add_paths",
        &Json::obj()
            .with("kind", "tasks")
            .with("paths", vec![file.to_string_lossy().into_owned()])
            .with("scope", group)
            .with("semester", term),
    )
    .unwrap();
    let id = assign::set_key("ПР1", group, term);
    assert!(state
        .get("sets")
        .as_arr()
        .iter()
        .any(|s| s.get("id").as_str() == Some(&id)));
    learning(core, &id, subject);
    id
}

#[test]
fn separate_curriculum_survives_portable_roundtrip_and_undo() {
    let dir = Temp::new();
    let src = core(&dir.0.join("source"));
    let target = core(&dir.0.join("target"));
    call(
        &src,
        "programs_save",
        &Json::obj().with("programs", vec![PROGRAM.to_owned()]),
    )
    .unwrap();
    let id = task(&src, &dir.0.join("ПР1.txt"), SUBJECT, GROUP, TERM);
    let st = src.settings();
    target
        .settings
        .lock()
        .unwrap()
        .set("teacher", "Сохранённый преподаватель");
    target
        .settings
        .lock()
        .unwrap()
        .set("programs", vec!["Моё направление".to_owned()]);
    target.settings.lock().unwrap().set(
        "moodle_ws",
        Json::obj()
            .with("url", "https://example.invalid")
            .with("token", "fixture-own-token"),
    );

    let archive = dir.0.join("curriculum.proverka");
    let export = req(
        &archive,
        none()
            .with("curriculum", true)
            .with("session", true)
            .with("files", true),
    );
    call(&src, "export_all", &export).unwrap();
    let bytes = fs::read(&archive).unwrap();
    let z = ZipArchive::open(&bytes).unwrap();
    assert!(!z.names().contains(&"settings.json"));
    let doc = z.read_string("curriculum.json").unwrap();
    assert!(!doc.contains("moodle") && !doc.contains("providers"));
    let man = call(&target, "import_inspect", &req(&archive, Json::obj())).unwrap();
    assert!(man.get("parts").get("curriculum").bool_or(false));
    assert_eq!(man.get("counts").get("competencies").i64_or(-1), 2);

    let import = req(
        &archive,
        none().with("curriculum", true).with("session", true),
    );
    let state = call(&target, "import_all", &import).unwrap();
    assert_eq!(
        state.get("sets").idx(0).get("id").as_str(),
        Some(id.as_str())
    );
    let task_path = target.ws.lock().unwrap().tasks[0].path.clone();
    assert!(Path::new(&task_path).starts_with(target.data_dir.join("imported")));
    let restored = target.settings();
    for k in [
        "set_subjects",
        "learning_links",
        "learning_catalogs",
        "rubrics",
    ] {
        assert_eq!(restored.get(k), st.get(k), "{k}");
    }
    assert_eq!(
        restored.get("teacher").as_str(),
        Some("Сохранённый преподаватель")
    );
    assert_eq!(
        restored.get("moodle_ws").get("token").as_str(),
        Some("fixture-own-token")
    );
    assert_eq!(
        restored.get("programs").str_list(),
        ["Моё направление", PROGRAM]
    );
    assert_eq!(super::super::curriculum::selected(&restored, &id).len(), 1);
    call(&target, "undo", &Json::obj()).unwrap();
    assert!(target.settings().get("subjects").str_list().is_empty());
    assert!(target.ws.lock().unwrap().tasks.is_empty());
    assert_eq!(
        target.settings().get("programs").str_list(),
        ["Моё направление"]
    );
}

#[test]
fn legacy_curriculum_can_be_selected_or_skipped_without_touching_other_data() {
    let dir = Temp::new();
    let src = core(&dir.0.join("source"));
    let target = core(&dir.0.join("target"));
    let id = task(&src, &dir.0.join("ПР1.txt"), SUBJECT, GROUP, TERM);
    let legacy = dir.0.join("legacy.proverka");
    let mut z = ZipWriter::new();
    let man = Json::obj()
        .with("type", KIND)
        .with("parts", Json::obj().with("settings", true));
    z.add_str("manifest.json", &man.to_string());
    z.add_str(
        "settings.json",
        &src.settings()
            .with("teacher", "Из старого пакета")
            .to_string(),
    );
    fs::write(&legacy, z.finish()).unwrap();
    let summary = call(&target, "import_inspect", &req(&legacy, Json::obj())).unwrap();
    assert!(summary.get("parts").get("curriculum").bool_or(false));
    assert_eq!(summary.get("counts").get("rubrics").i64_or(-1), 1);

    // Тот же ключ набора уже используется для другой дисциплины.
    learning(&target, &id, "Моя дисциплина");
    let ordinary = req(&legacy, none().with("settings", true));
    call(&target, "import_all", &ordinary).unwrap();
    let current = target.settings();
    assert_eq!(current.get("teacher").as_str(), Some("Из старого пакета"));
    assert_eq!(current.get("subjects").str_list(), ["Моя дисциплина"]);
    assert_eq!(
        current.get("set_subjects").get(&id).as_str(),
        Some("Моя дисциплина")
    );

    let parts = none().with("curriculum", true);
    let imported = call(&target, "import_all", &req(&legacy, parts.clone())).unwrap();
    assert_eq!(imported.get("curriculum_conflicts").i64_or(-1), 1);
    let added = target.settings();
    assert!(added
        .get("subjects")
        .str_list()
        .contains(&SUBJECT.to_string()));
    assert_eq!(
        added.get("set_subjects").get(&id).as_str(),
        Some("Моя дисциплина")
    );
    assert_eq!(
        added.get("learning_links").get(&id).get("subject").as_str(),
        Some("Моя дисциплина")
    );

    let update = parts.with("modes", Json::obj().with("curriculum", "replace"));
    let imported = call(&target, "import_all", &req(&legacy, update)).unwrap();
    assert_eq!(imported.get("curriculum_conflicts").i64_or(-1), 0);
    let updated = target.settings();
    assert_eq!(updated.get("set_subjects").get(&id).as_str(), Some(SUBJECT));
    assert_eq!(
        updated
            .get("learning_links")
            .get(&id)
            .get("subject")
            .as_str(),
        Some(SUBJECT)
    );
    assert_eq!(
        updated
            .get("learning_catalogs")
            .get("Моя дисциплина")
            .as_arr()
            .len(),
        2
    );
    assert_eq!(updated.get("teacher").as_str(), Some("Из старого пакета"));
}

#[test]
fn partial_work_and_group_exports_do_not_copy_other_curricula() {
    let dir = Temp::new();
    let src = core(&dir.0.join("source"));
    let selected = task(&src, &dir.0.join("ПР1.txt"), SUBJECT, GROUP, TERM);
    let other = task(
        &src,
        &dir.0.join("ПР1 другое.txt"),
        "Другая дисциплина",
        "ТЕСТ-4",
        "Семестр 2",
    );
    let work = dir.0.join("Тестов ПР1.txt");
    fs::write(&work, "Синтетическая работа").unwrap();
    let path = work.to_string_lossy().into_owned();
    call(
        &src,
        "add_paths",
        &Json::obj()
            .with("kind", "works")
            .with("paths", vec![path.clone()])
            .with("group", GROUP)
            .with("semester", TERM)
            .with("code", &selected),
    )
    .unwrap();

    src.settings.lock().unwrap().set("set_instructions", Json::obj()
        .with(&selected, "Правила выбранной дисциплины").with(&other, "Только для другого курса"));
    let archive = dir.0.join("subset.proverka");
    for subset in [
        none()
            .with("curriculum", true)
            .with("session", true)
            .with("works", vec![path]),
        none()
            .with("curriculum", true)
            .with("journal", true)
            .with("groups", vec![GROUP.to_owned()]),
    ] {
        call(&src, "export_all", &req(&archive, subset)).unwrap();
        let data = fs::read(&archive).unwrap();
        let z = ZipArchive::open(&data).unwrap();
        let content = read_object(&z, "curriculum.json").unwrap();
        assert_eq!(content.get("subjects").str_list(), [SUBJECT]);
        assert_eq!(
            content.get("set_subjects").get(&selected).as_str(),
            Some(SUBJECT)
        );
        assert_eq!(content.get("set_instructions").get(&selected).as_str(), Some("Правила выбранной дисциплины"));
        for key in ["set_subjects", "learning_links", "rubrics", "set_instructions"] {
            assert!(content.get(key).get(&other).is_null());
        }
        assert!(content
            .get("learning_catalogs")
            .get("Другая дисциплина")
            .is_null());
    }
}

#[test]
fn incomplete_curriculum_is_rejected_before_updating_settings() {
    let dir = Temp::new();
    let target = core(&dir.0.join("target"));
    let cur = target.settings();
    let package = dir.0.join("incomplete.proverka");
    for data in [None, Some(r#"{"subjects":["Неполный список"]}"#)] {
        let mut z = ZipWriter::new();
        let man = Json::obj()
            .with("type", KIND)
            .with("parts", Json::obj().with("curriculum", true))
            .with("counts", Json::obj().with("subjects", 2));
        z.add_str("manifest.json", &man.to_string());
        if let Some(data) = data {
            z.add_str("curriculum.json", data);
        }
        fs::write(&package, z.finish()).unwrap();
        let selected = req(&package, none().with("curriculum", true));
        assert!(call(&target, "import_inspect", &selected).is_err());
        assert!(call(&target, "import_all", &selected).is_err());
        assert_eq!(target.settings(), cur);
        assert!(!target.data_dir.join("undo").exists());
    }
}
