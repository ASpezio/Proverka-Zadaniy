//! Ежедневные копии и отмена: проверка снимка, восстановление и откат.
use super::{
    now_s, settings, ymd, Core, Journal, Json, Ordering, Path, PathBuf, Workspace,
    CHAT_SEND_CONSENT_FILE,
};
use crate::engine::{journal_store, json};

/// journal.json в снимке — переносимый документ, а в рабочей папке может быть маркером.
fn copy_component(from: &Path, to: &Path, name: &str) -> std::io::Result<()> {
    if name == "journal.json" {
        journal_store::portable_snapshot(&from.join(name), &to.join(name))
    } else {
        crate::engine::vault::copy_snapshot_file(from.join(name), to.join(name))
    }
}

impl Core {
    // -------------------------------------------------------------- резервные копии и «Отменить»

    pub(in crate::engine) fn ensure_backup_scope(&self) -> Result<(), String> {
        let sqlite = journal_store::active(&self.data_dir)?;
        if cfg!(feature = "checking-only") && sqlite {
            return Err("Полную копию журнала SQLite, восстановление и отмену выполняйте в редакции с журналом. Оценки не изменены.".into());
        }
        Ok(())
    }

    const SAVED_FILES: [&'static str; 3] = ["session.json", "journal.json", "settings.json"];

    fn backup_day(name: &str) -> bool {
        name.len() == 10
            && name.bytes().enumerate().all(|(i, b)| {
                if i == 4 || i == 7 {
                    b == b'-'
                } else {
                    b.is_ascii_digit()
                }
            })
    }

    fn backup_days(root: &Path) -> Vec<PathBuf> {
        let mut days: Vec<_> = std::fs::read_dir(root)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                e.file_type().is_ok_and(|t| t.is_dir())
                    && e.file_name().to_str().is_some_and(Self::backup_day)
            })
            .map(|e| e.path())
            .collect();
        days.sort();
        days
    }

    /// Проверка до публикации и восстановления. У старых копий журнал или настройки
    /// могут отсутствовать, в новых все три части обязательны.
    fn backup_counts(dir: &Path) -> Result<(usize, usize), String> {
        let complete = dir
            .join("complete")
            .try_exists()
            .map_err(|e| e.to_string())?;
        let (mut works, mut grades, mut found) = (0, 0, false);
        for name in Self::SAVED_FILES {
            let path = dir.join(name);
            if !complete && !path.try_exists().map_err(|e| format!("{name}: {e}"))? {
                continue;
            }
            let text =
                crate::engine::vault::read_to_string(path).map_err(|e| format!("{name}: {e}"))?;
            match name {
                "session.json" => {
                    let doc = json::parse(&text).map_err(|e| format!("{name}: {e}"))?;
                    crate::engine::transfer::session_paths(&doc)?;
                    works = doc.get("works").as_arr().len();
                }
                "journal.json" => {
                    let doc = Journal::parse_document(&text).map_err(|e| format!("{name}: {e}"))?;
                    grades = doc.get("entries").as_arr().len();
                }
                _ if !matches!(json::parse(&text), Ok(Json::Obj(_))) => {
                    return Err(format!("Повреждён {name}"))
                }
                _ => {}
            }
            found = true;
        }
        if !found {
            return Err("В копии нет данных".into());
        }
        Ok((works, grades))
    }

    /// Сначала собираем все части отдельно. Предыдущую копию не удаляем до успешной замены.
    pub(in crate::engine) fn backup_local(&self, force: bool) -> Result<(), String> {
        use std::fs;
        self.ensure_backup_scope()?;
        self.ensure_loaded()?;
        let day = ymd(now_s() as i64 + crate::engine::report::TZ_MIN.load(Ordering::Relaxed) * 60);
        let root = self.data_dir.join("backups");
        let dir = root.join(&day);
        let err = |e| format!("Не удалось обновить копию за {day}: {e}");
        fs::create_dir_all(&root).map_err(err)?;
        let previous = root.join(format!(".{day}-previous"));
        if !dir.try_exists().map_err(err)? && previous.try_exists().map_err(err)? {
            fs::rename(&previous, &dir).map_err(err)?;
        }
        if !force && dir.try_exists().map_err(err)? {
            return Ok(());
        }
        self.try_save_session()
            .map_err(|e| format!("session.json: {e}"))?;
        self.journal
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .save()?;
        self.try_save_settings()?;
        let staging = root.join(format!(
            ".{day}-{}",
            crate::engine::crypto::to_code(&crate::engine::crypto::random(10)?)
        ));
        fs::create_dir(&staging).map_err(err)?;
        let result = (|| -> Result<(), String> {
            for name in Self::SAVED_FILES {
                // На чистом профиле журнала отсутствующей сессии соответствует
                // пустая запись в копии, но не новый файл в основной папке.
                if cfg!(feature = "journal-only")
                    && name == "session.json"
                    && !self.data_dir.join(name).try_exists().map_err(err)?
                {
                    crate::engine::vault::write_sealed_atomic(
                        &staging.join(name),
                        br#"{"tasks":[],"works":[]}"#,
                    )
                    .map_err(err)?;
                    continue;
                }
                copy_component(&self.data_dir, &staging, name)
                    .map_err(|e| format!("Не удалось скопировать {name}: {e}"))?;
            }
            crate::engine::vault::write_sealed_atomic(&staging.join("complete"), b"1")
                .map_err(err)?;
            Self::backup_counts(&staging)?;
            let replacing = dir.try_exists().map_err(err)?;
            if replacing {
                fs::rename(&dir, &previous).map_err(err)?;
            }
            if let Err(e) = fs::rename(&staging, &dir) {
                if replacing {
                    fs::rename(&previous, &dir).map_err(err)?;
                }
                return Err(err(e));
            }
            if replacing {
                let _ = fs::remove_dir_all(&previous);
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(&staging);
        }
        result?;
        // Не трогаем резервные копии редактора (docs) и снимки массовых операций.
        let mut days = Self::backup_days(&root);
        while days.len() > 10 {
            let _ = fs::remove_dir_all(days.remove(0));
        }
        Ok(())
    }

    /// Раз в день — локальный снимок и, если настроена, независимая внешняя копия.
    pub fn backup_daily(&self) {
        if self.restoring.load(Ordering::SeqCst)
            || self.ensure_backup_scope().is_err()
            || self
                .journal
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .read_error
                .is_some()
        {
            return;
        }
        if let Err(e) = self.backup_local(false) {
            self.log(&format!("Не удалось сделать локальную копию: {e}"));
        }
        if let Err(e) = self.backup_external(false) {
            self.log(&format!("Не удалось сделать внешнюю копию: {e}"));
        }
    }

    /// Копия в свою папку (Яндекс.Диск, флешка): раз в день — файл экспорта
    /// «Проверка заданий ГГГГ-ММ-ДД.proverka» (настройки без ключей, работы, журнал, кэш).
    /// Восстанавливается обычным «Импортом». Хранятся последние `keep` файлов.
    pub fn backup_external(&self, force: bool) -> Result<Option<String>, String> {
        self.ensure_backup_scope()?;
        let b = self.settings().get("backup").clone();
        let dir = b.get("dir").str_or("");
        if dir.trim().is_empty() {
            return Ok(None);
        }
        let dir = PathBuf::from(dir.trim());
        if !dir.is_dir() {
            return Err(format!("Папка для копий недоступна: {}", dir.display()));
        }
        let day = ymd(now_s() as i64 + crate::engine::report::TZ_MIN.load(Ordering::Relaxed) * 60);
        let dest = dir.join(format!("Проверка заданий {}.proverka", day));
        if dest.exists() && !force {
            return Ok(None);
        }
        let parts = crate::engine::transfer::Parts {
            settings: true,
            curriculum: true,
            keys: false,
            chat_history: !cfg!(feature = "journal-only") && b.get("chat_history").bool_or(false),
            chat_files: !cfg!(feature = "journal-only") && b.get("chat_files").bool_or(false),
            session: !cfg!(feature = "journal-only")
                || self.data_dir.join("session.json").is_file(),
            journal: true,
            results: true,
            looks: true,
            files: b.get("files").bool_or(false),
            ..Default::default()
        };
        crate::engine::transfer::export_backup(self, &dest.to_string_lossy(), &parts)?;
        let keep = b.get("keep").f64_or(10.0).max(1.0) as usize;
        let mut old: Vec<PathBuf> = std::fs::read_dir(&dir)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.file_name()
                            .map(|n| {
                                let n = n.to_string_lossy();
                                n.starts_with("Проверка заданий ") && n.ends_with(".proverka")
                            })
                            .unwrap_or(false)
                    })
                    .collect()
            })
            .unwrap_or_default();
        old.sort();
        while old.len() > keep {
            let _ = std::fs::remove_file(old.remove(0));
        }
        self.log(&format!("Резервная копия: {}", dest.display()));
        Ok(Some(dest.to_string_lossy().to_string()))
    }

    /// Список резервных копий: (папка, сколько оценок в журнале, сколько работ в сессии).
    pub fn backups(&self) -> Json {
        let root = self.data_dir.join("backups");
        Json::Arr(
            Self::backup_days(&root)
                .into_iter()
                .rev()
                .map(|dir| {
                    let row = Json::obj().with(
                        "name",
                        dir.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .as_ref(),
                    );
                    match Self::backup_counts(&dir) {
                        Ok((works, journal)) => row.with("journal", journal).with("works", works),
                        Err(e) => row.with("error", e),
                    }
                })
                .collect(),
        )
    }

    /// Перечитать сессию, журнал и настройки с диска (после восстановления копии или «Отменить»).
    pub fn reload_from_disk(&self) {
        self.reload_from_disk_with_settings(None);
    }

    pub(in crate::engine) fn reload_from_disk_with_settings(&self, current: Option<Json>) {
        self.restoring.store(true, Ordering::SeqCst);
        let saved = current.unwrap_or_else(|| {
            let disk = std::fs::read_to_string(self.data_dir.join("settings.json"))
                .ok()
                .and_then(|s| json::parse(&s).ok())
                .unwrap_or(Json::Null);
            settings::open_disk_settings(disk)
        });
        *self.settings.lock().unwrap_or_else(|e| e.into_inner()) =
            settings::merge(&settings::defaults(), &saved);
        *self.journal.lock().unwrap_or_else(|e| e.into_inner()) = Journal::load(&self.data_dir);
        *self.ws.lock().unwrap_or_else(|e| e.into_inner()) = Workspace::default();
        self.load_session();
        #[cfg(not(feature = "journal-only"))]
        self.compute_plagiarism();
        #[cfg(not(feature = "journal-only"))]
        self.refinalize_all();
    }

    /// Не подменять данные недоступного модуля при восстановлении общей копии.
    pub(in crate::engine) fn forget_chat_send_consent(&self) -> Result<(), String> {
        if !self.checking_enabled() {
            return Ok(());
        }
        match std::fs::remove_file(self.data_dir.join(CHAT_SEND_CONSENT_FILE)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("Не удалось сбросить проверку отправки: {e}")),
        }
    }

    /// Явная замена при импорте и откате обязана видеть тот же экземпляр БД и
    /// ревизию, что были у текущего окна. Иначе откат затёр бы чужую новую оценку.
    pub(in crate::engine) fn replace_journal_document(
        &self,
        doc: &Json,
        merge_base: Option<&str>,
    ) -> Result<(), String> {
        let path = self.data_dir.join("journal.json");
        let mut live = self.journal.lock().unwrap_or_else(|e| e.into_inner());
        if let (None, Some(before)) = (live.storage_revision, merge_base) {
            journal_store::write_if_current(&path, before, doc)?;
        } else {
            journal_store::save(&path, doc, live.storage_revision)?;
        }
        // После успешного commit кэш старого документа уже нельзя записать обратно,
        // в том числе если следующим шагом откажет запись сессии или настроек.
        *live = Journal::load(&self.data_dir);
        live.ensure_readable()
    }

    fn restore_component(&self, dir: &Path, name: &str) -> Result<(), String> {
        if name == "settings.json" {
            self.forget_chat_send_consent()?;
            #[cfg(not(feature = "journal-only"))]
            if self.checking_enabled() {
                crate::engine::subject_runtime::write_consent(&self.data_dir, false)?;
            }
        }
        let source = dir.join(name);
        if !source.try_exists().map_err(|e| format!("{name}: {e}"))? {
            return Ok(());
        }
        if !crate::engine::edition::FULL && name == "settings.json" {
            let text = std::fs::read_to_string(source).map_err(|e| e.to_string())?;
            let mut next = settings::open_disk_settings(json::parse(&text)?);
            crate::engine::edition::preserve_hidden(&mut next, &self.settings());
            return self.write_settings_file(&next);
        }
        if name == "journal.json" {
            // Архивный journal.json — самостоятельный документ, не рабочий профиль.
            // Не создаём lock-файлы (старая копия может быть на диске только для чтения).
            let saved = crate::engine::vault::read_to_string(&source).map_err(|e| e.to_string())?;
            let doc = Journal::parse_document(&saved)?;
            #[cfg(feature = "checking-only")]
            let doc = match crate::engine::edition::roster_only(&self.data_dir.join(name), &doc)? {
                Some(merged) => merged,
                None => return Ok(()),
            };
            return self.replace_journal_document(&doc, None);
        }
        if cfg!(feature = "journal-only") && name == "session.json" {
            return Ok(());
        }
        copy_component(dir, &self.data_dir, name)
            .map_err(|e| format!("не удалось восстановить {}: {}", name, e))
    }

    /// Восстановить резервную копию дня `name`. Текущее состояние сначала запоминается для «Отменить».
    pub fn restore_backup(&self, name: &str) -> Result<(), String> {
        self.ensure_backup_scope()?;
        if !Self::backup_day(name) {
            return Err("неверное имя копии".into());
        }
        let dir = self.data_dir.join("backups").join(name);
        if !std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
            return Err("копия не найдена".into());
        }
        Self::backup_counts(&dir)?;
        self.snapshot(&format!("восстановление копии от {}", name))?;
        for f in ["session.json", "settings.json", "journal.json"] {
            self.restore_component(&dir, f)?;
        }
        self.reload_from_disk();
        self.journal
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .ensure_readable()?;
        if self.restoring.load(Ordering::SeqCst) {
            return Err("сессию из копии не удалось восстановить".into());
        }
        Ok(())
    }

    fn undo_guard(&self) -> Result<std::fs::File, String> {
        let root = self.data_dir.join("backups");
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(".undo-publish.lock"))
            .map_err(|e| e.to_string())?;
        file.try_lock()
            .map_err(|e| format!("Другой процесс обновляет снимок для отмены: {e}"))?;
        Ok(file)
    }

    /// Вызывать только под undo_guard. Публикация прервалась между двумя
    /// rename: используем прежний снимок, а не незавершённый временный.
    fn recover_undo(&self) -> Result<bool, String> {
        let target = self.data_dir.join("undo");
        let root = self.data_dir.join("backups");
        let previous = root.join(".undo-previous");
        let stage = root.join(".undo-stage");
        let had_previous = previous.try_exists().map_err(|e| e.to_string())?;
        let staged = stage.try_exists().map_err(|e| e.to_string())?;
        if had_previous {
            if target.try_exists().map_err(|e| e.to_string())? {
                std::fs::remove_dir_all(&previous).map_err(|e| e.to_string())?;
            } else {
                std::fs::rename(&previous, &target).map_err(|e| e.to_string())?;
            }
        }
        if staged {
            std::fs::remove_dir_all(stage).map_err(|e| e.to_string())?;
        }
        Ok(had_previous || staged)
    }

    pub(in crate::engine) fn tidy_startup_undo(&self) -> Result<(), String> {
        let _lock = self.undo_guard()?;
        if !self.recover_undo()? {
            let path = self.data_dir.join("undo");
            if path.try_exists().map_err(|e| e.to_string())? {
                std::fs::remove_dir_all(path).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    /// Снимок перед удалением: «Отменить» возвращает именно это состояние.
    pub fn snapshot(&self, what: &str) -> Result<(), String> {
        self.ensure_backup_scope()?;
        if self.restoring.load(Ordering::SeqCst) {
            return Ok(());
        }
        {
            // Для восстановления из копии сохраняем даже нечитаемый исходный файл без изменений.
            let mut j = self.journal.lock().unwrap_or_else(|e| e.into_inner());
            if j.read_error.is_none() {
                j.save()?;
            }
        }
        self.try_save_session()?;
        let target = self.data_dir.join("undo");
        let backups = self.data_dir.join("backups");
        let _lock = self.undo_guard()?;
        self.recover_undo()?;
        let stage = backups.join(".undo-stage");
        let previous = backups.join(".undo-previous");
        std::fs::create_dir(&stage).map_err(|e| e.to_string())?;
        let result = (|| -> Result<(), String> {
            for name in Self::SAVED_FILES {
                if self
                    .data_dir
                    .join(name)
                    .try_exists()
                    .map_err(|e| e.to_string())?
                {
                    copy_component(&self.data_dir, &stage, name)
                        .map_err(|e| format!("Не удалось сделать копию {name} для отмены: {e}"))?;
                }
            }
            std::fs::write(stage.join("what.txt"), what)
                .map_err(|e| format!("Не удалось сохранить описание отмены: {e}"))?;
            let had_previous = target.try_exists().map_err(|e| e.to_string())?;
            if had_previous {
                std::fs::rename(&target, &previous).map_err(|e| e.to_string())?;
            }
            if let Err(e) = std::fs::rename(&stage, &target) {
                if had_previous {
                    std::fs::rename(&previous, &target).map_err(|err| format!(
                        "Не удалось вернуть предыдущую копию для отмены: {err}; копия оставлена в backups."
                    ))?;
                }
                return Err(e.to_string());
            }
            if had_previous {
                let _ = std::fs::remove_dir_all(previous);
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&stage);
        }
        result
    }

    /// Вернуть состояние до последнего удаления. Возвращает, что было отменено.
    pub fn undo(&self) -> Result<String, String> {
        self.ensure_backup_scope()?;
        let _lock = self.undo_guard()?;
        self.recover_undo()?;
        let dir = self.data_dir.join("undo");
        let what = std::fs::read_to_string(dir.join("what.txt"))
            .map_err(|_| "Отменять нечего".to_string())?;
        Self::backup_counts(&dir)?;
        #[cfg(not(feature = "journal-only"))]
        crate::engine::chat::store::check_undo(self)?;
        for f in ["journal.json", "session.json", "settings.json"] {
            self.restore_component(&dir, f)?;
        }
        self.reload_from_disk();
        self.journal
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .ensure_readable()?;
        if self.restoring.load(Ordering::SeqCst) {
            return Err("сессию из копии не удалось восстановить".into());
        }
        #[cfg(not(feature = "journal-only"))]
        crate::engine::chat::store::restore_undo(self)?;
        let _ = std::fs::remove_dir_all(&dir);
        Ok(what)
    }
}
