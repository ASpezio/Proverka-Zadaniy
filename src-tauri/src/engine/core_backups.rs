//! Ежедневные копии и отмена: проверка снимка, восстановление и откат.
use super::{
    now_s, settings, ymd, Core, Journal, Json, Ordering, Path, PathBuf, Workspace,
    CHAT_SEND_CONSENT_FILE,
};
use crate::engine::{file_lock::HeldFileLock, journal_store, json};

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
        let iso = name.len() == 10
            && name.bytes().enumerate().all(|(i, b)| {
                if i == 4 || i == 7 {
                    b == b'-'
                } else {
                    b.is_ascii_digit()
                }
            });
        if !iso {
            return false;
        }
        let year: u32 = name[..4].parse().unwrap_or(0);
        let month: u8 = name[5..7].parse().unwrap_or(0);
        let day: u8 = name[8..].parse().unwrap_or(0);
        let last = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if year.is_multiple_of(4)
                && (!year.is_multiple_of(100) || year.is_multiple_of(400)) =>
            {
                29
            }
            2 => 28,
            _ => 0,
        };
        year != 0 && (1..=last).contains(&day)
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
        let _lock = self.backup_publish_guard(".daily-publish.lock", "копию дня")?;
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
                // После сбоя могут остаться обе папки. До успешной публикации
                // держим хотя бы один проверенный экземпляр под именем previous.
                let interrupted_cleanup = previous.try_exists().map_err(err)?;
                if interrupted_cleanup && Self::backup_counts(&dir).is_err() {
                    Self::backup_counts(&previous)?;
                    fs::remove_dir_all(&dir).map_err(err)?;
                } else {
                    if interrupted_cleanup {
                        fs::remove_dir_all(&previous).map_err(err)?;
                    }
                    fs::rename(&dir, &previous).map_err(err)?;
                }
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
        let days: Vec<_> = Self::backup_days(&root)
            .into_iter()
            .filter(|p| p != &dir)
            .collect();
        for path in days.iter().take(days.len().saturating_sub(9)) {
            let _ = fs::remove_dir_all(path);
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
        // Имена пользовательских экспортов не принадлежат ротации. Текущую
        // копию защищаем отдельно: часы могли перевести назад.
        let mut old: Vec<PathBuf> = std::fs::read_dir(&dir)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                    .filter(|e| {
                        e.file_name()
                            .to_str()
                            .and_then(|n| n.strip_prefix("Проверка заданий "))
                            .and_then(|n| n.strip_suffix(".proverka"))
                            .is_some_and(Self::backup_day)
                    })
                    .map(|e| e.path())
                    .filter(|p| p != &dest)
                    .collect()
            })
            .unwrap_or_default();
        old.sort();
        for path in old.iter().take(old.len().saturating_sub(keep - 1)) {
            let _ = std::fs::remove_file(path);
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

    pub(in crate::engine) fn replace_journal_document_current(
        &self,
        doc: &Json,
    ) -> Result<(), String> {
        let path = self.data_dir.join("journal.json");
        let mut live = self.journal.lock().unwrap_or_else(|e| e.into_inner());
        live.ensure_readable()?;
        journal_store::save_typed(&path, doc, live.storage_revision, live.legacy_digest)?;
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

    fn backup_publish_guard(&self, name: &str, description: &str) -> Result<HeldFileLock, String> {
        let root = self.data_dir.join("backups");
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(name))
            .map_err(|e| e.to_string())?;
        HeldFileLock::exclusive(file)
            .map_err(|e| format!("Другой процесс обновляет {description}: {e}"))
    }

    fn undo_guard(&self) -> Result<HeldFileLock, String> {
        self.backup_publish_guard(".undo-publish.lock", "снимок для отмены")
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
        self.snapshot_scope(what, false)
    }

    /// Независимая операция журнала: снимок не содержит сессию проверки
    /// даже если оценивание запустится уже после этой правки.
    pub(in crate::engine) fn snapshot_journal(&self, what: &str) -> Result<(), String> {
        self.snapshot_scope(what, true)
    }

    pub(in crate::engine) fn journal_undo_token(&self) -> Option<String> {
        std::fs::read_to_string(self.data_dir.join("undo/journal-only")).ok()
    }

    /// Mark only the snapshot made by this process for this operation. Called
    /// under run_transition, including serialization with the grading finalizer.
    pub(in crate::engine) fn finish_journal_undo(
        &self,
        previous: Option<&str>,
    ) -> Result<(), String> {
        let _lock = self.undo_guard()?;
        let Some(token) = self.journal_undo_token() else {
            return Ok(());
        };
        if previous == Some(token.as_str())
            || !token.starts_with(&format!("{}:", std::process::id()))
        {
            return Ok(());
        }
        let journal = self.journal.lock().unwrap_or_else(|e| e.into_inner());
        let hash =
            crate::engine::operations::digest(journal.checked_document()?.to_string().as_bytes());
        crate::engine::vault::write_atomic(
            &self.data_dir.join("undo/journal-after"),
            hash.as_bytes(),
        )
        .map_err(|e| e.to_string())
    }

    fn snapshot_scope(&self, what: &str, journal_only: bool) -> Result<(), String> {
        self.ensure_backup_scope()?;
        if self.restoring.load(Ordering::SeqCst) {
            return Ok(());
        }
        {
            // Для восстановления из копии сохраняем даже нечитаемый исходный файл без изменений.
            let mut j = self.journal.lock().unwrap_or_else(|e| e.into_inner());
            if journal_only {
                j.ensure_readable()?;
            }
            if j.read_error.is_none() {
                j.save()?;
            }
        }
        if !journal_only {
            self.try_save_session()?;
        }
        let target = self.data_dir.join("undo");
        let backups = self.data_dir.join("backups");
        let _lock = self.undo_guard()?;
        self.recover_undo()?;
        let stage = backups.join(".undo-stage");
        let previous = backups.join(".undo-previous");
        std::fs::create_dir(&stage).map_err(|e| e.to_string())?;
        let result = (|| -> Result<(), String> {
            for name in Self::SAVED_FILES {
                if journal_only && name != "journal.json" {
                    continue;
                }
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
            if journal_only {
                let token = format!(
                    "{}:{}",
                    std::process::id(),
                    crate::engine::crypto::to_code(&crate::engine::crypto::random(10)?)
                );
                std::fs::write(stage.join("journal-only"), token).map_err(|e| e.to_string())?;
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
        if dir
            .join("journal-only")
            .try_exists()
            .map_err(|e| e.to_string())?
        {
            // A later attendance/grade change (including legacy auto-publication)
            // invalidates this one-step undo; never replace the submission session.
            if cfg!(feature = "checking-only") {
                return Err(crate::engine::edition::NEED_FULL.into());
            }
            let expected = std::fs::read_to_string(dir.join("journal-after")).map_err(|_| {
                "Операция журнала не была завершена. Автоматическая отмена недоступна.".to_owned()
            })?;
            let saved = crate::engine::vault::read_to_string(dir.join("journal.json"))
                .map_err(|e| e.to_string())?;
            let doc = Journal::parse_document(&saved)?;
            let mut j = self.journal.lock().unwrap_or_else(|e| e.into_inner());
            j.ensure_readable()?;
            let current =
                crate::engine::operations::digest(j.checked_document()?.to_string().as_bytes());
            if current != expected {
                return Err("После этой операции журнал изменился. Отмена могла бы затереть новые оценки или посещаемость.".into());
            }
            let path = self.data_dir.join("journal.json");
            journal_store::save_typed(&path, &doc, j.storage_revision, j.legacy_digest)?;
            *j = Journal::load(&self.data_dir);
            j.ensure_readable()?;
            let _ = std::fs::remove_dir_all(&dir);
            return Ok(what);
        }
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

#[cfg(test)]
mod backup_rotation_tests {
    use super::*;
    use crate::engine::{api, http::StdHttp};
    use std::{fs, sync::Arc};

    fn new_core(dir: &Path) -> Arc<Core> {
        Core::new(dir.into(), Arc::new(StdHttp), Arc::new(|_, _| {}))
    }

    fn backup_now(c: &Arc<Core>) -> Result<Json, String> {
        json::parse(&api::dispatch(c, "backup_now", "{}")?)
    }

    #[test]
    fn external_retention_leaves_named_exports_alone() {
        let home = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let c = new_core(home.path());
        let prefs = Json::obj().with(
            "settings",
            Json::obj().with(
                "backup",
                Json::obj()
                    .with("dir", outside.path().to_str().unwrap())
                    .with("keep", 1),
            ),
        );
        api::dispatch(&c, "set_settings", &prefs.to_string()).unwrap();
        let manual = outside
            .path()
            .join("Проверка заданий 000-архив семестра.proverka");
        let bad_date = outside.path().join("Проверка заданий 2000-02-31.proverka");
        let old = outside.path().join("Проверка заданий 2000-02-29.proverka");
        for entry in [&manual, &bad_date, &old] {
            fs::write(entry, b"example").unwrap();
        }
        #[cfg(unix)]
        let link = {
            let link = outside.path().join("Проверка заданий 2000-02-20.proverka");
            std::os::unix::fs::symlink(&manual, &link).unwrap();
            link
        };
        let result = backup_now(&c).unwrap();
        assert!(result.get("external_error").is_null(), "{result:?}");
        assert!(Path::new(result.get("external").as_str().unwrap()).is_file());
        assert!(!old.exists());
        assert_eq!(fs::read(manual).unwrap(), b"example");
        assert_eq!(fs::read(bad_date).unwrap(), b"example");
        #[cfg(unix)]
        assert!(fs::symlink_metadata(link).unwrap().is_symlink());
    }

    #[test]
    fn clock_rollback_keeps_the_snapshot_just_published() {
        let home = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let c = new_core(home.path());
        let prefs = Json::obj().with(
            "settings",
            Json::obj().with(
                "backup",
                Json::obj()
                    .with("dir", outside.path().to_str().unwrap())
                    .with("keep", 1),
            ),
        );
        api::dispatch(&c, "set_settings", &prefs.to_string()).unwrap();
        let root = home.path().join("backups");
        fs::create_dir_all(&root).unwrap();
        for n in 1..=10 {
            fs::create_dir(root.join(format!("2999-01-{n:02}"))).unwrap();
        }
        let future = outside.path().join("Проверка заданий 2999-01-01.proverka");
        fs::write(&future, b"example").unwrap();
        let reply = backup_now(&c).unwrap();
        let external = Path::new(reply.get("external").as_str().unwrap());
        assert!(external.is_file(), "reported a missing external backup");
        assert!(!future.exists());
        let day = external
            .file_stem()
            .unwrap()
            .to_str()
            .unwrap()
            .strip_prefix("Проверка заданий ")
            .unwrap();
        Core::backup_counts(&root.join(day)).unwrap();
        assert_eq!(Core::backup_days(&root).len(), 10);
    }

    #[test]
    fn interrupted_local_cleanup_does_not_block_next_backup() {
        let home = tempfile::tempdir().unwrap();
        let c = new_core(home.path());
        backup_now(&c).unwrap();
        let root = home.path().join("backups");
        let day = Core::backup_days(&root).pop().unwrap();
        let previous = root.join(format!(
            ".{}-previous",
            day.file_name().unwrap().to_str().unwrap()
        ));
        let copy_day = || {
            fs::create_dir(&previous).unwrap();
            for entry in fs::read_dir(&day).unwrap() {
                let entry = entry.unwrap();
                fs::copy(entry.path(), previous.join(entry.file_name())).unwrap();
            }
        };
        copy_day();
        // Остановка после публикации, но перед удалением предыдущего экземпляра.
        backup_now(&c).unwrap();
        assert!(!previous.exists());
        Core::backup_counts(&day).unwrap();

        // Если новый экземпляр повреждён, откат опирается на проверенный предыдущий.
        copy_day();
        fs::remove_file(day.join("journal.json")).unwrap();
        backup_now(&c).unwrap();
        assert!(!previous.exists());
        Core::backup_counts(&day).unwrap();

        // Другой процесс не должен удалить/переместить каталог во время публикации первого.
        let guard = c
            .backup_publish_guard(".daily-publish.lock", "копию дня")
            .unwrap();
        assert!(backup_now(&c).unwrap_err().contains("Другой процесс"));
        Core::backup_counts(&day).unwrap();
        drop(guard);
        backup_now(&c).unwrap();
    }
}
