//! Экспорт и импорт всего, что есть в приложении, одним файлом .proverka (zip):
//! настройки (по желанию — без ключей API), работы и результаты проверки, журнал групп,
//! кэш результатов, свои темы и шрифты, а при желании — и сами файлы заданий и работ.
//! Так приложение переносится на другой компьютер или сохраняется целиком.

use super::core::{now_s, Core};
use super::json::{self, Json};
use super::zip::{ZipArchive, ZipWriter};
use std::path::{Path, PathBuf};

pub const KIND: &str = "proverka-export";

#[derive(Clone, Debug, Default)]
pub struct Parts {
    pub settings: bool,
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
    pub fn from_json(j: &Json) -> Parts {
        let b = |k: &str, d: bool| j.get(k).bool_or(d);
        let list = |k: &str| if j.get(k).is_null() { None } else { Some(j.get(k).str_list()) };
        Parts {
            settings: b("settings", true),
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
            let copied = if *whole {
                copy_backup_entry(source, &target)?
            } else {
                fs::create_dir(&target)?;
                for name in super::core::DATA_ENTRIES {
                    copy_backup_entry(&source.join(name), &target.join(name))?;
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
                copy_backup_entry(key, &key_dir.join(name))?;
            }
        }
        sources.push_str("\nДля восстановления закройте приложение и скопируйте содержимое нужной папки «Данные-N» в его папку данных. Если требуется файл ключа, укажите его при входе или возьмите копию из папки «Ключи».\n");
        super::vault::write_atomic(&staging.join("Состав копии.txt"), sources.as_bytes())?;
        fs::rename(&staging, &dest)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

fn copy_backup_entry(source: &Path, dest: &Path) -> std::io::Result<bool> {
    use std::fs;
    match fs::symlink_metadata(source) {
        Ok(meta) => {
            copy_backup_entry_with_meta(source, dest, meta)?;
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn copy_backup_entry_with_meta(source: &Path, dest: &Path, meta: std::fs::Metadata) -> std::io::Result<()> {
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
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path)?;
            copy_backup_entry_with_meta(&path, &dest.join(entry.file_name()), metadata)?;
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

/// Журнал только выбранных групп.
fn journal_only(doc: &Json, groups: &[String]) -> Json {
    let keep = |g: &str| groups.iter().any(|x| x == g);
    let mut out = doc.clone();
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
        Json::Arr(doc.get("semester_periods").as_arr().iter().filter(|p| { let gs = p.get("groups").str_list(); gs.is_empty() || gs.iter().any(|g| keep(g)) }).cloned().collect()),
    );
    out
}

/// Части журнала, разложенные по группам (группа → …): переносятся и объединяются по группам.
const JOURNAL_BY_GROUP: [&str; 10] = ["topics", "averages", "calcs", "assigned", "teams", "emails", "rosters", "lessons", "attendance", "aliases"];

/// Журнал из пакета — поверх текущего: группы из пакета заменяются, остальные остаются.
fn journal_merge(cur: &Json, inc: &Json) -> Json {
    let inc_groups: Vec<String> = {
        let mut g: Vec<String> = inc.get("groups").as_arr().iter().map(|x| x.get("name").str_or("")).collect();
        for k in ["rosters", "topics", "lessons", "attendance"] {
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
    // календарь семестров: периоды из файла заменяют одноимённые свои
    let mut per: Vec<Json> = cur.get("semester_periods").as_arr().iter().filter(|p| !inc.get("semester_periods").as_arr().iter().any(|q| q.get("name").str_or("") == p.get("name").str_or(""))).cloned().collect();
    per.extend(inc.get("semester_periods").as_arr().iter().cloned());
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

/// Все строки JSON, похожие на путь к существующему файлу.
fn file_paths(j: &Json, out: &mut Vec<String>) {
    match j {
        Json::Str(s) => {
            let looks_abs = s.starts_with('/') || (s.len() > 3 && s.as_bytes()[1] == b':' && (s.as_bytes()[2] == b'\\' || s.as_bytes()[2] == b'/')) || s.starts_with("\\\\");
            if looks_abs && s.len() < 1000 && !out.contains(s) && Path::new(s).is_file() {
                out.push(s.clone());
            }
        }
        Json::Arr(v) => v.iter().for_each(|x| file_paths(x, out)),
        Json::Obj(v) => v.iter().for_each(|(_, x)| file_paths(x, out)),
        _ => {}
    }
}

fn add_dir(z: &mut ZipWriter, dir: &Path, prefix: &str) -> usize {
    let mut n = 0;
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    for e in rd.flatten() {
        let p = e.path();
        let name = format!("{}/{}", prefix, e.file_name().to_string_lossy());
        if p.is_dir() {
            n += add_dir(z, &p, &name);
        } else if let Ok(b) = super::vault::read(&p) {
            z.add(&name, &b);
            n += 1;
        }
    }
    n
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
    if (parts.session || parts.journal || parts.results) && super::vault::is_locked_in(&core.data_dir) {
        return Err("откройте хранилище перед экспортом данных".into());
    }
    busy(core, "Сохраняю текущие данные", 0, 0);
    core.save_session();
    if parts.journal {
        core.journal.lock().unwrap_or_else(|e| e.into_inner()).save()?;
    }
    core.save_settings();
    let dd = core.data_dir.clone();
    let dd_s = dd.to_string_lossy().to_string();
    let mut z = ZipWriter::new();
    let mut files: Vec<Json> = Vec::new();
    let mut counts = Json::obj();
    if parts.settings || parts.looks {
        let mut st = core.settings();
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
        z.add_str("settings.json", &st.to_string());
    }
    if parts.session {
        let text = super::vault::read_to_string(dd.join("session.json")).unwrap_or_else(|_| "{}".into());
        let mut sess = json::parse(&text).unwrap_or(Json::Null);
        if parts.works.is_some() || parts.groups.is_some() {
            // Именованные фильтры могут содержать фамилии невыбранных студентов.
            sess.remove("review_presets");
        }
        // только выбранные работы
        if let Some(only) = &parts.works {
            let ws: Vec<Json> = sess.get("works").as_arr().iter().filter(|w| only.contains(&w.get("path").str_or(""))).cloned().collect();
            sess.set("works", Json::Arr(ws));
        }
        let text = sess.to_string();
        let mut paths = Vec::new();
        file_paths(&sess, &mut paths);
        let mut k = 0;
        let total = paths.len();
        for (i, p) in paths.into_iter().enumerate() {
            if i % 5 == 0 {
                busy(core, &format!("Добавляю файлы работ: {} из {}", i, total), i, total);
            }
            let inside = Path::new(&p).starts_with(&dd);
            if !inside && !parts.files {
                continue;
            }
            let Ok(b) = super::vault::read(&p) else { continue };
            let entry = if inside {
                format!("data/{}", Path::new(&p).strip_prefix(&dd).map(|x| x.to_string_lossy().replace('\\', "/")).unwrap_or_default())
            } else {
                // папка и имя файла сохраняются: по ним приложение узнаёт группу, студента и вариант
                k += 1;
                let parent = Path::new(&p).parent().and_then(|x| x.file_name()).map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "_".into());
                format!("files/{:04}/{}/{}", k, parent, super::core::file_name(&p))
            };
            z.add(&entry, &b);
            // время файла = когда работа сдана; без него после импорта все работы «сданы сейчас»
            let mtime = std::fs::metadata(&p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
            files.push(Json::obj().with("orig", p.as_str()).with("entry", entry.as_str()).with("mtime", mtime));
        }
        z.add_str("session.json", &text);
        counts.set("works", sess.get("works").as_arr().len());
        counts.set("files", files.len());
    }
    if parts.journal {
        busy(core, "Добавляю журнал и архив", 0, 0);
        let mut text = super::vault::read_to_string(dd.join("journal.json")).map_err(|e| format!("Не удалось открыть журнал: {}", e))?;
        if let Some(g) = &parts.groups {
            text = journal_only(&json::parse(&text).unwrap_or(Json::Null), g).pretty();
        }
        z.add_str("journal.json", &text);
        counts.set("journal", json::parse(&text).map(|j| j.get("entries").as_arr().len()).unwrap_or(0));
        // сверка с оценками преподавателя и архив прошлых лет — часть истории журнала
        if let Ok(t) = std::fs::read_to_string(dd.join("calibration.json")) {
            z.add_str("data/calibration.json", &t);
        }
        match &parts.groups {
            None => counts.set("archive", add_dir(&mut z, &dd.join("archive"), "data/archive")),
            Some(g) => {
                // архив только выбранных групп: группа — в первой строке записи
                let mut n = 0;
                if let Ok(rd) = std::fs::read_dir(dd.join("archive")) {
                    for e in rd.flatten() {
                        let Ok(b) = super::vault::read(e.path()) else { continue };
                        let first = String::from_utf8_lossy(&b).lines().next().and_then(|l| json::parse(l).ok()).map(|m| m.get("group").str_or("")).unwrap_or_default();
                        if g.contains(&first) {
                            z.add(&format!("data/archive/{}", e.file_name().to_string_lossy()), &b);
                            n += 1;
                        }
                    }
                }
                counts.set("archive", n);
            }
        }
    }
    // кэш результатов не разложен по группам — только при выгрузке всех работ
    if parts.results && parts.works.is_none() {
        counts.set("results", add_dir(&mut z, &dd.join("results"), "data/results"));
    }
    if parts.looks {
        counts.set("fonts", add_dir(&mut z, &dd.join("fonts"), "data/fonts"));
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
                .with("keys", parts.keys && parts.settings)
                .with("session", parts.session)
                .with("journal", parts.journal)
                .with("results", parts.results)
                .with("looks", parts.looks)
                .with("files", parts.files)
                .with("partial", parts.works.is_some() || parts.groups.is_some()),
        )
        .with("counts", counts.clone())
        .with("files", Json::Arr(files));
    z.add_str("manifest.json", &manifest.to_string());
    busy(core, "Упаковываю", 0, 0);
    let mut bytes = z.finish();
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
    manifest(&ZipArchive::open(&data)?)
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

/// Импорт выбранных частей. Текущее состояние запоминается — «Отменить» вернёт его.
pub fn import(core: &Core, path: &str, want: Parts, code: impl FnOnce() -> Result<String, String>) -> Result<Json, String> {
    busy(core, "Открываю файл переноса", 0, 0);
    let data = pack_bytes(path, code)?;
    let z = ZipArchive::open(&data)?;
    let m = manifest(&z)?;
    let has = Parts::from_json(m.get("parts"));
    let dd = core.data_dir.clone();
    let folder = super::crypto::to_code(&super::crypto::random(10)?);
    let sections = [
        ("archive", want.journal && has.journal),
        ("results", want.results && has.results),
        ("fonts", want.looks && has.looks),
    ];
    let mut bundled = Vec::new();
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
        let known = {
            let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
            ws.tasks.iter().map(|t| t.path.clone())
                .chain(ws.works.iter().flat_map(|w| std::iter::once(w.path.clone()).chain(w.sources.iter().cloned())))
                .collect::<HashSet<_>>()
        };
        let text = z.read_string("session.json").ok_or("в пакете нет читаемого файла сессии")?;
        let session = remap_session(json::parse(&text)?, &files, &known)?;
        Some(session)
    } else {
        None
    };
    for (section, selected) in sections {
        if !selected {
            continue;
        }
        let prefix = format!("data/{}/", section);
        for name in z.names().into_iter().filter(|name| name.starts_with(&prefix) && !name.ends_with('/')) {
            let rel = import_path(name.strip_prefix("data/").unwrap_or_default())?;
            import_target(&dd, &rel, false)?;
        }
    }
    // В старых пакетах без флага journal могут быть только работы.
    let journal_present = m.get("parts").get("journal").bool_or(z.names().contains(&"journal.json"));
    let incoming_journal = if want.journal && has.journal && journal_present {
        let text = z.read_string("journal.json").ok_or("В пакете не найден журнал")?;
        Some(super::journal::Journal::parse_document(&text)?)
    } else {
        None
    };
    core.snapshot("импорт из файла")?;
    let mut done: Vec<&str> = Vec::new();
    // Файлы работ всегда изолируются в новой папке импорта.
    if let Some(session) = session {
        let total = bundled.len();
        for (i, (name, rel, mt)) in bundled.into_iter().enumerate() {
            if i % 5 == 0 {
                busy(core, &format!("Распаковываю файлы работ: {} из {}", i, total), i, total);
            }
            let bytes = z.read_exact(&name).ok_or("в пакете отсутствует или повреждён файл работы")?;
            let target = write_import(&dd, &rel, &bytes, true)?;
            if let Some(time) = std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(mt)).filter(|_| mt > 0) {
                if let Ok(file) = std::fs::OpenOptions::new().write(true).open(&target) {
                    let _ = file.set_modified(time);
                }
            }
        }
        let session = if want.merge_session.unwrap_or(want.merge) {
            let current = super::vault::read_to_string(dd.join("session.json")).ok().and_then(|t| json::parse(&t).ok()).unwrap_or(Json::Null);
            session_merge(&current, &session)
        } else {
            session
        };
        write_import(&dd, Path::new("session.json"), session.to_string().as_bytes(), true)?;
        done.push("работы и результаты");
    }
    if let Some(incoming) = incoming_journal {
        let doc = if want.merge_journal.unwrap_or(want.merge) {
            let text = super::vault::read_to_string(dd.join("journal.json")).map_err(|e| format!("Не удалось открыть журнал: {}", e))?;
            journal_merge(&super::journal::Journal::parse_document(&text)?, &incoming)
        } else {
            incoming
        };
        write_import(&dd, Path::new("journal.json"), doc.pretty().as_bytes(), true)?;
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
    if want.journal && has.journal {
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
    if (want.settings && has.settings) || (want.looks && has.looks) {
        if let Some(t) = z.read_string("settings.json") {
            let mut incoming = json::parse(&t).map_err(|_| "повреждены настройки в файле".to_string())?;
            super::settings::discard_protected_credentials(&mut incoming);
            let mut cur = core.settings();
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
                cur = next;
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
            import_target(&dd, Path::new("settings.json"), false)?;
            core.write_settings_file(&cur)?;
        }
    }
    core.reload_from_disk();
    if want.wipe {
        // «с концами»: без возможности отменить, и файлы прежних работ, на которые больше ничего не ссылается, — тоже
        let _ = std::fs::remove_dir_all(dd.join("undo"));
        core.cleanup_files();
        done.push("заменённое удалено с концами");
    }
    core.log(&format!("Импорт из файла: {}", done.join(", ")));
    Ok(Json::obj().with("imported", done.into_iter().map(String::from).collect::<Vec<_>>()))
}

#[cfg(test)]
mod tests {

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
    fn uninstall_backup_publishes_only_complete_snapshot() {
        let root = std::env::temp_dir().join(format!("pv-uninstall-{}-{}", std::process::id(), super::now_s()));
        let source = root.join("source");
        let work = source.join("moodle").join("work.txt");
        let dest = root.join("backup");
        std::fs::create_dir_all(work.parent().unwrap()).unwrap();
        std::fs::write(&work, "Вымышленная работа").unwrap();
        std::fs::write(source.join("vault.json"), "{").unwrap();
        let dirs = [(source.clone(), true)];
        let key = root.join("test.pvkey");
        std::fs::write(&key, "имитация файла ключа").unwrap();

        // Второй файл с тем же именем вызывает ошибку уже после копирования работ.
        assert!(super::backup_snapshot(&dest, &dirs, &[key.clone(), key.clone()]).is_err());
        assert!(!dest.exists());
        assert_eq!(std::fs::read_to_string(&work).unwrap(), "Вымышленная работа");
        assert!(super::backup_snapshot(&source.join("inside"), &dirs, &[]).is_err());

        super::backup_snapshot(&dest, &dirs, &[key]).unwrap();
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
        let mut out = Vec::new();
        file_paths(&j, &mut out);
        assert_eq!(out, vec![f.to_string_lossy().to_string()]);
        let p = Parts::from_json(&Json::obj());
        assert!(p.settings && !p.keys && !p.files);
        let _ = std::fs::remove_dir_all(dir);
    }
}
