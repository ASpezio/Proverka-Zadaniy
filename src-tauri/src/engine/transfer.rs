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

impl Parts {
    /// Всё: для копии перед удалением приложения.
    pub fn everything() -> Parts {
        Parts { settings: true, keys: true, session: true, journal: true, results: true, looks: true, files: true, works: None, groups: None, merge: false, merge_session: None, merge_journal: None, wipe: false }
    }
}

/// Копия всех данных (перед удалением приложения): файл `<base>.proverka`, а если данные закрыты
/// паролем и прочитать их нельзя — папка `<base>` с копией папки данных как есть. Возвращает путь.
pub fn backup_all(core: &Core, base: &str) -> Result<String, String> {
    if super::vault::is_locked() {
        fn copy_dir(a: &Path, b: &Path) -> usize {
            let _ = std::fs::create_dir_all(b);
            let mut n = 0;
            if let Ok(rd) = std::fs::read_dir(a) {
                for e in rd.flatten() {
                    let p = e.path();
                    let t = b.join(e.file_name());
                    if p.is_dir() {
                        n += copy_dir(&p, &t);
                    } else if std::fs::copy(&p, &t).is_ok() {
                        n += 1;
                    }
                }
            }
            n
        }
        let to = PathBuf::from(base);
        if copy_dir(&core.data_dir, &to) == 0 {
            return Err("нечего копировать".into());
        }
        return Ok(to.to_string_lossy().to_string());
    }
    let path = format!("{}.proverka", base);
    export(core, &path, &Parts::everything())?;
    Ok(path)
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

fn json_str(s: &str) -> String {
    let mut o = String::new();
    json::escape_into(s, &mut o);
    o
}

/// Собрать файл экспорта.
/// Ход долгой операции для окна состояния: (что делается, сделано, всего).
fn busy(core: &Core, msg: &str, done: usize, total: usize) {
    (core.emit)("busy", Json::obj().with("msg", msg).with("done", done).with("total", total).to_string());
}

pub fn export(core: &Core, dest: &str, parts: &Parts) -> Result<Json, String> {
    if dest.trim().is_empty() {
        return Err("Не выбран файл".into());
    }
    busy(core, "Сохраняю текущие данные", 0, 0);
    core.save_session();
    core.journal.lock().unwrap_or_else(|e| e.into_inner()).save();
    core.save_settings();
    let dd = core.data_dir.clone();
    let dd_s = dd.to_string_lossy().to_string();
    let mut z = ZipWriter::new();
    let mut files: Vec<Json> = Vec::new();
    let mut counts = Json::obj();
    if parts.settings || parts.looks {
        let mut st = core.settings();
        if !parts.keys {
            let provs: Vec<Json> = st
                .get("providers")
                .as_arr()
                .iter()
                .map(|p| {
                    let mut p = p.clone();
                    if !p.get("api_key").str_or("").is_empty() {
                        p.set("api_key", "");
                    }
                    p
                })
                .collect();
            st.set("providers", Json::Arr(provs));
            // ключ Moodle — тоже секрет
            let mut m = st.get("moodle_ws").clone();
            if !m.is_null() {
                m.set("token", "");
                st.set("moodle_ws", m);
            }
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
        let mut text = super::vault::read_to_string(dd.join("journal.json")).unwrap_or_else(|_| "{}".into());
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
    // работы, журнал, результаты — персональные данные: пакет шифруется кодом,
    // без кода его не открыть (код показывается преподавателю один раз)
    // шифрование выключено — пакет тоже без шифрования
    let pd = (parts.session || parts.journal || parts.results) && super::vault::is_on();
    // код — ключ этих данных (файл ключа или код восстановления открывает и пакет);
    // шифрование не включено — одноразовый код
    let code = if !pd { String::new() } else { super::vault::recovery_code().unwrap_or_else(|_| super::vault::new_pack_code()) };
    if pd {
        busy(core, "Шифрую", 0, 0);
        bytes = super::vault::seal_pack(&code, &bytes);
    }
    busy(core, "Записываю файл", 0, 0);
    std::fs::write(dest, &bytes).map_err(|e| format!("не удалось сохранить: {}", e))?;
    Ok(Json::obj().with("path", dest).with("bytes", bytes.len()).with("counts", counts).with("code", code))
}

/// Содержимое пакета: зашифрованный — кодом. Без кода — ошибка «PACK_CODE».
fn pack_bytes(path: &str, code: &str) -> Result<Vec<u8>, String> {
    let data = std::fs::read(path).map_err(|e| format!("не удалось открыть: {}", e))?;
    if super::vault::is_pack(&data) {
        if code.trim().is_empty() {
            return Err("PACK_CODE".into());
        }
        // «PACK_CODE» — интерфейс попросит файл ключа или код
        return super::vault::open_pack(code, &data).map_err(|_| "PACK_CODE: файл переноса зашифрован другим ключом — выберите файл ключа того компьютера или введите его код восстановления".to_string());
    }
    Ok(data)
}

/// Что лежит в файле экспорта.
pub fn inspect(path: &str, code: &str) -> Result<Json, String> {
    let data = pack_bytes(path, code)?;
    let z = ZipArchive::open(&data).map_err(|_| "Это не файл экспорта «Проверки заданий»".to_string())?;
    let m = z.read_string("manifest.json").and_then(|t| json::parse(&t).ok()).ok_or("В файле нет описания (manifest.json) — это не экспорт приложения")?;
    if m.get("type").str_or("") != KIND {
        return Err("Это не файл экспорта «Проверки заданий»".into());
    }
    Ok(m)
}

/// Импорт выбранных частей. Текущее состояние запоминается — «Отменить» вернёт его.
pub fn import(core: &Core, path: &str, want: Parts, code: &str) -> Result<Json, String> {
    busy(core, "Открываю и расшифровываю файл", 0, 0);
    let m = inspect(path, code)?;
    let data = pack_bytes(path, code)?;
    let z = ZipArchive::open(&data)?;
    let has = Parts::from_json(m.get("parts"));
    let dd = core.data_dir.clone();
    core.snapshot("импорт из файла");
    let mut done: Vec<&str> = Vec::new();
    // файлы: внутренние — на свои места в папке данных, внешние — в imported/<время>
    let old_dd = m.get("data_dir").str_or("");
    let stamp = now_s();
    let mut remap: Vec<(String, String)> = Vec::new();
    if want.session && has.session {
        let total = m.get("files").as_arr().len();
        for (i, f) in m.get("files").as_arr().iter().enumerate() {
            if i % 5 == 0 {
                busy(core, &format!("Распаковываю файлы работ: {} из {}", i, total), i, total);
            }
            let (orig, entry) = (f.get("orig").str_or(""), f.get("entry").str_or(""));
            if entry.contains("..") {
                continue;
            }
            let Some(b) = z.read(&entry) else { continue };
            // импорт на том же компьютере: исходный файл на месте и не изменился — берём его
            // (копия получила бы «сейчас» вместо времени сдачи; так чинятся и старые файлы экспорта)
            if !entry.starts_with("data/") && super::vault::read(&orig).map(|x| x == b).unwrap_or(false) {
                remap.push((orig.clone(), orig));
                continue;
            }
            let target: PathBuf = if let Some(rel) = entry.strip_prefix("data/") {
                dd.join(rel)
            } else {
                dd.join("imported").join(stamp.to_string()).join(entry.trim_start_matches("files/"))
            };
            if let Some(parent) = target.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if super::vault::read(&target).map(|x| x == b).unwrap_or(false) {
                // уже на месте (тот же компьютер) — не перезаписываем, время файла сохраняется
                remap.push((orig, target.to_string_lossy().to_string()));
                continue;
            }
            // файлы студентов в папке данных — только зашифрованными
            let saved = if target.starts_with(&dd) { super::vault::write(&target, &b) } else { std::fs::write(&target, &b) };
            if saved.is_ok() {
                let mt = f.get("mtime").f64_or(0.0) as u64;
                if mt > 0 {
                    if let Ok(fh) = std::fs::OpenOptions::new().write(true).open(&target) {
                        let _ = fh.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(mt));
                    }
                }
                remap.push((orig, target.to_string_lossy().to_string()));
            }
        }
        if let Some(mut text) = z.read_string("session.json") {
            // длинные пути — раньше коротких
            remap.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
            for (from, to) in &remap {
                text = text.replace(&json_str(from), &json_str(to));
            }
            if !old_dd.is_empty() {
                text = text.replace(&json_str(&old_dd), &json_str(&dd.to_string_lossy()));
            }
            let text = if want.merge_session.unwrap_or(want.merge) {
                let cur = super::vault::read_to_string(dd.join("session.json")).ok().and_then(|t| json::parse(&t).ok()).unwrap_or(Json::Null);
                session_merge(&cur, &json::parse(&text).unwrap_or(Json::Null)).to_string()
            } else {
                text
            };
            super::vault::write(dd.join("session.json"), text).map_err(|e| e.to_string())?;
            done.push("работы и результаты");
        }
    }
    if want.journal && has.journal {
        if let Some(t) = z.read_string("journal.json") {
            let t = if want.merge_journal.unwrap_or(want.merge) {
                let cur = super::vault::read_to_string(dd.join("journal.json")).ok().and_then(|t| json::parse(&t).ok()).unwrap_or(Json::Null);
                journal_merge(&cur, &json::parse(&t).unwrap_or(Json::Null)).pretty()
            } else {
                t
            };
            super::vault::write(dd.join("journal.json"), t).map_err(|e| e.to_string())?;
            done.push("журнал групп");
        }
    }
    let unpack = |prefix: &str| -> usize {
        let mut n = 0;
        for name in z.names() {
            if let Some(rel) = name.strip_prefix(prefix) {
                if rel.is_empty() || rel.contains("..") || name.ends_with('/') {
                    continue;
                }
                if let Some(b) = z.read(name) {
                    let t = dd.join(prefix.trim_start_matches("data/")).join(rel);
                    if let Some(p) = t.parent() {
                        let _ = std::fs::create_dir_all(p);
                    }
                    let saved = if prefix == "data/fonts/" { std::fs::write(&t, b) } else { super::vault::write(&t, b) };
                    if saved.is_ok() {
                        n += 1;
                    }
                }
            }
        }
        n
    };
    if want.journal && has.journal {
        if let Some(t) = z.read_string("data/calibration.json") {
            let _ = std::fs::write(dd.join("calibration.json"), t);
        }
        if unpack("data/archive/") > 0 {
            done.push("архив прошлых лет");
        }
    }
    if want.results && has.results && want.wipe {
        // кэш заменяется целиком
        let _ = std::fs::remove_dir_all(dd.join("results"));
    }
    if want.results && has.results && unpack("data/results/") > 0 {
        done.push("кэш результатов");
    }
    if (want.settings && has.settings) || (want.looks && has.looks) {
        if let Some(t) = z.read_string("settings.json") {
            let incoming = json::parse(&t).map_err(|_| "повреждены настройки в файле".to_string())?;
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
                            if let Some(old) = mine.as_arr().iter().find(|o| o.get("id").str_or("") == p.get("id").str_or("")) {
                                p.set("api_key", old.get("api_key").clone());
                            }
                        }
                        p
                    })
                    .collect();
                if !provs.is_empty() {
                    next.set("providers", Json::Arr(provs));
                }
                if incoming.get("moodle_ws").get("token").str_or("").is_empty() && !cur.get("moodle_ws").is_null() {
                    next.set("moodle_ws", cur.get("moodle_ws").clone());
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
                unpack("data/fonts/");
                done.push("оформление");
            }
            std::fs::write(dd.join("settings.json"), cur.to_string()).map_err(|e| e.to_string())?;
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
