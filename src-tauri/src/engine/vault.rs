//! Шифрование персональных данных в папке приложения (152-ФЗ).
//!
//! Всё, где есть ФИО, оценки и тексты работ студентов (работы и результаты проверки,
//! журнал, архив, кэш, страницы-картинки, файлы из Moodle, резервные копии), лежит на
//! диске зашифрованным (ChaCha20-Poly1305). Ключ — случайный, хранится в `vault.json`
//! защищённым учётной записью Windows (DPAPI): другой пользователь или другой компьютер
//! расшифровать его не может. На новом компьютере (или после переустановки Windows)
//! данные открываются кодом восстановления — его приложение показывает в настройках.
//!
//! Чтение понимает и старые незашифрованные файлы — они шифруются при первом запуске
//! (`migrate`) и при следующей записи.

use super::crypto;
use super::json::{self, Json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MAGIC: &[u8; 4] = b"PVX1";
const AAD: &[u8] = b"proverka-vault-v1";
const CHECK: &[u8] = b"proverka-check";

/// Ключ одной папки данных.
struct Slot {
    dir: PathBuf,
    key: Option<[u8; 32]>,
    /// ключ есть, но не открылся (другой пользователь Windows, нет файла ключа)
    locked: bool,
}

struct State {
    slots: Vec<Slot>,
    /// папка данных, открытая последней (приложение работает с одной)
    cur: Option<PathBuf>,
}

static ST: Mutex<State> = Mutex::new(State { slots: Vec::new(), cur: None });

fn st() -> std::sync::MutexGuard<'static, State> {
    ST.lock().unwrap_or_else(|e| e.into_inner())
}

/// Папка данных, к которой относится путь (самая длинная подходящая), иначе текущая.
fn dir_for(path: Option<&Path>) -> Option<PathBuf> {
    let s = st();
    if let Some(p) = path {
        if let Some(sl) = s.slots.iter().filter(|sl| p.starts_with(&sl.dir)).max_by_key(|sl| sl.dir.as_os_str().len()) {
            return Some(sl.dir.clone());
        }
    }
    s.cur.clone()
}

fn slot_state(dir: &Path) -> (Option<[u8; 32]>, bool) {
    st().slots.iter().find(|sl| sl.dir == dir).map(|sl| (sl.key, sl.locked)).unwrap_or((None, false))
}

fn set_slot(dir: &Path, key: Option<[u8; 32]>, locked: bool) {
    let mut s = st();
    match s.slots.iter_mut().find(|sl| sl.dir == dir) {
        Some(sl) => {
            sl.key = key;
            sl.locked = locked;
        }
        None => s.slots.push(Slot { dir: dir.to_path_buf(), key, locked }),
    }
}

fn cur_dir() -> Result<PathBuf, String> {
    st().cur.clone().ok_or_else(|| "папка данных не выбрана".to_string())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}
fn unhex(s: &str) -> Vec<u8> {
    let s = s.trim();
    (0..s.len() / 2).filter_map(|i| u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()).collect()
}

fn meta_path(dir: &Path) -> PathBuf {
    dir.join("vault.json")
}

fn seal_with(key: &[u8; 32], plain: &[u8]) -> Vec<u8> {
    let nonce: [u8; 12] = crypto::random(12).try_into().unwrap_or([7u8; 12]);
    let mut out = Vec::with_capacity(plain.len() + 32);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&crypto::seal(key, &nonce, AAD, plain));
    out
}

fn open_with(key: &[u8; 32], data: &[u8]) -> Option<Vec<u8>> {
    if !is_sealed(data) || data.len() < 4 + 12 + 16 {
        return None;
    }
    let nonce: [u8; 12] = data[4..16].try_into().ok()?;
    crypto::open(key, &nonce, AAD, &data[16..])
}

pub fn is_sealed(data: &[u8]) -> bool {
    data.len() >= 4 && &data[..4] == MAGIC
}

/// Как хранится ключ: «account» — защищён учётной записью Windows (и есть файл ключа
/// на случай переезда), «file» — только в файле ключа (флешка): без файла данные не открыть.
#[derive(Clone, Debug, PartialEq)]
pub struct Meta {
    pub mode: String,
    pub key_file: String,
    pub shown: bool,
}

fn write_meta(dir: &Path, key: &[u8; 32], m: &Meta) -> bool {
    let mut doc = Json::obj()
        .with("v", 1)
        .with("mode", m.mode.as_str())
        .with("check", hex(&seal_with(key, CHECK)))
        .with("key_file", m.key_file.as_str())
        .with("recovery_shown", m.shown)
        .with("note", "Ключ шифрования данных «Проверки заданий». Без него, файла ключа или кода восстановления данные не открыть.");
    if m.mode != "file" {
        let Some(wrapped) = crypto::protect_key(key) else { return false };
        doc.set("wrapped", hex(&wrapped));
    }
    let tmp = dir.join("vault.json.tmp");
    std::fs::write(&tmp, doc.pretty()).is_ok() && std::fs::rename(&tmp, meta_path(dir)).is_ok()
}

fn read_meta(dir: &Path) -> Option<Json> {
    std::fs::read_to_string(meta_path(dir)).ok().and_then(|t| json::parse(&t).ok())
}

pub fn meta() -> Meta {
    cur_dir().map(|d| meta_in(&d)).unwrap_or(Meta { mode: "account".into(), key_file: String::new(), shown: false })
}

pub fn meta_in(dir: &Path) -> Meta {
    let m = read_meta(dir).unwrap_or(Json::Null);
    Meta { mode: m.get("mode").str_or("account"), key_file: m.get("key_file").str_or(""), shown: m.get("recovery_shown").bool_or(false) }
}

/// Имя файла ключа.
pub const KEY_FILE_NAME: &str = "Проверка заданий — ключ шифрования.pvkey";

/// Содержимое файла ключа.
fn key_file_text(key: &[u8; 32]) -> String {
    Json::obj()
        .with("type", "proverka-key")
        .with("v", 1)
        .with("key", crypto::to_code(key))
        .with("check", hex(&seal_with(key, CHECK)))
        .with("note", "Файл ключа «Проверки заданий». Им расшифровываются данные приложения, резервные копии и пакеты переноса. Храните его отдельно от компьютера (флешка, сейф) и никому не передавайте.")
        .pretty()
}

/// Ключ из файла ключа (или None — не файл ключа).
pub fn key_from_file(path: &str) -> Option<[u8; 32]> {
    let t = std::fs::read_to_string(path).ok()?;
    let j = json::parse(t.trim_start_matches('\u{feff}')).ok()?;
    if j.get("type").str_or("") != "proverka-key" {
        return None;
    }
    let k: [u8; 32] = crypto::from_code(&j.get("key").str_or(""), 32)?.try_into().ok()?;
    (open_with(&k, &unhex(&j.get("check").str_or(""))).as_deref() == Some(CHECK)).then_some(k)
}

/// Код восстановления из файла ключа (для пакетов переноса).
pub fn code_from_file(path: &str) -> Result<String, String> {
    key_from_file(path).map(|k| crypto::to_code(&k)).ok_or_else(|| "это не файл ключа «Проверки заданий» или он повреждён".to_string())
}

/// Папка «Документы» пользователя: туда при первом запуске кладётся файл ключа.
fn documents_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let docs = home.join("Documents");
    if docs.is_dir() { docs } else { home }
}

/// Где искать файл ключа в режиме «только по файлу»: сохранённый путь, затем
/// корень каждого диска (флешка могла получить другую букву).
fn find_key_file(saved: &str) -> Option<(String, [u8; 32])> {
    let mut cands: Vec<String> = Vec::new();
    if !saved.is_empty() {
        cands.push(saved.to_string());
    }
    #[cfg(windows)]
    for d in b'D'..=b'Z' {
        cands.push(format!("{}:\\{}", d as char, KEY_FILE_NAME));
    }
    cands.into_iter().find_map(|c| key_from_file(&c).map(|k| (c, k)))
}

/// Подготовить шифрование для папки данных: загрузить ключ или создать новый
/// (и сразу сохранить файл ключа в «Документы»).
pub fn init(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    let prev_dir = st().cur.clone();
    let prev_key = prev_dir.and_then(|c| slot_state(&c).0);
    st().cur = Some(dir.to_path_buf());
    if let Some(m) = read_meta(dir) {
        let check = unhex(&m.get("check").str_or(""));
        let good = |k: &[u8; 32]| open_with(k, &check).as_deref() == Some(CHECK);
        let key = if m.get("mode").str_or("account") == "file" {
            find_key_file(&m.get("key_file").str_or("")).map(|x| x.1)
        } else {
            crypto::unprotect_key(&unhex(&m.get("wrapped").str_or(""))).and_then(|k| <[u8; 32]>::try_from(k.as_slice()).ok())
        };
        match key {
            Some(k) if good(&k) => set_slot(dir, Some(k), false),
            _ => set_slot(dir, None, true),
        }
        return;
    }
    // ключа нет: тот же, что у прошлой папки данных (переезд), или новый
    let fresh = prev_key.is_none();
    let k = prev_key.unwrap_or_else(|| crypto::random(32).try_into().unwrap_or([0u8; 32]));
    let mut kf = String::new();
    if fresh && !cfg!(test) {
        let p = documents_dir().join(KEY_FILE_NAME);
        if p.exists() || std::fs::write(&p, key_file_text(&k)).is_ok() {
            if key_from_file(&p.to_string_lossy()) == Some(k) {
                kf = p.to_string_lossy().to_string();
            }
        }
    }
    if write_meta(dir, &k, &Meta { mode: "account".into(), key_file: kf, shown: false }) {
        set_slot(dir, Some(k), false);
    }
}

/// Сохранить файл ключа (на флешку, в надёжное место).
pub fn save_key_file(path: &str) -> Result<(), String> {
    save_key_file_in(&cur_dir()?, path)
}

pub fn save_key_file_in(dir: &Path, path: &str) -> Result<(), String> {
    let k = key_in(dir)?.ok_or("шифрование не включено")?;
    std::fs::write(path, key_file_text(&k)).map_err(|e| format!("не удалось сохранить файл ключа: {}", e))?;
    if key_from_file(path) != Some(k) {
        return Err("файл ключа записался с ошибкой — сохраните ещё раз".into());
    }
    let mut m = meta_in(dir);
    m.key_file = path.to_string();
    m.shown = true;
    write_meta(dir, &k, &m);
    Ok(())
}

/// Сменить режим: «file» — ключ только в файле (по `path`), «account» — учётная запись Windows.
pub fn set_mode(mode: &str, path: &str) -> Result<(), String> {
    set_mode_in(&cur_dir()?, mode, path)
}

pub fn set_mode_in(dir: &Path, mode: &str, path: &str) -> Result<(), String> {
    let k = key_in(dir)?.ok_or("шифрование не включено")?;
    let mut m = meta_in(dir);
    if mode == "file" {
        if path.trim().is_empty() {
            return Err("Выберите, куда сохранить файл ключа (лучше — на флешку)".into());
        }
        save_key_file_in(dir, path)?;
        m.key_file = path.to_string();
        m.mode = "file".into();
        m.shown = true;
    } else {
        m.mode = "account".into();
    }
    if !write_meta(dir, &k, &m) {
        return Err("не удалось сохранить настройки ключа".into());
    }
    Ok(())
}

pub fn is_locked() -> bool {
    cur_dir().map(|d| slot_state(&d).1).unwrap_or(false)
}

pub fn is_on() -> bool {
    cur_dir().map(|d| slot_state(&d).0.is_some()).unwrap_or(false)
}

const LOCKED_MSG: &str = "данные зашифрованы, а ключ не открылся — откройте их файлом ключа или кодом восстановления (Настройки → Приватность и шифрование)";

fn key_in(dir: &Path) -> Result<Option<[u8; 32]>, String> {
    let (k, locked) = slot_state(dir);
    if locked {
        return Err(LOCKED_MSG.into());
    }
    Ok(k)
}

/// Ключ для файла: по папке данных, в которой он лежит (иначе — текущей).
fn key_for(path: Option<&Path>) -> Result<Option<[u8; 32]>, String> {
    match dir_for(path) {
        Some(d) => key_in(&d),
        None => Ok(None),
    }
}

/// Зашифровать байты текущим ключом (нет ключа — как есть).
pub fn seal(plain: &[u8]) -> Result<Vec<u8>, String> {
    seal_for(None, plain)
}

fn seal_for(path: Option<&Path>, plain: &[u8]) -> Result<Vec<u8>, String> {
    Ok(match key_for(path)? {
        Some(k) => seal_with(&k, plain),
        None => plain.to_vec(),
    })
}

/// Расшифровать байты (незашифрованные — как есть).
pub fn open(data: Vec<u8>) -> Result<Vec<u8>, String> {
    open_for(None, data)
}

fn open_for(path: Option<&Path>, data: Vec<u8>) -> Result<Vec<u8>, String> {
    if !is_sealed(&data) {
        return Ok(data);
    }
    // файл мог быть зашифрован ключом другой открытой папки (переезд данных)
    if let Some(k) = key_for(path)? {
        if let Some(p) = open_with(&k, &data) {
            return Ok(p);
        }
    }
    let keys: Vec<[u8; 32]> = st().slots.iter().filter_map(|s| s.key).collect();
    keys.iter().find_map(|k| open_with(k, &data)).ok_or_else(|| if key_for(path).ok().flatten().is_none() { "файл зашифрован, а ключа нет".to_string() } else { "файл зашифрован другим ключом или повреждён".to_string() })
}

/// Записать файл зашифрованным. Если хранилище заблокировано — не пишет (иначе
/// пустые данные затёрли бы зашифрованные).
pub fn write(path: impl AsRef<Path>, data: impl AsRef<[u8]>) -> std::io::Result<()> {
    let p = path.as_ref();
    let b = seal_for(Some(p), data.as_ref()).map_err(std::io::Error::other)?;
    std::fs::write(p, b)
}

pub fn read(path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
    let p = path.as_ref();
    let b = std::fs::read(p)?;
    open_for(Some(p), b).map_err(std::io::Error::other)
}

pub fn read_to_string(path: impl AsRef<Path>) -> std::io::Result<String> {
    let b = read(path)?;
    String::from_utf8(b).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// Для внешней программы (Word, проводник): зашифрованный файл расшифровывается во
/// временную папку (очищается при запуске и выходе), незашифрованный — как есть.
pub fn plain_path(path: &str) -> Result<String, String> {
    let Ok(b) = std::fs::read(path) else { return Ok(path.to_string()) };
    if !is_sealed(&b) {
        return Ok(path.to_string());
    }
    let plain = open_for(Some(Path::new(path)), b)?;
    let dir = temp_dir();
    let _ = std::fs::create_dir_all(&dir);
    let name = Path::new(path).file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "файл".into());
    let mut out = dir.join(&name);
    let mut n = 2;
    while out.exists() && std::fs::read(&out).map(|x| x != plain).unwrap_or(true) {
        out = dir.join(format!("{}_{}", n, name));
        n += 1;
    }
    std::fs::write(&out, &plain).map_err(|e| e.to_string())?;
    Ok(out.to_string_lossy().to_string())
}

fn temp_dir() -> PathBuf {
    cur_dir().unwrap_or_else(|_| std::env::temp_dir()).join("открытые-файлы")
}

/// Удалить расшифрованные копии (при запуске и выходе).
pub fn clean_temp() {
    let _ = std::fs::remove_dir_all(temp_dir());
}

/// Папки и файлы с персональными данными (относительно папки данных).
pub const PD_FILES: &[&str] = &["session.json", "journal.json", "lessons.json", "remarks.json"];
pub const PD_DIRS: &[&str] = &["results", "pages", "moodle", "imported", "undo", "backups", "archive"];

/// Зашифровать старые незашифрованные файлы с персональными данными.
/// Возвращает, сколько файлов зашифровано.
pub fn migrate(dir: &Path) -> usize {
    if key_in(dir).ok().flatten().is_none() {
        return 0;
    }
    let mut n = 0;
    let mut one = |p: &Path| {
        let name = p.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        if name.ends_with(".tmp") || name == "what.txt" || name == "vault.json" || name == "settings.json" {
            return;
        }
        if let Ok(b) = std::fs::read(p) {
            if !is_sealed(&b) && write(p, &b).is_ok() {
                n += 1;
            }
        }
    };
    for f in PD_FILES {
        let p = dir.join(f);
        if p.is_file() {
            one(&p);
        }
    }
    fn walk(d: &Path, f: &mut dyn FnMut(&Path), depth: usize) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth < 6 {
                    walk(&p, f, depth + 1);
                }
            } else {
                f(&p);
            }
        }
    }
    for d in PD_DIRS {
        walk(&dir.join(d), &mut one, 0);
    }
    n
}

/// Сколько файлов с персональными данными зашифровано / не зашифровано.
pub fn stats(dir: &Path) -> (usize, usize) {
    let (mut enc, mut plain) = (0, 0);
    let mut one = |p: &Path| {
        let mut head = [0u8; 4];
        let ok = std::fs::File::open(p).and_then(|mut f| {
            use std::io::Read;
            f.read_exact(&mut head)
        });
        let name = p.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        if ok.is_ok() && &head == MAGIC {
            enc += 1;
        } else if name != "what.txt" && name != "settings.json" && !name.ends_with(".tmp") {
            plain += 1;
        }
    };
    for f in PD_FILES {
        let p = dir.join(f);
        if p.is_file() {
            one(&p);
        }
    }
    fn walk(d: &Path, f: &mut dyn FnMut(&Path), depth: usize) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth < 6 {
                    walk(&p, f, depth + 1);
                }
            } else {
                f(&p);
            }
        }
    }
    for d in PD_DIRS {
        walk(&dir.join(d), &mut one, 0);
    }
    (enc, plain)
}

/// Код восстановления (ключ, записанный буквами и цифрами).
pub fn recovery_code() -> Result<String, String> {
    recovery_code_in(&cur_dir()?)
}

pub fn recovery_code_in(dir: &Path) -> Result<String, String> {
    let k = key_in(dir)?.ok_or("шифрование не включено")?;
    Ok(crypto::to_code(&k))
}

/// Отметить, что код восстановления показан преподавателю.
pub fn mark_shown() {
    if let Ok(d) = cur_dir() {
        if let Some(k) = slot_state(&d).0 {
            let mut m = meta_in(&d);
            m.shown = true;
            write_meta(&d, &k, &m);
        }
    }
}

pub fn recovery_shown() -> bool {
    meta().shown
}

/// Открыть данные кодом восстановления или файлом ключа. В режиме «account» ключ
/// снова защищается учётной записью этого компьютера.
pub fn unlock(code: &str, key_file: &str) -> Result<(), String> {
    unlock_in(&cur_dir()?, code, key_file)
}

pub fn unlock_in(dir: &Path, code: &str, key_file: &str) -> Result<(), String> {
    let k: [u8; 32] = if !key_file.trim().is_empty() {
        key_from_file(key_file).ok_or("это не файл ключа «Проверки заданий» или он повреждён")?
    } else {
        crypto::from_code(code, 32).and_then(|v| v.try_into().ok()).ok_or("код не похож на код восстановления: 52 буквы и цифры")?
    };
    if let Some(m) = read_meta(dir) {
        if open_with(&k, &unhex(&m.get("check").str_or(""))).as_deref() != Some(CHECK) {
            return Err(if key_file.is_empty() { "код не подходит к данным в этой папке" } else { "этот файл ключа — от других данных" }.into());
        }
    }
    let mut m = meta_in(dir);
    m.shown = true;
    if !key_file.trim().is_empty() {
        m.key_file = key_file.to_string();
    }
    if !write_meta(dir, &k, &m) {
        return Err("не удалось сохранить ключ".into());
    }
    set_slot(dir, Some(k), false);
    Ok(())
}

// ---------- пакет переноса: шифруется кодом, а не ключом этого компьютера ----------

const PACK: &[u8; 4] = b"PVP1";

/// Зашифровать пакет кодом (код показывается преподавателю при сохранении).
pub fn seal_pack(code: &str, data: &[u8]) -> Vec<u8> {
    let salt = crypto::random(16);
    let k = crypto::key_from_code(code, &salt);
    let nonce: [u8; 12] = crypto::random(12).try_into().unwrap_or([9u8; 12]);
    let mut out = Vec::with_capacity(data.len() + 64);
    out.extend_from_slice(PACK);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&crypto::seal(&k, &nonce, PACK, data));
    out
}

pub fn is_pack(data: &[u8]) -> bool {
    data.len() > 4 + 16 + 12 + 16 && &data[..4] == PACK
}

pub fn open_pack(code: &str, data: &[u8]) -> Result<Vec<u8>, String> {
    if !is_pack(data) {
        return Ok(data.to_vec());
    }
    let k = crypto::key_from_code(code, &data[4..20]);
    let nonce: [u8; 12] = data[20..32].try_into().map_err(|_| "пакет повреждён")?;
    crypto::open(&k, &nonce, PACK, &data[32..]).ok_or_else(|| "код не подходит к этому пакету".to_string())
}

/// Код для пакета переноса: 16 букв и цифр.
pub fn new_pack_code() -> String {
    crypto::to_code(&crypto::random(10))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_lock_unlock_pack() {
        let dir = std::env::temp_dir().join(format!("pv-vault-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        init(&dir);
        assert!(slot_state(&dir).0.is_some() && !slot_state(&dir).1);
        let f = dir.join("session.json");
        write(&f, "{\"works\":[\"Лесовиков Иван\"]}").unwrap();
        let raw = std::fs::read(&f).unwrap();
        assert!(is_sealed(&raw) && !String::from_utf8_lossy(&raw).contains("Лесовиков"));
        assert!(read_to_string(&f).unwrap().contains("Лесовиков"));
        // старый незашифрованный файл читается и шифруется миграцией
        std::fs::create_dir_all(dir.join("results")).unwrap();
        std::fs::write(dir.join("results").join("a.json"), "Медовикова Анна").unwrap();
        assert_eq!(migrate(&dir), 1);
        assert_eq!(read_to_string(dir.join("results").join("a.json")).unwrap(), "Медовикова Анна");
        assert_eq!(stats(&dir), (2, 0));
        // расшифрованная копия для Word
        let p = plain_path(&f.to_string_lossy()).unwrap();
        assert!(std::fs::read_to_string(&p).unwrap().contains("Лесовиков"));
        let _ = std::fs::remove_file(&p);
        // код восстановления
        let code = recovery_code_in(&dir).unwrap();
        assert!(unlock_in(&dir, "AAAA-BBBB", "").is_err());
        unlock_in(&dir, &code, "").unwrap();
        // файл ключа и режим «только по файлу»
        let kf = dir.join("key.pvkey").to_string_lossy().to_string();
        save_key_file_in(&dir, &kf).unwrap();
        assert_eq!(code_from_file(&kf).unwrap(), code);
        set_mode_in(&dir, "file", &kf).unwrap();
        init(&dir);
        assert!(!slot_state(&dir).1);
        std::fs::rename(&kf, dir.join("moved.pvkey")).unwrap();
        init(&dir);
        assert!(slot_state(&dir).1 && read_to_string(&f).is_err());
        assert!(write(&f, "пусто").is_err(), "заблокировано — не перезаписывать");
        unlock_in(&dir, "", &dir.join("moved.pvkey").to_string_lossy()).unwrap();
        assert!(read_to_string(&f).unwrap().contains("Лесовиков"));
        set_mode_in(&dir, "account", "").unwrap();
        // пакет переноса
        let pc = new_pack_code();
        let sealed = seal_pack(&pc, b"zipdata");
        assert!(is_pack(&sealed));
        assert_eq!(open_pack(&pc, &sealed).unwrap(), b"zipdata");
        assert!(open_pack("WRONG-CODE", &sealed).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
