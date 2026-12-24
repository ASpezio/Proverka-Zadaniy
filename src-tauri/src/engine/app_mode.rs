//! Рабочее место, а не лицензия. Профиль хранится отдельно от переносимых
//! настроек, чтобы импорт, откат и сброс настроек не меняли набор модулей.
use super::{core::Core, json::Json, vault};
use std::path::Path;

pub(super) const PROFILE: &str = "profile-mode.txt";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mode {
    Full,
    Journal,
    Checking,
}

impl Mode {
    fn parse(value: &str) -> Option<Self> {
        match value.trim_start_matches('\u{feff}').trim() {
            "full" => Some(Self::Full),
            "journal" => Some(Self::Journal),
            "checking" => Some(Self::Checking),
            _ => None,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Journal => "journal",
            Self::Checking => "checking",
        }
    }

    fn read(path: &Path) -> Option<Self> {
        Self::parse(&std::fs::read_to_string(path).ok()?)
    }

    pub(super) fn startup(data: &Path, install: Option<&Path>) -> Self {
        if let Some(compiled) = super::edition::FIXED { return compiled; }
        let local = data.join(PROFILE);
        if local.exists() {
            return Self::read(&local).unwrap_or(Self::Full);
        }
        // Установщик не выбирает заново режим уже настроенного приложения.
        // В частности, отсутствие ключа от старого журнала не означает новую установку.
        if ["settings.json", "session.json", "journal.json", "journal-storage.sqlite3", "vault.json", "data_dir.txt"]
            .iter()
            .any(|name| data.join(name).exists())
        {
            return Self::Full;
        }
        let Some(dir) = install else { return Self::Full };
        if dir.join("portable.txt").exists() || dir.join("Данные") == data {
            return Self::Full;
        }
        let Some(mode) = Self::read(&dir.join("proverka-mode.txt")) else {
            return Self::Full;
        };
        // Не включать временный режим: иначе после перезапуска такой профиль
        // бесшумно вернулся бы в полную версию.
        if vault::write_atomic(&local, mode.name().as_bytes()).is_err() {
            return Self::Full;
        }
        mode
    }

    /// Проверяем и прямые команды, и вложенные вызовы предпросмотра массовых правок.
    pub(super) fn check(self, method: &str, p: &Json) -> Result<(), String> {
        if !super::edition::FULL && (matches!(method, "finish_checkpoint" | "journal_add" | "set_app_mode")
            || (self == Self::Journal && matches!(method, "import_planned" | "intake_plan" | "clear" | "remove" | "merge_works"))
            || (self == Self::Checking && ((method.starts_with("journal_") && !matches!(method,
                "journal_retry" | "journal_roster" | "journal_variants" | "journal_variants_export"))
                || method.starts_with("schedule_") || method == "moodle_export_gradebook"))
            || matches!(method, "moodle_ws_dates" | "moodle_ics_dates")
            || (method == "group_delete" && self == Self::Journal && p.get("works").bool_or(false))) {
            return Err(super::edition::NEED_FULL.into());
        }
        if self == Self::Journal
            && (matches!(
                method,
                "start_check"
                    | "resume_check"
                    | "trial_start"
                    | "enqueue"
                    | "check_privacy"
                    | "validation_start"
                    | "test_provider"
                    | "detect_local"
                    | "list_models"
                    | "provider_info"
                    | "lmstudio_reload"
                    | "local_start"
                    | "llama_start"
                    | "subject_install"
                    | "subject_execution_policy"
                    | "sound_generate"
                    | "comments_classify"
                    | "edit_photo_source"
                    | "edit_photo_page"
                    | "add_photo_work"
                    | "import_planned"
                    | "moodle_ws_fetch"
                    | "moodle_import"
            ) || (method == "roster_import"
                && (p.get("image").as_str().is_some() || super::docx::is_image(&p.get("path").str_or(""))))
                || (method == "schedule_plan"
                    && (!p.get("images").as_arr().is_empty() || super::docx::is_image(&p.get("path").str_or("")))))
        {
            if !super::edition::FULL { return Err(super::edition::NEED_FULL.into()); }
            return Err("Для проверки и нейросети включите модуль «Проверка заданий» в настройках.".into());
        }
        if self != Self::Full && matches!(method, "journal_add" | "finish_checkpoint") {
            return Err("Перенос оценок из ведомости в журнал доступен в полной версии.".into());
        }
        if self == Self::Checking
            && (matches!(
                method,
                "journal_set"
                    | "journal_fill"
                    | "journal_clear"
                    | "journal_topics_clear"
                    | "journal_student"
                    | "journal_topic"
                    | "journal_group_subjects"
                    | "journal_assign_subject"
                    | "journal_topics_move"
                    | "journal_semesters"
                    | "journal_attestation_fix"
                    | "journal_group_rule"
                    | "journal_group_grade"
                    | "journal_semester_credit"
                    | "journal_import_xlsx"
                    | "moodle_import_grades"
                    | "moodle_ws_grades"
                    | "moodle_ws_push"
                    | "moodle_ws_dates"
                    | "moodle_ics_dates"
            ) || (method == "group_delete" && p.get("entries").bool_or(false)))
        {
            if !super::edition::FULL { return Err(super::edition::NEED_FULL.into()); }
            return Err("Для изменения оценок включите «Журнал группы» в настройках.".into());
        }
        Ok(())
    }
}

impl Core {
    pub(super) fn app_mode(&self) -> Mode {
        *self.profile.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn checking_enabled(&self) -> bool {
        self.app_mode() != Mode::Journal
    }

    /// Вызывается под run_transition (одновременно не меняем сессию и не запускаем проверку).
    pub(super) fn set_app_mode(&self, value: &str) -> Result<Json, String> {
        if !super::edition::FULL { return Err(super::edition::NEED_FULL.into()); }
        let mode = Mode::parse(value).ok_or("Неизвестный набор модулей")?;
        if self.preview_only || vault::is_locked_in(&self.data_dir) {
            return Err("Откройте данные приложения перед сменой модулей.".into());
        }
        vault::write_atomic(&self.data_dir.join(PROFILE), mode.name().as_bytes())
            .map_err(|e| format!("Не удалось сохранить выбор модулей: {e}"))?;
        *self.profile.lock().unwrap_or_else(|e| e.into_inner()) = mode;
        (self.emit)("settings_saved", "{}".into());
        Ok(self.public_settings())
    }
}

#[cfg(all(test, not(any(feature = "journal-only", feature = "checking-only"))))]
mod tests {
    use super::super::{api, http::StdHttp};
    use super::*;
    use std::{fs, path::PathBuf, sync::Arc};

    fn test_dir(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "pv-profile-{}-{}-{name}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn installer_seed_only_initializes_fresh_nonportable_data() {
        let dir = test_dir("seed");
        let marker = dir.join("proverka-mode.txt");
        let data = dir.join("data");
        fs::create_dir(&data).unwrap();
        let startup = || Mode::startup(&data, Some(&dir));
        assert_eq!(startup(), Mode::Full);
        fs::write(&marker, "unexpected").unwrap();
        assert_eq!(startup(), Mode::Full);
        fs::write(&marker, "journal\r\n").unwrap();
        for old in ["settings.json", "session.json", "journal.json", "journal-storage.sqlite3", "vault.json", "data_dir.txt"] {
            fs::write(data.join(old), "{}").unwrap();
            assert_eq!(startup(), Mode::Full);
            assert!(!data.join(PROFILE).exists());
            fs::remove_file(data.join(old)).unwrap();
        }
        fs::write(dir.join("portable.txt"), "").unwrap();
        assert_eq!(startup(), Mode::Full);
        fs::remove_file(dir.join("portable.txt")).unwrap();
        assert_eq!(startup(), Mode::Journal);
        fs::write(marker, "checking").unwrap();
        assert_eq!(startup(), Mode::Journal);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn local_switch_never_erases_grades_or_changes_saved_auto_recording() {
        let dir = test_dir("switch");
        let open = || Core::new(dir.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
        let core = open();
        let request = |method, p: Json| api::dispatch(&core, method, &p.to_string());
        let change = |mode: &str| request("set_app_mode", Json::obj().with("app_mode", mode));
        let patch = Json::obj().with("journal_auto", true).with("journal_manual", true);
        request("set_settings", Json::obj().with("settings", patch)).unwrap();
        change("journal").unwrap();
        assert!(request("detect_local", Json::obj()).is_err());
        assert!(request("start_check", Json::obj()).is_err());
        let cell = Json::obj()
            .with("group", "Группа")
            .with("student", "Примеров Иван")
            .with("code", "ПР 1")
            .with("grade", 4);
        request("journal_set", cell.clone()).unwrap();
        let original = fs::read(dir.join("journal.json")).unwrap();
        change("checking").unwrap();
        assert!(!core.journal_auto_allowed());
        assert!(core.journal_add_scoped("", "").is_err());
        assert!(request("journal_set", cell.with("grade", 2)).is_err());
        assert!(request("operation_preview", Json::obj().with("target", "journal_fill")).is_err());
        assert!(change("invalid").is_err());
        assert_eq!(fs::read(dir.join("journal.json")).unwrap(), original);
        assert!(core.settings().get("journal_auto").bool_or(false));
        fs::create_dir(dir.join("profile-mode.txt.tmp")).unwrap();
        assert!(change("full").is_err());
        assert_eq!(core.app_mode(), Mode::Checking);
        fs::remove_dir(dir.join("profile-mode.txt.tmp")).unwrap();
        drop(core);
        let reopened = open();
        assert_eq!(reopened.app_mode(), Mode::Checking);
        assert!(!reopened.journal_auto_allowed());
        reopened.set_app_mode("full").unwrap();
        assert!(reopened.journal_auto_allowed());
        assert_eq!(reopened.journal.lock().unwrap().entries.len(), 1);
        fs::remove_dir_all(dir).unwrap();
    }
}
