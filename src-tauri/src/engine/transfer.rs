//! Экспорт и импорт всего, что есть в приложении, одним файлом .proverka (zip):
//! настройки (по желанию — без ключей API), работы и результаты проверки, журнал групп,
//! предметы и компетенции, кэш результатов, оформление и по желанию исходные файлы.
//! Так приложение переносится на другой компьютер или сохраняется целиком.

use super::core::{now_s, Core};
use super::json::{self, Json};
use super::zip::{ZipArchive, ZipWriter};
use std::path::{Path, PathBuf};

mod curriculum;
#[cfg(test)]
mod tests_curriculum;
#[cfg(test)]
mod sqlite_tests;

pub const KIND: &str = "proverka-export";

#[derive(Clone, Debug, Default)]
pub struct Parts {
    pub settings: bool,
    pub chat_history: bool,
    pub chat_files: bool,
    pub replace_chat_history: bool,
    pub curriculum: bool,
    /// Обновить совпадения, не удаляя записи, которых в пакете нет.
    pub update_curriculum: bool,
    pub keys: bool,
    /// Выбор для одного экспорта. Без него следуем настройке хранилища.
    pub encrypt: Option<bool>,
    pub session: bool,
    pub journal: bool,
    pub results: bool,
    pub looks: bool,
    pub files: bool,
    /// только эти работы (пути файлов); None — все
    pub works: Option<Vec<String>>,
    /// журнал только этих групп; None — все
    pub groups: Option<Vec<String>>,
    /// импорт: добавить к текущему (работы — по файлу, журнал — по группам), а не заменить всё
    pub merge: bool,
    /// импорт по частям: работы / журнал — добавить (true) или заменить (false); None — как `merge`
    pub merge_session: Option<bool>,
    pub merge_journal: Option<bool>,
    /// импорт: заменённое удалить с концами — без «Отменить» и с файлами, на которые больше ничего не ссылается
    pub wipe: bool,
}

impl Parts {
    /// Выбор пользователя в интерфейсе. В отличие от него полная резервная
    /// копия перед удалением сохраняет и данные недоступного модуля.
    pub fn user_selection(j: &Json) -> Parts {
        let mut parts = Self::from_json(j);
        if cfg!(feature = "journal-only") {
            parts.chat_history = false;
            parts.chat_files = false;
            parts.session = false;
            parts.results = false;
            parts.files = false;
            parts.keys = false;
        }
        if cfg!(feature = "checking-only") { parts.journal = false; }
        parts
    }

    pub fn from_json(j: &Json) -> Parts {
        let b = |k: &str, d: bool| j.get(k).bool_or(d);
        let list = |k: &str| if j.get(k).is_null() { None } else { Some(j.get(k).str_list()) };
        Parts {
            settings: b("settings", true),
            chat_history: !cfg!(feature="journal-only") && b("chat_history",false) && j.get("modes").get("chat_history").as_str()!=Some("skip"),
            chat_files: !cfg!(feature="journal-only") && b("chat_files",false),
            replace_chat_history: j.get("modes").get("chat_history").as_str()==Some("replace"),
            curriculum: b("curriculum", true),
            update_curriculum: j.get("modes").get("curriculum").as_str() == Some("replace"),
            keys: b("keys", false),
            encrypt: j.get("encrypt").as_bool(),
            session: b("session", true),
            journal: b("journal", true),
            results: b("results", true),
            looks: b("looks", true),
            files: b("files", false),
            works: list("works"),
            groups: list("groups"),
            merge: b("merge", false),
            merge_session: match j.get("modes").get("session").str_or("").as_str() { "merge" => Some(true), "replace" => Some(false), _ => None },
            merge_journal: match j.get("modes").get("journal").str_or("").as_str() { "merge" => Some(true), "replace" => Some(false), _ => None },
            wipe: b("wipe", false),
        }
    }
}

/// Снимок перед удалением. Копируем исходные файлы без открытия приложения,
/// миграции, очистки сессии или расшифрования.
#[allow(dead_code, reason = "Вход установщика Windows из Tauri отсутствует у devserver")]
pub fn backup_all(base: &str) -> Result<(), String> {
    let mut dirs = super::core::uninstall_data_dirs();
    if let Some(portable) = std::env::current_exe().ok().and_then(|exe| {
        let dir = exe.parent()?.join("Данные");
        dir.is_dir().then_some(dir)
    }) {
        if !dirs.iter().any(|(path, _)| path == &portable) {
            dirs.push((portable, false));
        }
    }
    let keys = super::vault::default_key_files();
    backup_snapshot(Path::new(base), &dirs, &keys).map_err(|e| e.to_string())
}

fn backup_snapshot(dest: &Path, dirs: &[(PathBuf, bool)], keys: &[PathBuf]) -> std::io::Result<()> {
    use std::fs;
    use std::io::{Error, ErrorKind};
    let parent = dest.parent().ok_or_else(|| Error::other("не указана папка копии"))?.canonicalize()?;
    let name = dest.file_name().ok_or_else(|| Error::other("не указано имя копии"))?;
    let dest = parent.join(name);
    let staging = parent.join(format!(".proverka-backup-{}-{}.tmp", std::process::id(), now_s()));
    match fs::symlink_metadata(&dest) {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        _ => return Err(Error::new(ErrorKind::AlreadyExists, "путь копии уже занят")),
    }
    for (source, _) in dirs {
        match source.canonicalize() {
            Ok(path) if parent.starts_with(&path) => return Err(Error::other("папка копии находится внутри папки данных")),
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    fs::create_dir(&staging)?;
    let result = (|| {
        let mut sources = String::new();
        for (i, (source, whole)) in dirs.iter().enumerate() {
            let folder = format!("Данные-{}", i + 1);
            let target = staging.join(&folder);
            if source.try_exists()? {
                let active = super::journal_store::active(source).map_err(Error::other)?;
                if cfg!(feature = "checking-only") && active {
                    return Err(Error::other("Для полной копии профиля SQLite используйте редакцию с журналом."));
                }
            }
            let copied = if *whole {
                copy_backup_entry(source, &target, true)?
            } else {
                fs::create_dir(&target)?;
                for name in super::core::DATA_ENTRIES {
                    if super::diagnostics::local_entry(std::ffi::OsStr::new(name)) || super::core::sqlite_physical(std::ffi::OsStr::new(name)) { continue; }
                    if *name == "journal.json" {
                        copy_backup_journal(&source.join(name), &target.join(name))?;
                        continue;
                    }
                    if !matches!(*name, super::core::CHAT_SEND_CONSENT_FILE | super::subject_runtime::EXECUTION_OPT_IN) {
                        copy_backup_entry(&source.join(name), &target.join(name), false)?;
                    }
                }
                true
            };
            if copied {
                if !target.join("data_dir.txt").exists() {
                    super::vault::write_atomic(&target.join("data_dir.txt"), source.to_string_lossy().as_bytes())?;
                }
                sources.push_str(&format!("{} — {}\n", folder, source.display()));
            }
        }
        let key_dir = staging.join("Ключи");
        fs::create_dir(&key_dir)?;
        for key in keys {
            if let Some(name) = key.file_name() {
                copy_backup_entry(key, &key_dir.join(name), false)?;
            }
        }
        sources.push_str("\nДля восстановления закройте приложение и скопируйте содержимое нужной папки «Данные-N» в НОВУЮ пустую папку данных. Журнал в копии переносимый (JSON); не накладывайте его поверх существующего профиля SQLite. Для действующего профиля используйте импорт .proverka. Если требуется файл ключа, укажите его при входе или возьмите копию из папки «Ключи».\n");
        super::vault::write_atomic(&staging.join("Состав копии.txt"), sources.as_bytes())?;
        fs::rename(&staging, &dest)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

/// Проверяем тот же regular-file/reparse-порог, что при копировании других файлов,
/// но читаем журнал через единый backend, а не физически копируем marker или WAL.
fn copy_backup_journal(source: &Path, dest: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(source) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Some(dir) = source.parent().filter(|p| p.is_dir()) {
                if super::journal_store::active(dir).map_err(std::io::Error::other)? {
                    return Err(std::io::Error::other("Журнал изменился в процессе копирования; повторите операцию."));
                }
            }
            Ok(())
        }
        Ok(meta) if plain_file(&meta) => super::journal_store::portable_snapshot(source, dest),
        Ok(_) => Err(std::io::Error::other("Нельзя копировать перенаправленный журнал")),
        Err(e) => Err(e),
    }
}

fn plain_file(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 { return false; }
    }
    meta.file_type().is_file()
}

fn copy_backup_entry(source: &Path, dest: &Path, profile_root: bool) -> std::io::Result<bool> {
    use std::fs;
    match fs::symlink_metadata(source) {
        Ok(meta) => {
            copy_backup_entry_with_meta(source, dest, meta, profile_root, !profile_root && source.file_name() == Some("backups".as_ref()))?;
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn copy_backup_entry_with_meta(source: &Path, dest: &Path, meta: std::fs::Metadata, profile_root: bool, backups_root: bool) -> std::io::Result<()> {
    use std::{fs, io};
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(io::Error::other(format!("путь перенаправлен: {}", source.display())));
        }
    }
    if meta.is_dir() {
        fs::create_dir(dest)?;
        if profile_root {
            copy_backup_journal(&source.join("journal.json"), &dest.join("journal.json"))?;
        }
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            if backups_root && matches!(entry.file_name().to_str(), Some(".undo-publish.lock" | ".daily-publish.lock")) { continue; }
            if profile_root && (super::diagnostics::local_entry(&entry.file_name())
                || super::core::sqlite_physical(&entry.file_name())) { continue; }
            if profile_root && entry.file_name() == "journal.json" { continue; }
            if profile_root && (entry.file_name() == super::core::CHAT_SEND_CONSENT_FILE
                || entry.file_name() == super::subject_runtime::EXECUTION_OPT_IN) { continue; }
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path)?;
            copy_backup_entry_with_meta(&path, &dest.join(entry.file_name()), metadata, false, profile_root && entry.file_name() == "backups")?;
        }
    } else if meta.is_file() {
        let mut input = fs::File::open(source)?;
        let mut output = fs::OpenOptions::new().write(true).create_new(true).open(dest)?;
        let bytes = io::copy(&mut input, &mut output)?;
        if bytes != meta.len() || input.metadata()?.modified()? != meta.modified()? {
            return Err(io::Error::other(format!("файл изменился при копировании: {}", source.display())));
        }
        output.set_modified(meta.modified()?)?;
        output.sync_all()?;
    } else {
        return Err(io::Error::other(format!("неподдерживаемый тип файла: {}", source.display())));
    }
    Ok(())
}

/// Перенос обычного профиля в другую папку: вызывается только под блокировками
/// ОБОИХ каталогов и после проверки, что ни в одном не выбран SQLite.
/// settings.json копируется последним: неполная «Данные» не включает portable.
pub(super) fn copy_legacy_profile(from: &Path, to: &Path) -> Result<usize, String> {
    use std::{fs, io};
    fn copy(from: &Path, to: &Path, backups_root: bool) -> io::Result<usize> {
        let meta = fs::symlink_metadata(from)?;
        if plain_file(&meta) {
            copy_backup_entry_with_meta(from, to, meta, false, false)?;
            return Ok(1);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 { return Err(io::Error::other("Путь перенаправлен")); }
        }
        if !meta.file_type().is_dir() { return Err(io::Error::other("Ожидалась обычная папка данных")); }
        fs::create_dir(to)?;
        let mut n = 0;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            if backups_root && matches!(entry.file_name().to_str(), Some(".undo-publish.lock" | ".daily-publish.lock")) { continue; }
            n += copy(&entry.path(), &to.join(entry.file_name()), false)?;
        }
        Ok(n)
    }
    let source = from.canonicalize().map_err(|e| e.to_string())?;
    let target = to.canonicalize().map_err(|e| e.to_string())?;
    if source.starts_with(&target) || target.starts_with(&source) {
        return Err("Исходная и новая папки данных не могут быть вложенными.".into());
    }
    let result = (|| -> io::Result<usize> {
        let mut n = 0;
        for entry in fs::read_dir(&source)? {
            let entry = entry?;
            let name = entry.file_name();
            if super::core::sqlite_physical(&name) || super::diagnostics::local_entry(&name)
                || matches!(name.to_str(), Some("moved_to.txt" | "data_dir.txt" | "settings.json"
                    | super::core::CHAT_SEND_CONSENT_FILE | super::subject_runtime::EXECUTION_OPT_IN)) { continue; }
            n += copy(&entry.path(), &target.join(&name), name == "backups")?;
        }
        super::vault::write_import_file(&target.join("data_dir.txt"), from.to_string_lossy().as_bytes(), false)?;
        // Не создаём settings.json в выбранной папке до полной записи и проверки файла.
        let settings = tempfile::Builder::new().prefix(".profile-settings-").tempdir_in(&target)?;
        n += copy(&source.join("settings.json"), &settings.path().join("settings.json"), false)?;
        fs::rename(settings.path().join("settings.json"), target.join("settings.json"))?;
        Ok(n)
    })();
    result.map_err(|e| format!("Перенос не завершён: {e}. Исходная папка не изменена. Для повторной попытки выберите пустую папку."))
}

/// Журнал только выбранных групп.
fn journal_only(doc: &Json, groups: &[String]) -> Json {
    let keep = |g: &str| groups.iter().any(|x| x == g);
    // В будущих секциях могут находиться записи других групп. Только
    // полный пакет имеет право переносить такие расширения без изменений.
    let mut out = Json::obj();
    if let Some(version) = doc.get("version").as_f64() { out.set("version",version); }
    if let Some(flag) = doc.get("variant_is_number").as_bool() { out.set("variant_is_number",flag); }
    for k in JOURNAL_BY_GROUP {
        let mut o = Json::obj();
        for (g, v) in doc.get(k).as_obj() {
            if keep(g) {
                o.set(g, v.clone());
            }
        }
        out.set(k, o);
    }
    out.set("groups", Json::Arr(doc.get("groups").as_arr().iter().filter(|g| keep(&g.get("name").str_or(""))).cloned().collect()));
    out.set("entries", Json::Arr(doc.get("entries").as_arr().iter().filter(|e| keep(&e.get("group").str_or(""))).cloned().collect()));
    // календарь семестров: общие периоды и периоды выбранных групп
    out.set(
        "semester_periods",
        Json::Arr(doc.get("semester_periods").as_arr().iter().filter_map(|p| {
            let mut period = super::journal::SemPeriod::from_json(p);
            if period.groups.is_empty() { period.groups = groups.to_vec(); }
            else { period.groups.retain(|g| keep(g)); }
            if period.groups.is_empty() { return None; }
            Some(period.to_json())
        }).collect()),
    );
    out
}

/// Части журнала, разложенные по группам (группа → …): переносятся и объединяются по группам.
const JOURNAL_BY_GROUP: [&str; 14] = ["unassigned_rules", "assigned_subjects", "attestation_history", "profile_names", "topics", "averages", "calcs", "assigned", "teams", "emails", "rosters", "lessons", "attendance", "aliases"];

/// Журнал из пакета — поверх текущего: группы из пакета заменяются, остальные остаются.
fn journal_merge(cur: &Json, inc: &Json, partial_groups: bool) -> Json {
    let inc_groups: Vec<String> = {
        let mut g: Vec<String> = inc.get("groups").as_arr().iter().map(|x| x.get("name").str_or("")).collect();
        for k in JOURNAL_BY_GROUP {
            g.extend(inc.get(k).as_obj().iter().map(|(k, _)| k.clone()));
        }
        g.extend(inc.get("entries").as_arr().iter().map(|e| e.get("group").str_or("")));
        g.sort();
        g.dedup();
        g
    };
    let ours = |g: &str| inc_groups.iter().any(|x| x == g);
    let mut out = if cur.is_null() { Json::obj() } else { cur.clone() };
    for k in JOURNAL_BY_GROUP {
        let mut o = Json::obj();
        for (g, v) in cur.get(k).as_obj() {
            if !ours(g) {
                o.set(g, v.clone());
            }
        }
        for (g, v) in inc.get(k).as_obj() {
            o.set(g, v.clone());
        }
        out.set(k, o);
    }
    let mut groups: Vec<Json> = cur.get("groups").as_arr().iter().filter(|g| !ours(&g.get("name").str_or(""))).cloned().collect();
    groups.extend(inc.get("groups").as_arr().iter().cloned());
    out.set("groups", Json::Arr(groups));
    let mut entries: Vec<Json> = cur.get("entries").as_arr().iter().filter(|e| !ours(&e.get("group").str_or(""))).cloned().collect();
    entries.extend(inc.get("entries").as_arr().iter().cloned());
    out.set("entries", Json::Arr(entries));
    let incoming = inc.get("semester_periods").as_arr();
    let mut per = Vec::new();
    if partial_groups {
        // Из адресного пакета нельзя заменять семестр всех остальных групп.
        // Старые пакеты могут содержать глобальный период с пустым groups.
        for old in cur.get("semester_periods").as_arr() {
            let prior = old.get("groups").str_list();
            if !prior.is_empty() && incoming.iter().any(|q| q.get("name") == old.get("name")) {
                let left: Vec<_> = prior.into_iter().filter(|g| !ours(g)
                    || incoming.iter().any(|q| ["name","start","end"].iter().all(|k| old.get(k) == q.get(k)) && {
                        let same = q.get("groups").str_list(); same.is_empty() || same.contains(g)
                    })).collect();
                if !left.is_empty() { let mut row = old.clone(); row.set("groups",left); per.push(row); }
            } else { per.push(old.clone()); }
        }
        for item in incoming {
            let mut include = item.get("groups").str_list();
            if include.is_empty() { include.clone_from(&inc_groups); }
            else { include.retain(|g| ours(g)); }
            if include.is_empty() { continue; }
            if let Some(same) = per.iter_mut().find(|p| ["name","start","end"].iter().all(|k| p.get(k) == item.get(k))) {
                let mut existing = same.get("groups").str_list();
                if !existing.is_empty() {
                    for g in include { if !existing.contains(&g) { existing.push(g); } }
                    same.set("groups",existing);
                }
            } else { let mut row = item.clone(); row.set("groups",include); per.push(row); }
        }
    } else {
        per.extend(cur.get("semester_periods").as_arr().iter().filter(|p| !incoming.iter().any(|q| q.get("name") == p.get("name"))).cloned());
        per.extend(incoming.iter().cloned());
    }
    out.set("semester_periods", Json::Arr(per));
    if out.get("version").is_null() {
        out.set("version", inc.get("version").clone());
    }
    out
}

/// Работы из пакета — к текущим: та же работа (файл) заменяется, новые добавляются.
fn session_merge(cur: &Json, inc: &Json) -> Json {
    let mut out = if cur.is_null() { Json::obj().with("version", 1) } else { cur.clone() };
    let inc_paths: Vec<String> = inc.get("works").as_arr().iter().map(|w| w.get("path").str_or("")).collect();
    let mut works: Vec<Json> = cur.get("works").as_arr().iter().filter(|w| !inc_paths.contains(&w.get("path").str_or(""))).cloned().collect();
    works.extend(inc.get("works").as_arr().iter().cloned());
    out.set("works", Json::Arr(works));
    let mut tasks: Vec<Json> = cur.get("tasks").as_arr().to_vec();
    for t in inc.get("tasks").as_arr() {
        if !tasks.iter().any(|x| x.get("path").str_or("") == t.get("path").str_or("")) {
            tasks.push(t.clone());
        }
    }
    out.set("tasks", Json::Arr(tasks));
    out
}

/// Только явные ссылки сессии, в том числе на временно недоступные файлы.
/// Отзыв, путь внутри ответа модели или пожелание преподавателя не являются вложениями.
pub(super) fn session_paths(session: &Json) -> Result<Vec<&str>, String> {
    let mut paths = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for section in ["tasks", "works"] {
        let Json::Arr(items) = session.get(section) else {
            return Err(format!("В session.json повреждён раздел «{section}»"));
        };
        for item in items {
            let sources = match item.get("sources") {
                Json::Null => &[][..],
                Json::Arr(list) => list.as_slice(),
                _ => return Err(format!("В session.json повреждены вложения раздела «{section}»")),
            };
            for value in std::iter::once(item.get("path")).chain(sources) {
                let path = value.as_str().filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| format!("В session.json не указан путь в разделе «{section}»"))?;
                if seen.insert(path) {
                    paths.push(path);
                }
            }
        }
    }
    Ok(paths)
}

/// ZIP без сжатия: не выдаём за успешную копию то, что не сможет прочесть наш импортёр.
struct Package {
    zip: ZipWriter,
    names: std::collections::HashSet<String>,
    bytes: usize,
}

impl Package {
    fn new() -> Self {
        Self { zip: ZipWriter::new(), names: Default::default(), bytes: 22 }
    }

    fn add(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        import_path(name)?;
        if data.len() > super::zip::MAX_ENTRY {
            return Err(format!("Файл «{name}» превышает лимит 128 МиБ"));
        }
        // Вместе с локальным и центральным заголовками, именами и запасом под PVP1.
        self.bytes += 30 + 46 + name.len() * 2 + data.len();
        if self.bytes + 48 > super::zip::MAX_ARCHIVE || self.names.len() >= u16::MAX as usize {
            return Err(format!("Лимит пакета превышен на «{name}» (512 МиБ или 65 535 записей). Выберите меньше данных."));
        }
        if !self.names.insert(name.to_lowercase()) {
            return Err(format!("Повторяется имя файла в пакете: «{name}»"));
        }
        self.zip.add(name, data);
        Ok(())
    }
}

fn read_component(path: &Path) -> Result<Vec<u8>, String> {
    super::vault::read_document(path).map_err(|e| format!("Не удалось прочитать «{}»: {e}", path.display()))
}

fn add_dir(z: &mut Package, dir: &Path, prefix: &str, groups: Option<&[String]>,
           originals: &std::collections::HashSet<PathBuf>) -> Result<usize, String> {
    let mut n = 0;
    let err = |e| format!("Не удалось прочитать папку «{}»: {e}", dir.display());
    let meta = match std::fs::symlink_metadata(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        result => result.map_err(err)?,
    };
    if !meta.is_dir() {
        return Err(format!("Недоступна папка «{}»", dir.display()));
    }
    for entry in std::fs::read_dir(dir).map_err(err)? {
        let entry = entry.map_err(err)?;
        let p = entry.path();
        // Вспомогательные разделы не должны повторно упаковывать сами работы.
        if originals.contains(&p) {
            continue;
        }
        let name = format!("{}/{}", prefix, entry.file_name().to_string_lossy());
        let kind = entry.file_type().map_err(|e| format!("Не удалось прочитать «{}»: {e}", p.display()))?;
        if kind.is_dir() {
            import_path(&name)?;
            n += add_dir(z, &p, &name, groups, originals)?;
        } else {
            if !kind.is_file() {
                return Err(format!("Ожидается обычный файл: «{}»", p.display()));
            }
            let bytes = read_component(&p)?;
            if let Some(groups) = groups {
                let first = std::str::from_utf8(&bytes).ok().and_then(|s| s.lines().next())
                    .and_then(|l| json::parse(l).ok())
                    .ok_or_else(|| format!("Не удалось прочитать запись архива «{}»", p.display()))?;
                if !groups.contains(&first.get("group").str_or("")) {
                    continue;
                }
            }
            z.add(&name, &bytes)?;
            n += 1;
        }
    }
    Ok(n)
}

/// Собрать файл экспорта.
/// Ход долгой операции для окна состояния: (что делается, сделано, всего).
fn busy(core: &Core, msg: &str, done: usize, total: usize) {
    (core.emit)("busy", Json::obj().with("msg", msg).with("done", done).with("total", total).to_string());
}

pub fn export(core: &Core, dest: &str, parts: &Parts) -> Result<Json, String> {
    export_inner(core, dest, parts, false)
}

pub fn export_backup(core: &Core, dest: &str, parts: &Parts) -> Result<Json, String> {
    export_inner(core, dest, parts, true)
}

fn export_inner(core: &Core, dest: &str, parts: &Parts, automatic: bool) -> Result<Json, String> {
    if dest.trim().is_empty() {
        return Err("Не выбран файл".into());
    }
    if !automatic && parts.chat_history && !core.checking_enabled() {
        return Err("История диалогов доступна только в режиме проверки.".into());
    }
    if (parts.session || parts.journal || parts.results || parts.curriculum || parts.chat_history) && super::vault::is_locked_in(&core.data_dir) {
        return Err("откройте хранилище перед экспортом данных".into());
    }
    if parts.journal { core.ensure_backup_scope()?; }
    busy(core, "Сохраняю текущие данные", 0, 0);
    if parts.session {
        core.ensure_loaded().map_err(|e| format!("Не удалось сохранить session.json: {e}"))?;
        core.try_save_session().map_err(|e| format!("session.json: {e}"))?;
    }
    if parts.journal {
        core.journal.lock().unwrap_or_else(|e| e.into_inner()).save()?;
    }
    if parts.settings || parts.looks {
        core.try_save_settings()?;
    }
    let dd = core.data_dir.clone();
    let dd_s = dd.to_string_lossy().to_string();
    let mut z = Package::new();
    let originals = {
        let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
        ws.tasks.iter().map(|t| PathBuf::from(&t.path))
            .chain(ws.works.iter().flat_map(|w| std::iter::once(&w.path).chain(&w.sources).map(PathBuf::from)))
            .collect::<std::collections::HashSet<_>>()
    };
    let mut files: Vec<Json> = Vec::new();
    let mut counts = Json::obj();
    let settings = (parts.curriculum || parts.settings || parts.looks).then(|| {
        let mut st = core.settings();
        if !automatic && !super::edition::FULL { super::edition::filter_patch(&mut st); }
        st
    });
    #[cfg(not(feature="journal-only"))]
    if parts.chat_history {
        let data=super::chat::store::package_export(core,parts.works.as_deref(),parts.groups.as_deref(),parts.chat_files)?;
        counts.set("chat_history",data.get("threads").as_arr().len());
        z.add("chat-history.json",data.to_string().as_bytes())?;
    }
    if parts.curriculum {
        let data = curriculum::export_section(core, settings.as_ref().unwrap(), parts);
        curriculum::validate(&data)?;
        for (k, n) in curriculum::counts(&data) {
            counts.set(k, n);
        }
        z.add("curriculum.json", data.to_string().as_bytes())?;
    }
    if parts.settings || parts.looks {
        let mut st = settings.unwrap();
        curriculum::remove_from(&mut st);
        super::settings::discard_protected_credentials(&mut st);
        if !parts.keys {
            st = super::settings::public(&st);
        }
        if !parts.settings {
            // только оформление
            let mut only = Json::obj();
            for k in ["theme", "look_style", "font_ui", "font_head", "font_size", "custom_themes", "custom_styles", "custom_fonts", "sound", "sound_pack", "sound_volume", "animations"] {
                if !st.get(k).is_null() {
                    only.set(k, st.get(k).clone());
                }
            }
            st = only;
        }
        z.add("settings.json", st.to_string().as_bytes())?;
    }
    if parts.session {
        let text = super::vault::read_to_string(dd.join("session.json"))
            .map_err(|e| format!("Не удалось прочитать session.json: {e}"))?;
        let mut sess = json::parse(&text).map_err(|e| format!("Повреждён session.json: {e}"))?;
        session_paths(&sess)?;
        if parts.works.is_some() || parts.groups.is_some() {
            // Именованные фильтры могут содержать фамилии невыбранных студентов.
            sess.remove("review_presets");
        }
        if let Some(only) = &parts.works {
            let ws: Vec<Json> = sess.get("works").as_arr().iter().filter(|w| only.contains(&w.get("path").str_or(""))).cloned().collect();
            if let Some(missing) = only.iter().find(|p| !ws.iter().any(|w| w.get("path").as_str() == Some(p.as_str()))) {
                return Err(format!("Работа «{missing}» больше не в списке. Повторите выбор."));
            }
            sess.set("works", Json::Arr(ws));
        }
        // Одна и та же граница для Moodle, imported, заданий из фото и внешних документов.
        if parts.files {
            let paths = session_paths(&sess)?;
            let total = paths.len();
            for (i, p) in paths.into_iter().enumerate() {
                if i % 5 == 0 {
                    busy(core, &format!("Добавляю файлы работ: {i} из {total}"), i, total);
                }
                let path = Path::new(p);
                let bytes = read_component(path)?;
                let entry = match path.strip_prefix(&dd) {
                    Ok(rel) if ["moodle", "tasks_text", "pages"].iter().any(|dir| rel.starts_with(dir)) => {
                        format!("data/{}", rel.to_string_lossy().replace('\\', "/"))
                    }
                    _ => {
                        // Сохраняем папку и имя, не наращивая imported/… с каждым переносом.
                        let parent = path.parent().and_then(Path::file_name).and_then(|s| s.to_str()).unwrap_or("_");
                        format!("files/{:04}/{}/{}", i + 1, parent, super::core::file_name(p))
                    }
                };
                z.add(&entry, &bytes)?;
                let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
                files.push(Json::obj().with("orig", p).with("entry", entry).with("mtime", mtime));
            }
            // Only explicitly included works and only packs with originals carry
            // OCR input pixels. The session itself contains content references.
            for name in super::photo_edit::refs(&sess)? {
                let b=read_component(&dd.join("pages").join(name))?;
                super::photo_edit::verify(name,&b)?;
                z.add(&format!("prepared/{name}"),&b)?;
            }
        }
        z.add("session.json", sess.to_string().as_bytes())?;
        counts.set("tasks", sess.get("tasks").as_arr().len());
        counts.set("works", sess.get("works").as_arr().len());
        counts.set("files", files.len());
    }
    if parts.journal {
        busy(core, "Добавляю журнал и архив", 0, 0);
        let text = super::journal_store::read(&dd.join("journal.json")).map_err(|e| format!("Не удалось открыть журнал: {e}"))?;
        let mut journal = super::journal::Journal::parse_document(&text)?;
        if let Some(g) = &parts.groups {
            journal = journal_only(&journal, g);
        }
        z.add("journal.json", journal.pretty().as_bytes())?;
        counts.set("journal", journal.get("entries").as_arr().len());
    }
    if parts.journal && (automatic || !cfg!(feature = "journal-only")) {
        // Сверка с оценками преподавателя и архив прошлых лет — часть истории журнала.
        let calibration = dd.join("calibration.json");
        if parts.groups.is_none() && !originals.contains(&calibration) && calibration.try_exists().map_err(|e| format!("calibration.json: {e}"))? {
            z.add("data/calibration.json", &read_component(&calibration)?)?;
        }
        counts.set("archive", add_dir(&mut z, &dd.join("archive"), "data/archive", parts.groups.as_deref(), &originals)?);
    }
    // Кэш результатов не разложен по группам — только при выгрузке всех работ.
    if parts.results && parts.works.is_none() {
        counts.set("results", add_dir(&mut z, &dd.join("results"), "data/results", None, &originals)?);
    }
    if parts.looks {
        counts.set("fonts", add_dir(&mut z, &dd.join("fonts"), "data/fonts", None, &originals)?);
    }
    let manifest = Json::obj()
        .with("type", KIND)
        .with("version", 1)
        .with("created", now_s())
        .with("app", env!("CARGO_PKG_VERSION"))
        .with("data_dir", dd_s.as_str())
        .with(
            "parts",
            Json::obj()
                .with("settings", parts.settings)
                .with("curriculum", parts.curriculum)
                .with("chat_history", !cfg!(feature="journal-only") && parts.chat_history)
                .with("keys", parts.keys && parts.settings)
                .with("session", parts.session)
                .with("journal", parts.journal)
                .with("results", parts.results && parts.works.is_none())
                .with("looks", parts.looks)
                .with("files", parts.session && parts.files)
                .with("journal_partial", parts.groups.is_some())
                .with("partial", parts.works.is_some() || parts.groups.is_some()),
        )
        .with("counts", counts.clone())
        .with("files", Json::Arr(files));
    z.add("manifest.json", manifest.to_string().as_bytes())?;
    busy(core, "Упаковываю", 0, 0);
    let mut bytes = z.zip.finish();
    ZipArchive::open(&bytes).map_err(|e| format!("Не удалось проверить пакет: {e}"))?;
    // Автокопии всегда следуют настройке хранилища. Ключи нельзя сохранить открыто.
    let vault_on = super::vault::is_on_in(&core.data_dir);
    let encrypted = (parts.settings && parts.keys)
        || if automatic { vault_on } else { parts.encrypt.unwrap_or(vault_on) };
    let mut package_code = String::new();
    if encrypted {
        busy(core, "Шифрую", 0, 0);
        let code = if automatic {
            super::vault::recovery_code_in(&core.data_dir)?
        } else {
            package_code = super::vault::new_pack_code()?;
            package_code.clone()
        };
        bytes = super::vault::seal_pack(&code, &bytes)?;
    }
    busy(core, "Записываю файл", 0, 0);
    super::vault::write_import_file(Path::new(dest), &bytes, false)
        .map_err(|e| format!("не удалось сохранить: {}", e))?;
    Ok(Json::obj().with("path", dest).with("bytes", bytes.len()).with("counts", counts)
        .with("encrypted", encrypted).with("package_code", package_code))
}

/// Содержимое пакета: зашифрованный — кодом. Без кода — ошибка «PACK_CODE».
fn pack_bytes(path: &str, code: impl FnOnce() -> Result<String, String>) -> Result<Vec<u8>, String> {
    let data = super::zip::read_file(path)?;
    if super::vault::is_pack(&data) {
        super::vault::check_pack_size(&data)?;
        let code = code()?;
        if code.trim().is_empty() {
            return Err("PACK_CODE".into());
        }
        // «PACK_CODE» — интерфейс попросит файл ключа или код
        return super::vault::open_pack(&code, &data).map_err(|_| "PACK_CODE: код не подошёл — введите код пакета или используйте ключ исходного хранилища для прежнего экспорта или автокопии".to_string());
    }
    Ok(data)
}

/// Что лежит в файле экспорта.
pub fn inspect(path: &str, code: impl FnOnce() -> Result<String, String>) -> Result<Json, String> {
    let data = pack_bytes(path, code)?;
    let z = ZipArchive::open(&data)?;
    let mut m = manifest(&z)?;
    let new_section = m.get("parts").get("curriculum").bool_or(z.names().contains(&"curriculum.json"));
    let legacy = m.get("parts").get("curriculum").is_null()
        && !new_section && archive_parts(&m, &z).settings;
    let legacy_settings = if legacy { read_settings(&z, &m)? } else { None };
    let section = read_curriculum(&z, &m, legacy_settings.as_ref())?;
    let mut parts = m.get("parts").clone();
    if !matches!(parts, Json::Obj(_)) { parts = Json::obj(); }
    parts.set("curriculum", section.is_some());
    parts.set("chat_history", !cfg!(feature="journal-only") && archive_parts(&m,&z).chat_history);
    m.set("parts", parts);
    if let Some(section) = section {
        let mut counts = m.get("counts").clone();
        if !matches!(counts, Json::Obj(_)) { counts = Json::obj(); }
        for (k, n) in curriculum::counts(&section) {
            counts.set(k, n);
        }
        m.set("counts", counts);
    }
    Ok(m)
}

fn manifest(z: &ZipArchive<'_>) -> Result<Json, String> {
    let m = z.read_string("manifest.json").and_then(|t| json::parse(&t).ok()).ok_or("В файле нет описания (manifest.json) — это не экспорт приложения")?;
    if m.get("type").str_or("") != KIND {
        return Err("Это не файл экспорта «Проверки заданий»".into());
    }
    Ok(m)
}

fn import_path(name: &str) -> Result<PathBuf, String> {
    super::zip::relative_path(name).ok_or_else(|| format!("недопустимый путь в пакете переноса: «{}»", name))
}

fn work_entry(name: &str, folder: &str) -> Result<PathBuf, String> {
    if !name.starts_with("data/") && !name.starts_with("files/") {
        return Err("файл работы находится вне раздела файлов пакета".into());
    }
    if !name.contains('/') || name.ends_with('/') {
        return Err("в манифесте указан каталог вместо файла".into());
    }
    Ok(Path::new("imported").join(folder).join(import_path(name)?))
}

/// Каждый существующий компонент проверяется до создания следующего.
fn import_target(root: &Path, relative: &Path, create: bool) -> Result<PathBuf, String> {
    use std::{fs, io::ErrorKind, path::Component};
    let mut target = root.to_path_buf();
    let mut components = relative.components().peekable();
    while let Some(Component::Normal(name)) = components.next() {
        target.push(name);
        let last = components.peek().is_none();
        match fs::symlink_metadata(&target) {
            Ok(meta) => {
                let redirected = meta.file_type().is_symlink();
                #[cfg(windows)]
                let redirected = {
                    use std::os::windows::fs::MetadataExt;
                    redirected || meta.file_attributes() & 0x400 != 0
                };
                if redirected || (if last { !meta.is_file() } else { !meta.is_dir() }) {
                    return Err(format!("небезопасный путь назначения: {}", target.display()));
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                if create && !last {
                    fs::create_dir(&target).map_err(|e| e.to_string())?;
                }
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    if target != root.join(relative) || target == root {
        return Err("путь находится вне папки импорта".into());
    }
    Ok(target)
}

fn write_import(root: &Path, relative: &Path, bytes: &[u8], sealed: bool) -> Result<PathBuf, String> {
    let target = import_target(root, relative, true)?;
    // Временный файл создаётся с уникальным именем. Замена назначения не меняет
    // содержимое существующих жёстких ссылок на него.
    super::vault::write_import_file(&target, bytes, sealed).map_err(|e| e.to_string())?;
    Ok(target)
}

fn remap_session(
    mut session: Json,
    files: &std::collections::HashMap<String, PathBuf>,
    known: &std::collections::HashSet<String>,
) -> Result<Json, String> {
    let path = |value: &Json| -> Result<String, String> {
        let value = value.as_str().filter(|s| !s.is_empty()).ok_or("в сессии пакета отсутствует путь к файлу")?;
        if let Some(target) = files.get(value) {
            return Ok(target.to_string_lossy().into_owned());
        }
        // Экспорт без внешних файлов совместим с уже открытой локальной сессией.
        if known.contains(value) {
            return Ok(value.to_string());
        }
        Err(format!("файл «{}» отсутствует в пакете и в текущей сессии", super::core::file_name(value)))
    };
    if session.is_null() || matches!(&session, Json::Obj(fields) if fields.is_empty()) {
        session = Json::obj().with("version", 1).with("tasks", Json::arr()).with("works", Json::arr());
    }
    for section in ["tasks", "works"] {
        let Json::Arr(items) = session.get(section) else {
            return Err(format!("неверный раздел сессии «{}»", section));
        };
        let mut mapped = Vec::with_capacity(items.len());
        for item in items {
            let mut item = item.clone();
            item.set("path", path(item.get("path"))?);
            if let Json::Arr(sources) = item.get("sources") {
                let sources = sources.iter().map(&path).collect::<Result<Vec<_>, _>>()?;
                item.set("sources", sources);
            }
            mapped.push(item);
        }
        session.set(section, Json::Arr(mapped));
    }
    Ok(session)
}

fn check_count(manifest: &Json, key: &str, actual: usize) -> Result<(), String> {
    // Старые пакеты не имели полной сводки.
    let count = manifest.get("counts").get(key);
    if !count.is_null() && count.as_f64() != Some(actual as f64) {
        return Err(format!("Неполный пакет: «{key}», заявлено {}, найдено {actual}", count.str_or("?")));
    }
    Ok(())
}

fn checked_entry(z: &ZipArchive<'_>, name: &str) -> Result<Vec<u8>, String> {
    z.read_exact(name).ok_or_else(|| format!("В пакете отсутствует или повреждён файл «{name}»"))
}

// Для отсутствующих флагов в старых манифестах определяем наличие
// раздела по ZIP, не по умолчанию выбора пользователя.
fn archive_parts(m: &Json, z: &ZipArchive<'_>) -> Parts {
    let p = m.get("parts");
    let names = z.names();
    let file = |flag, name| p.get(flag).bool_or(names.contains(&name));
    Parts {
        settings: file("settings", "settings.json"),
        chat_history: !cfg!(feature="journal-only") && file("chat_history", "chat-history.json"),
        looks: file("looks", "settings.json"),
        session: file("session", "session.json"),
        journal: file("journal", "journal.json"),
        files: p.get("files").bool_or(false),
        results: p.get("results").bool_or(names.iter().any(|n| n.starts_with("data/results/"))),
        ..Default::default()
    }
}

fn read_object(z: &ZipArchive<'_>, name: &str) -> Result<Json, String> {
    let text = String::from_utf8(checked_entry(z, name)?).map_err(|_| format!("Повреждён {name}"))?;
    let data = json::parse(&text).map_err(|e| format!("Повреждён {name}: {e}"))?;
    if !matches!(data, Json::Obj(_)) {
        return Err(format!("Повреждён {name}"));
    }
    Ok(data)
}

fn read_settings(z: &ZipArchive<'_>, m: &Json) -> Result<Option<Json>, String> {
    let p = m.get("parts");
    if p.get("settings").bool_or(false) || p.get("looks").bool_or(false)
        || z.names().contains(&"settings.json")
    {
        read_object(z, "settings.json").map(Some)
    } else {
        Ok(None)
    }
}

fn read_curriculum(z: &ZipArchive<'_>, m: &Json, old: Option<&Json>) -> Result<Option<Json>, String> {
    let flag = m.get("parts").get("curriculum");
    if flag.bool_or(z.names().contains(&"curriculum.json")) {
        let data = read_object(z, "curriculum.json")?;
        curriculum::validate(&data)?;
        for (k, n) in curriculum::counts(&data) { check_count(m, k, n)?; }
        return Ok(Some(curriculum::section(&data)));
    }
    if flag.is_null() {
        if let Some(data) = old.map(curriculum::section).filter(curriculum::has_data) {
            curriculum::validate(&data)?;
            return Ok(Some(data));
        }
    }
    Ok(None)
}

/// Импорт выбранных частей. Текущее состояние запоминается — «Отменить» вернёт его.
pub fn import(core: &Core, path: &str, want: Parts, code: impl FnOnce() -> Result<String, String>) -> Result<Json, String> {
    if want.chat_history && !core.checking_enabled(){
        return Err("История диалогов доступна только в режиме проверки.".into());
    }
    busy(core, "Открываю файл переноса", 0, 0);
    let data = pack_bytes(path, code)?;
    let z = ZipArchive::open(&data)?;
    let m = manifest(&z)?;
    let has = archive_parts(&m, &z);
    #[cfg(not(feature="journal-only"))]
    let incoming_chat=if want.chat_history && has.chat_history {
        if super::vault::is_locked_in(&core.data_dir){return Err("Откройте хранилище перед импортом диалогов".into())}
        let doc=read_object(&z,"chat-history.json")?;
        super::chat::store::validate_bundle(&doc)?;
        check_count(&m,"chat_history",doc.get("threads").as_arr().len())?;
        Some(doc)
    }else{None};
    let dd = core.data_dir.clone();
    let folder = super::crypto::to_code(&super::crypto::random(10)?);
    let sections = [
        ("archive", want.journal && has.journal),
        ("results", want.results && has.results),
        ("fonts", want.looks && has.looks),
    ];
    let mut bundled = Vec::new();
    let mut prepared = Vec::new();
    let session = if want.session && has.session {
        use std::collections::{HashMap, HashSet};
        let mut files = HashMap::new();
        let mut destinations = HashSet::new();
        for f in m.get("files").as_arr() {
            let name = f.get("entry").str_or("");
            let orig = f.get("orig").str_or("");
            let relative = work_entry(&name, &folder)?;
            let target = import_target(&dd, &relative, false)?;
            if !destinations.insert(name.to_lowercase()) || orig.is_empty() || files.insert(orig, target).is_some() {
                return Err("в манифесте повторяется файл работы".into());
            }
            bundled.push((name, relative, f.get("mtime").f64_or(0.0) as u64));
        }
        check_count(&m, "files", files.len())?;
        let known = if has.files {
            // Полный пакет проверяем независимо от содержимого текущей папки.
            HashSet::new()
        } else {
            let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
            ws.tasks.iter().map(|t| t.path.clone())
                .chain(ws.works.iter().flat_map(|w| std::iter::once(w.path.clone()).chain(w.sources.iter().cloned())))
                .collect::<HashSet<_>>()
        };
        let text = String::from_utf8(checked_entry(&z, "session.json")?).map_err(|_| "Повреждён session.json")?;
        let doc = json::parse(&text).map_err(|e| format!("Повреждён session.json: {e}"))?;
        let paths = session_paths(&doc)?;
        check_count(&m, "tasks", doc.get("tasks").as_arr().len())?;
        check_count(&m, "works", doc.get("works").as_arr().len())?;
        if has.files {
            if let Some(p) = paths.iter().find(|p| !files.contains_key(**p)) {
                return Err(format!("В полной копии не хватает файла «{p}»"));
            }
        }
        if has.files {
            for name in super::photo_edit::refs(&doc)? {
                let entry=format!("prepared/{name}"); let b=checked_entry(&z,&entry)?;
                super::photo_edit::verify(name,&b)?;
                let dest=Path::new("pages").join(name);
                import_target(&dd,&dest,false)?;
                prepared.push((entry,dest));
            }
        }
        let session = remap_session(doc, &files, &known)?;
        // Проверяем все записи и CRC до снимка и до первой записи на диск.
        for (name, _, _) in &bundled {
            checked_entry(&z, name)?;
        }
        Some(session)
    } else {
        None
    };
    for (section, selected) in sections {
        if !selected {
            continue;
        }
        let prefix = format!("data/{}/", section);
        let mut count = 0;
        for name in z.names().into_iter().filter(|name| name.starts_with(&prefix) && !name.ends_with('/')) {
            let rel = import_path(name.strip_prefix("data/").unwrap_or_default())?;
            import_target(&dd, &rel, false)?;
            checked_entry(&z, name)?;
            count += 1;
        }
        check_count(&m, section, count)?;
    }
    let ordinary_settings = (want.settings && has.settings) || (want.looks && has.looks);
    let legacy_curriculum = want.curriculum && has.settings && m.get("parts").get("curriculum").is_null()
        && !z.names().contains(&"curriculum.json");
    let mut incoming_settings = if ordinary_settings || legacy_curriculum {
        read_settings(&z, &m)?
    } else {
        None
    };
    let incoming_curriculum = if want.curriculum {
        read_curriculum(&z, &m, if legacy_curriculum { incoming_settings.as_ref() } else { None })?
    } else { None };
    if !ordinary_settings {
        incoming_settings = None;
    }
    // В старых пакетах без флага journal могут быть только работы.
    let journal_present = m.get("parts").get("journal").bool_or(z.names().contains(&"journal.json"));
    let incoming_journal = if want.journal && has.journal && journal_present {
        let text = String::from_utf8(checked_entry(&z, "journal.json")?).map_err(|_| "Повреждён journal.json")?;
        let doc = super::journal::Journal::parse_document(&text)?;
        check_count(&m, "journal", doc.get("entries").as_arr().len())?;
        if z.names().contains(&"data/calibration.json") {
            checked_entry(&z, "data/calibration.json")?;
        }
        Some(doc)
    } else {
        None
    };
    if incoming_curriculum.is_some() {
        if super::vault::is_locked_in(&dd) {
            return Err("Откройте хранилище перед импортом учебных данных".into());
        }
        if session.is_none() {
            core.ensure_loaded()?;
        }
        if incoming_journal.is_none() {
            core.journal.lock().unwrap_or_else(|e| e.into_inner()).ensure_readable()?;
        }
    }
    let save_settings = incoming_settings.is_some() || incoming_curriculum.is_some();
    if save_settings {
        import_target(&dd, Path::new("settings.json"), false)?;
        // Снимку нужен и файл настроек пустого профиля: Отменить должно
        // вернуть пустой справочник после импорта только учебных данных.
        core.try_save_settings()?;
    }
    if incoming_journal.is_some() {
        import_target(&dd, Path::new("journal.json"), false)?;
        super::journal_store::active(&dd)?;
    }
    core.ensure_backup_scope()?;
    core.forget_chat_send_consent()?;
    #[cfg(not(feature = "journal-only"))]
    if incoming_settings.is_some() && core.checking_enabled() {
        super::subject_runtime::write_consent(&core.data_dir, false)?;
    }
    core.snapshot("импорт из файла")?;
    let mut done: Vec<&str> = Vec::new();
    // Файлы работ всегда изолируются в новой папке импорта.
    if let Some(session) = session {
        for (entry,relative) in prepared {
            let b=checked_entry(&z,&entry)?;write_import(&dd,&relative,&b,true)?;
        }
        let total = bundled.len();
        for (i, (name, rel, mt)) in bundled.into_iter().enumerate() {
            if i % 5 == 0 {
                busy(core, &format!("Распаковываю файлы работ: {} из {}", i, total), i, total);
            }
            let bytes = checked_entry(&z, &name)?;
            let target = write_import(&dd, &rel, &bytes, true)?;
            if let Some(time) = std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(mt)).filter(|_| mt > 0) {
                if let Ok(file) = std::fs::OpenOptions::new().write(true).open(&target) {
                    let _ = file.set_modified(time);
                }
            }
        }
        let session = if want.merge_session.unwrap_or(want.merge) {
            let text = super::vault::read_to_string(dd.join("session.json")).map_err(|e| format!("session.json: {e}"))?;
            let current = json::parse(&text).map_err(|e| format!("session.json: {e}"))?;
            session_paths(&current)?;
            session_merge(&current, &session)
        } else {
            session
        };
        write_import(&dd, Path::new("session.json"), session.to_string().as_bytes(), true)?;
        done.push("работы и результаты");
    }
    if let Some(incoming) = incoming_journal {
        let target = import_target(&dd, Path::new("journal.json"), false)?;
        if want.merge_journal.unwrap_or(want.merge) {
            let text = super::journal_store::read(&target).map_err(|e| format!("Не удалось открыть журнал: {e}"))?;
            let partial = m.get("parts").get("journal_partial").bool_or(m.get("parts").get("partial").bool_or(false));
            let merged = journal_merge(&super::journal::Journal::parse_document(&text)?, &incoming, partial);
            core.replace_journal_document(&merged, Some(&text))?;
        } else {
            core.replace_journal_document(&incoming, None)?;
        }
        done.push("журнал групп");
    }
    let unpack = |section: &str| -> Result<usize, String> {
        let prefix = format!("data/{}/", section);
        let mut n = 0;
        for name in z.names().into_iter().filter(|name| name.starts_with(&prefix) && !name.ends_with('/')) {
            let rel = import_path(name.strip_prefix("data/").unwrap_or_default())?;
            let bytes = z.read_exact(name).ok_or_else(|| format!("повреждена запись «{}»", name))?;
            write_import(&dd, &rel, &bytes, section != "fonts")?;
            n += 1;
        }
        Ok(n)
    };
    if !cfg!(feature = "journal-only") && want.journal && has.journal {
        if let Some(t) = z.read_string("data/calibration.json") {
            write_import(&dd, Path::new("calibration.json"), t.as_bytes(), false)?;
        }
        if unpack("archive")? > 0 {
            done.push("архив прошлых лет");
        }
    }
    if want.results && has.results && want.wipe {
        // кэш заменяется целиком
        let _ = std::fs::remove_dir_all(dd.join("results"));
    }
    if want.results && has.results && unpack("results")? > 0 {
        done.push("кэш результатов");
    }
    let mut settings_next = save_settings.then(|| core.settings());
    if let (Some(mut incoming), Some(cur)) = (incoming_settings, settings_next.as_mut()) {
        super::settings::discard_protected_credentials(&mut incoming);
        if want.settings && has.settings {
            // ключи API: если в файле их нет — оставляем свои
            let mine = cur.get("providers").clone();
            let mut next = incoming.clone();
            let provs: Vec<Json> = incoming
                .get("providers")
                .as_arr()
                .iter()
                .map(|p| {
                    let mut p = p.clone();
                    if p.get("api_key").str_or("").is_empty() {
                        p.remove("api_key");
                        p = super::settings::provider_with_saved_key(&p, mine.as_arr());
                    }
                    p
                })
                .collect();
            if !provs.is_empty() {
                next.set("providers", Json::Arr(provs));
            }
            // Ключ распознавания не переезжает на другой адрес вместе с
            // изменёнными настройками. При совпадении сохраняем локальный ключ.
            let mut speech=incoming.get("chat_stt").clone();
            let old_speech=cur.get("chat_stt");
            if speech.is_null(){
                if !old_speech.is_null(){next.set("chat_stt",old_speech.clone());}
            }else{
                if speech.get("api_key").str_or("").is_empty() && speech.get("url")==old_speech.get("url") {
                    speech.set("api_key",old_speech.get("api_key").str_or(""));
                }
                next.set("chat_stt",speech);
            }
            let moodle = incoming.get("moodle_ws");
            let previous = cur.get("moodle_ws");
            if moodle.is_null() || (moodle.get("token").str_or("").is_empty()
                && super::moodle_ws::normalize_base(&moodle.get("url").str_or(""))
                    == super::moodle_ws::normalize_base(&previous.get("url").str_or("")))
            {
                next.set("moodle_ws", previous.clone());
            }
            if !(want.looks && has.looks) {
                for k in ["theme", "look_style", "font_ui", "font_head", "font_size", "custom_themes", "custom_styles", "custom_fonts"] {
                    next.set(k, cur.get(k).clone());
                }
            }
            curriculum::preserve_in(&mut next, cur);
            *cur = next;
            done.push("настройки");
        } else {
            for k in ["theme", "look_style", "font_ui", "font_head", "font_size", "custom_themes", "custom_styles", "custom_fonts"] {
                if !incoming.get(k).is_null() {
                    cur.set(k, incoming.get(k).clone());
                }
            }
        }
        if want.looks && has.looks {
            unpack("fonts")?;
            done.push("оформление");
        }
    }
    let mut conflicts = 0;
    if let (Some(data), Some(cur)) = (incoming_curriculum, settings_next.as_mut()) {
        conflicts = curriculum::apply(cur, &data, want.update_curriculum);
        done.push("предметы, компетенции и рубрики");
    }
    if let Some(cur) = &mut settings_next {
        super::edition::preserve_hidden(cur, &core.settings());
        core.write_settings_file(cur)?;
    }
    core.reload_from_disk_with_settings(settings_next);
    core.ensure_loaded().map_err(|_| "Часть данных не удалось восстановить. Исходная копия для отмены сохранена.")?;
    core.journal.lock().unwrap_or_else(|e| e.into_inner()).ensure_readable()?;
    #[cfg(not(feature="journal-only"))]
    if let Some(incoming)=incoming_chat {
        if let Err(e)=super::chat::store::package_import_with_undo(core,&incoming,want.replace_chat_history) {
            // До установки истории ничего в ней не меняется. Остальные части
            // переносились штатным способом и доступны для отмены.
            return Err(format!("История не импортирована: {e}. Для внесённых изменений других разделов сохранена копия «Отменить»."));
        }
        done.push("история диалогов");
    }
    if want.wipe {
        // «с концами»: без возможности отменить, и файлы прежних работ, на которые больше ничего не ссылается, — тоже
        let _ = std::fs::remove_dir_all(dd.join("undo"));
        core.cleanup_files();
        #[cfg(not(feature="journal-only"))]
        if let Err(e)=super::chat::store::prune(core){core.log(&e);}
        done.push("заменённое удалено с концами");
    }
    core.log(&format!("Импорт из файла: {}", done.join(", ")));
    Ok(Json::obj().with("imported", done.into_iter().map(String::from).collect::<Vec<_>>())
        .with("curriculum_conflicts", conflicts))
}

#[cfg(test)]
mod tests {

    use super::super::{api, http::StdHttp, journal::Entry, vault};
    use std::{fs, sync::Arc};

    #[test]
    fn unassigned_group_rules_and_history_restore_only_selected_groups() {
        let term="1 семестр 2026/27";
        let rule=Json::obj().with("kind","credit").with("academic_year","2026/2027")
            .with("semesters",vec![Json::obj().with("semester",term)]);
        let mut j=super::super::journal::Journal::default();
        for g in ["А","Б"] {
            j.ensure_group(g); j.unassigned_rules.insert(g.into(),rule.clone());
            super::super::attestation::set_semester_mark(&mut j,g,"Иванова Анна","",term,"2026/2027","+",false);
        }
        let doc=j.document();
        let subset=journal_only(&doc,&["А".into()]);
        assert!(subset.get("unassigned_rules").get("Б").is_null());
        assert!(subset.get("attestation_history").get("Б").is_null());
        let mut altered=doc.clone();
        let existing=altered.get_mut("unassigned_rules").unwrap();existing.set("Б",rule.clone().with("kind","exam"));existing.remove("А");
        let merged=journal_merge(&altered,&subset,true);assert_eq!(merged.get("unassigned_rules").get("А"),&rule);
        assert_eq!(merged.get("unassigned_rules").get("Б").get("kind").as_str(),Some("exam"));
        assert!(super::super::journal::Journal::parse_document(&merged.to_string()).is_ok());
        j.rename_group("А","В");assert!(j.unassigned_rules.contains_key("В") && !j.unassigned_rules.contains_key("А"));
        assert!(j.attestation_history.get("В").unwrap()[0].get("manual_credit").bool_or(false));
        j.delete_group("В",true);assert!(!j.unassigned_rules.contains_key("В") && j.unassigned_rules.contains_key("Б"));
    }

    fn test_core(dir: &Path) -> Arc<Core> {
        Core::new(dir.to_path_buf(), Arc::new(StdHttp), Arc::new(|_, _| {}))
    }

    fn call(core: &Arc<Core>, method: &str, data: Json) -> Result<Json, String> {
        json::parse(&api::dispatch(core, method, &data.to_string())?)
    }

    fn export_path(path: &Path, files: bool, encrypt: bool) -> Json {
        Json::obj().with("path", path.to_string_lossy().as_ref())
            .with("parts", Json::obj().with("files", files).with("encrypt", encrypt))
    }

    /// Задание приложения, файл Moodle и два вложения: внешнее и из прежнего импорта.
    fn example(name: &str) -> (PathBuf, Arc<Core>, Vec<String>) {
        let root = std::env::temp_dir().join(format!("pv-copy-{name}-{}-{}", std::process::id(), now_s()));
        let core = test_core(&root.join("data"));
        let paths: Vec<String> = ["data/tasks_text/ПР1.txt", "data/moodle/Т-1/Ответ.txt", "data/imported/А/Пояснение.txt", "Б/Расчёт.txt"]
            .iter().enumerate().map(|(i, name)| {
                let p = root.join(name);
                fs::create_dir_all(p.parent().unwrap()).unwrap();
                vault::write(&p, format!("Содержимое-оригинала-{i}")).unwrap();
                p.to_string_lossy().into_owned()
            }).collect();
        let other = root.join("не-вложение.txt");
        fs::write(&other, "Файл, упомянутый только в пожеланиях").unwrap();
        core.add_tasks(&paths[..1], None, "");
        call(&core, "add_paths", Json::obj().with("paths", paths[1..2].to_vec()).with("group", "Т-1")
            .with("free_check", true).with("free_note", other.to_string_lossy().as_ref())).unwrap();
        let id = {
            let mut ws = core.ws.lock().unwrap();
            assert_eq!(ws.tasks.len(), 1);
            let work = &mut ws.works[0];
            core.attach_sources(work, &paths[2..]);
            assert_eq!(work.sources.len(), 2);
            work.id.clone()
        };
        call(&core, "set_override", Json::obj().with("id", id).with("grade", 4)).unwrap();
        core.journal.lock().unwrap().entries.push(Entry {
            group: "Т-1".into(), student: "Образцова Злата".into(), code: "ПР1".into(),
            grade: Some(4.0), ..Default::default()
        });
        (root, core, paths)
    }

    #[test]
    fn no_originals_applies_to_internal_external_and_encrypted_packages() {
        let (root, source, paths) = example("without");
        let target = test_core(&root.join("empty"));
        let path = root.join("без-файлов.proverka");
        vault::enable_in(&source.data_dir).unwrap();
        for encrypted in [false, true] {
            let mut p = export_path(&path, false, encrypted);
            let result = call(&source, "export_all", p.clone()).unwrap();
            let code = result.get("package_code").str_or("");
            p.set("code", code.clone());
            assert_eq!(result.get("encrypted").as_bool(), Some(encrypted));
            let bytes = pack_bytes(&path.to_string_lossy(), || Ok(code)).unwrap();
            let zip = ZipArchive::open(&bytes).unwrap();
            let man = manifest(&zip).unwrap();
            assert_eq!(man.get("counts").get("files").as_f64(), Some(0.0));
            assert!(man.get("files").as_arr().is_empty());
            assert!(!zip.names().iter().any(|name| name.starts_with("files/") || name.starts_with("data/")));
            assert!(!String::from_utf8_lossy(&bytes).contains("Содержимое-оригинала-"));
            let session = json::parse(&zip.read_string("session.json").unwrap()).unwrap();
            assert_eq!(session_paths(&session).unwrap(), paths);
            // На чистом профиле локальные пути автоматически не принимаются.
            assert!(call(&target, "import_all", p.clone()).is_err());
            assert!(target.ws.lock().unwrap().works.is_empty());
            let journal = p.clone().with("parts", Json::obj().with("session", false));
            call(&target, "import_all", journal).unwrap();
            assert_eq!(target.journal.lock().unwrap().entries[0].grade, Some(4.0));
            call(&source, "import_all", p).unwrap();
            assert_eq!(source.ws.lock().unwrap().works[0].sources.len(), 2);
        }
        let automatic = Parts { session: true, ..Default::default() };
        export_backup(&source, &path.to_string_lossy(), &automatic).unwrap();
        let bytes = pack_bytes(&path.to_string_lossy(), || vault::recovery_code_in(&source.data_dir)).unwrap();
        assert_eq!(ZipArchive::open(&bytes).unwrap().names(), ["session.json", "manifest.json"]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn full_copy_restores_grades_and_bundle_on_new_profile_after_originals_move() {
        let (root, source, paths) = example("complete");
        let path = root.join("копия.proverka");
        let mut p = export_path(&path, true, true);
        let result = call(&source, "export_all", p.clone()).unwrap();
        p.set("code", result.get("package_code").clone());
        let target = test_core(&root.join("new"));
        let man = call(&target, "import_inspect", p.clone()).unwrap();
        let actual: Vec<_> = man.get("files").as_arr().iter().map(|f| f.get("orig").str_or("")).collect();
        assert_eq!(actual, paths); // путь из пожеланий не упакован
        for path in &paths { fs::remove_file(path).unwrap(); }
        call(&target, "import_all", p).unwrap();
        for core in [target, test_core(&root.join("new"))] {
            let ws = core.ws.lock().unwrap();
            assert_eq!((ws.tasks.len(), ws.works.len()), (1, 1));
            let w = &ws.works[0];
            assert_eq!(w.sources.len(), 2);
            assert_eq!(ws.outcomes[&w.id].final_grade(), Some(4.0));
            for (i, path) in [&ws.tasks[0].path, &w.path, &w.sources[0], &w.sources[1]].iter().enumerate() {
                assert!(Path::new(path).starts_with(core.data_dir.join("imported")));
                assert_eq!(vault::read_to_string(path).unwrap(), format!("Содержимое-оригинала-{i}"));
            }
            drop(ws);
            let journal = core.journal.lock().unwrap();
            assert_eq!(journal.entries.len(), 1);
            assert_eq!(journal.entries[0].student, "Образцова Злата");
            assert_eq!(journal.entries[0].grade, Some(4.0));
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn missing_sources_name_the_file_and_keep_previous_copy() {
        let (root, core, paths) = example("missing");
        let path = root.join("резерв.proverka");
        let req = export_path(&path, true, false);
        call(&core, "export_all", req.clone()).unwrap();
        let good = fs::read(&path).unwrap();
        let backups = root.join("cloud");
        fs::create_dir(&backups).unwrap();
        core.settings.lock().unwrap().set("backup", Json::obj().with("dir", backups.to_string_lossy().as_ref()).with("files", true));
        let ext = call(&core, "backup_now", Json::obj()).unwrap().get("external").str_or("");
        let external = fs::read(&ext).unwrap();
        for p in &paths {
            let moved = Path::new(p).with_extension("hold");
            fs::rename(p, &moved).unwrap();
            let error = call(&core, "export_all", req.clone()).unwrap_err();
            assert!(error.contains(p), "{error}");
            assert_eq!(fs::read(&path).unwrap(), good);
            let retry = call(&core, "backup_now", Json::obj()).unwrap();
            assert!(retry.get("external_error").str_or("").contains(p));
            assert!(retry.get("external").is_null());
            assert_eq!(fs::read(&ext).unwrap(), external);
            fs::rename(moved, p).unwrap();
        }
        let malformed = root.join("broken");
        fs::create_dir(&malformed).unwrap();
        fs::write(malformed.join("session.json"), "not-json").unwrap();
        let broken = test_core(&malformed);
        assert!(call(&broken, "export_all", req).unwrap_err().contains("session.json"));
        assert_eq!(fs::read(&path).unwrap(), good);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn incomplete_bundle_is_rejected_before_snapshot_or_restore() {
        let (root, source, _) = example("preflight");
        let path = root.join("bundle.proverka");
        let p = export_path(&path, true, false);
        call(&source, "export_all", p.clone()).unwrap();
        let bytes = fs::read(&path).unwrap();
        let zip = ZipArchive::open(&bytes).unwrap();
        let mut partial = ZipWriter::new();
        for name in zip.names() {
            if !name.ends_with("Расчёт.txt") { partial.add(name, &zip.read_exact(name).unwrap()); }
        }
        fs::write(&path, partial.finish()).unwrap();
        let target = test_core(&root.join("empty"));
        let before = vault::read(&target.data_dir.join("session.json")).unwrap();
        let error = call(&target, "import_all", p).unwrap_err();
        assert!(error.contains("Расчёт.txt"), "{error}");
        assert_eq!(vault::read(&target.data_dir.join("session.json")).unwrap(), before);
        assert!(!target.data_dir.join("undo").exists());
        assert!(!target.data_dir.join("imported").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejected_local_copy_preserves_last_good_day_and_validates_before_restore() {
        let (root, core, _) = example("daily");
        let result = call(&core, "backup_now", Json::obj()).unwrap();
        let name = result.get("list").idx(0).get("name").str_or("");
        let dir = core.data_dir.join("backups").join(&name);
        let good = fs::read(dir.join("session.json")).unwrap();
        let tmp = core.data_dir.join("session.json.tmp");
        fs::create_dir(&tmp).unwrap();
        assert!(call(&core, "backup_now", Json::obj()).unwrap_err().contains("session.json"));
        assert_eq!(fs::read(dir.join("session.json")).unwrap(), good);
        fs::remove_dir(tmp).unwrap();
        fs::remove_file(dir.join("journal.json")).unwrap();
        assert!(core.backups().idx(0).get("error").str_or("").contains("journal.json"));
        assert!(core.restore_backup(&name).unwrap_err().contains("journal.json"));
        assert_eq!(core.journal.lock().unwrap().entries[0].grade, Some(4.0));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_looks_only_import_does_not_replace_the_session() {
        let (root, target, _) = example("looks");
        let path = root.join("theme.proverka");
        let mut z = ZipWriter::new();
        z.add_str("manifest.json", &Json::obj().with("type", KIND)
            .with("parts", Json::obj().with("looks", true)).to_string());
        z.add_str("settings.json", r#"{"theme":"mint"}"#);
        fs::write(&path, z.finish()).unwrap();
        import(&target, &path.to_string_lossy(), Parts { looks: true, ..Default::default() }, || panic!()).unwrap();
        assert_eq!(target.settings().get("theme").as_str(), Some("mint"));
        assert_eq!(target.ws.lock().unwrap().works.len(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn exporting_only_credentials_uses_independent_codes() {
        use super::*;
        let dir = std::env::temp_dir().join(format!("pv-export-secret-{}-{}", std::process::id(), now_s()));
        let core = Core::new(dir.clone(), std::sync::Arc::new(super::super::http::StdHttp), std::sync::Arc::new(|_, _| {}));
        let master_code = super::super::vault::enable_in(&dir).unwrap();
        core.settings.lock().unwrap().set("providers", Json::Arr(vec![
            Json::obj().with("id", "fixture").with("kind", "openai").with("api_key", "fixture-export-secret"),
        ]));
        let parts = Parts::from_json(&Json::obj().with("settings", true).with("keys", true));
        let one = dir.join("one.proverka").to_string_lossy().into_owned();
        let two = dir.join("two.proverka").to_string_lossy().into_owned();
        let first = export(&core, &one, &parts).unwrap();
        let second = export(&core, &two, &parts).unwrap();
        let code = first.get("package_code").str_or("");
        assert_ne!(code, master_code);
        assert_ne!(code, second.get("package_code").str_or(""));
        assert!(!std::fs::read(&one).unwrap().windows("fixture-export-secret".len()).any(|w| w == b"fixture-export-secret"));
        assert!(pack_bytes(&one, || Ok(master_code)).is_err());
        assert!(pack_bytes(&two, || Ok(code.clone())).is_err());
        let bytes = pack_bytes(&one, || Ok(code)).unwrap();
        let zip = ZipArchive::open(&bytes).unwrap();
        assert!(zip.read_string("settings.json").unwrap().contains("fixture-export-secret"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn import_keeps_bundled_files_in_a_separate_directory() {
        use super::*;
        for name in ["/foo", "files/", "files/../foo", "files/C:/foo", "data/a\\b",
            "files/PRN.txt", "files/file. ", "files/file:stream", "files//file"] {
            assert!(work_entry(name, "test").is_err(), "{name}");
        }
        let root = std::env::temp_dir().join(format!("pv-import-paths-{}-{}", std::process::id(), now_s()));
        std::fs::create_dir(&root).unwrap();
        let relative = work_entry("data/session.json", "test").unwrap();
        assert_eq!(relative, Path::new("imported/test/data/session.json"));
        let target = write_import(&root, &relative, b"example", false).unwrap();
        assert_eq!(std::fs::read(target).unwrap(), b"example");
        assert!(!root.join("session.json").exists());
        std::fs::write(root.join("archive"), "existing file").unwrap();
        assert!(write_import(&root, Path::new("archive/entry.txt"), b"", false).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn imports_bundled_work_through_normal_entry_point() {
        use super::*;
        let base = std::env::temp_dir().join(format!("pv-import-work-{}-{}", std::process::id(), now_s()));
        let data = base.join("data");
        let core = Core::new(data.clone(), std::sync::Arc::new(super::super::http::StdHttp), std::sync::Arc::new(|_, _| {}));
        let package = base.join("works.proverka");
        let mut zip = ZipWriter::new();
        let entry = "files/0001/Группа/ПР1.txt";
        let original = "fixture/ПР1.txt";
        let manifest = Json::obj().with("type", KIND)
            .with("parts", Json::obj().with("session", true))
            .with("files", Json::Arr(vec![Json::obj().with("orig", original).with("entry", entry)]));
        zip.add_str("manifest.json", &manifest.to_string());
        let session = Json::obj().with("tasks", Json::arr())
            .with("works", Json::Arr(vec![Json::obj().with("path", original)]));
        zip.add_str("session.json", &session.to_string());
        zip.add_str(entry, "Вымышленная работа, вариант 1.");
        std::fs::write(&package, zip.finish()).unwrap();

        let want = Parts::from_json(&Json::obj().with("session", true));
        import(&core, &package.to_string_lossy(), want, || panic!("открытый пакет не требует ключа")).unwrap();
        let ws = core.ws.lock().unwrap();
        assert_eq!(ws.works.len(), 1);
        assert!(Path::new(&ws.works[0].path).starts_with(data.join("imported")));
        assert!(ws.works[0].visible.contains("Вымышленная работа"));
        drop(ws);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn remap_session_requires_bundled_or_known_paths() {
        use super::*;
        use std::collections::{HashMap, HashSet};
        let input = json::parse(r#"{"tasks":[],"works":[{"path":"existing.txt","sources":["attached.txt"],"student":"attached.txt"}]}"#).unwrap();
        let files = HashMap::from([("attached.txt".into(), PathBuf::from("new-file.txt"))]);
        assert!(remap_session(input.clone(), &files, &HashSet::new()).is_err());
        let mapped = remap_session(input, &files, &HashSet::from(["existing.txt".into()])).unwrap();
        let work = &mapped.get("works").as_arr()[0];
        assert_eq!(work.get("path").as_str(), Some("existing.txt"));
        assert_eq!(work.get("sources").str_list(), vec!["new-file.txt"]);
        assert_eq!(work.get("student").as_str(), Some("attached.txt"));
    }


    #[test]
    fn diagnostics_are_excluded_from_all_uninstall_backups() {
        let root=std::env::temp_dir().join(format!("pz-backup-diag-{}",std::process::id()));
        let src=root.join("profile"); std::fs::create_dir_all(&src).unwrap();
        let names=[super::super::diagnostics::CONSENT,super::super::diagnostics::PANIC,super::super::diagnostics::PARSE];
        for n in names {std::fs::write(src.join(n),"local").unwrap();}
        std::fs::write(src.join("journal.json"),"fixture").unwrap();
        for whole in [false,true] {
            let dest=root.join(whole.to_string());
            super::backup_snapshot(&dest,&[(src.clone(),whole)],&[]).unwrap();
            let copy=dest.join("Данные-1");
            assert!(copy.join("journal.json").exists());
            for n in names {assert!(!copy.join(n).exists());}
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
    #[test]
    fn uninstall_backup_publishes_only_complete_snapshot() {
        let root = std::env::temp_dir().join(format!("pv-uninstall-{}-{}", std::process::id(), super::now_s()));
        let source = root.join("source");
        let work = source.join("moodle").join("work.txt");
        let dest = root.join("backup");
        std::fs::create_dir_all(work.parent().unwrap()).unwrap();
        std::fs::write(&work, "Вымышленная работа").unwrap();
        std::fs::write(source.join("vault.json"), "{").unwrap();
        std::fs::write(source.join(crate::engine::core::CHAT_SEND_CONSENT_FILE), b"local opt-in").unwrap();
        std::fs::write(source.join(crate::engine::subject_runtime::EXECUTION_OPT_IN), b"local opt-in").unwrap();
        let dirs = [(source.clone(), true)];
        let key = root.join("test.pvkey");
        std::fs::write(&key, "имитация файла ключа").unwrap();

        // Второй файл с тем же именем вызывает ошибку уже после копирования работ.
        assert!(super::backup_snapshot(&dest, &dirs, &[key.clone(), key.clone()]).is_err());
        assert!(!dest.exists());
        assert_eq!(std::fs::read_to_string(&work).unwrap(), "Вымышленная работа");
        assert!(super::backup_snapshot(&source.join("inside"), &dirs, &[]).is_err());

        super::backup_snapshot(&dest, &dirs, &[key]).unwrap();
        assert!(!dest.join("Данные-1").join(crate::engine::core::CHAT_SEND_CONSENT_FILE).exists());
        assert!(!dest.join("Данные-1").join(crate::engine::subject_runtime::EXECUTION_OPT_IN).exists());
        assert_eq!(std::fs::read_to_string(dest.join("Данные-1/moodle/work.txt")).unwrap(), "Вымышленная работа");
        assert_eq!(std::fs::read_to_string(dest.join("Данные-1/vault.json")).unwrap(), "{");
        assert!(dest.join("Состав копии.txt").is_file());
        assert!(super::backup_snapshot(&dest, &dirs, &[]).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    use super::*;
    #[test]
    fn paths_and_parts() {
        let dir = std::env::temp_dir().join(format!("prv_tr_{}", now_s()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a.txt");
        std::fs::write(&f, "x").unwrap();
        let j = Json::obj().with("works", Json::Arr(vec![Json::obj().with("path", f.to_string_lossy().to_string()).with("name", "a.txt")]));
        let out = session_paths(&j.with("tasks", Json::arr())).unwrap().into_iter().map(str::to_owned).collect::<Vec<_>>();
        assert_eq!(out, vec![f.to_string_lossy().to_string()]);
        let p = Parts::from_json(&Json::obj());
        assert!(p.settings && !p.keys && !p.files);
        let _ = std::fs::remove_dir_all(dir);
    }
}
