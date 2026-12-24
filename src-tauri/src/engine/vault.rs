//! Шифрование персональных данных в папке приложения (152-ФЗ).
//!
//! Всё, где есть ФИО, оценки и тексты работ студентов (работы и результаты проверки,
//! журнал, архив, кэш, страницы-картинки, файлы из Moodle, резервные копии), лежит на
//! диске зашифрованным (AES-256-GCM; старый профиль: ChaCha20-Poly1305). Ключ — случайный, хранится в `vault.json`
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

const MAGIC2: &[u8; 4] = b"PVX2";
const MAGIC: &[u8; 4] = b"PVX1";
const AAD: &[u8] = b"proverka-vault-v1";
const CHECK: &[u8] = b"proverka-check";

/// Ключ одной папки данных.
struct Slot {
    dir: PathBuf,
    v2: bool,
    key: Option<[u8; 32]>,
    /// ключ есть, но не открылся (другой пользователь Windows, нет файла ключа)
    locked: bool,
}

impl Drop for Slot {
    fn drop(&mut self) {
        if let Some(key) = self.key.as_mut() {
            crypto::wipe(key);
        }
    }
}

struct State {
    slots: Vec<Slot>,
    /// папка данных, открытая последней (приложение работает с одной)
    cur: Option<PathBuf>,
}

// Запись файлов не должна пересекаться с фиксацией нового ключа.
static FILE_WRITES: Mutex<()> = Mutex::new(());
// В отладочном профиле смена пароля может удерживать FILE_WRITES дольше
// тайм-аута очереди. Разводим эти два теста, не меняя тайм-аут и шифрование.
#[cfg(test)]
pub(super) static TEST_VAULT_ROTATION: Mutex<()> = Mutex::new(());
const ROTATION: &str = "vault-rotation.json";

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
    let v2 = read_meta(dir).is_some_and(|m| m.get("v").as_f64() == Some(2.0));
    let mut s = st();
    match s.slots.iter_mut().find(|sl| sl.dir == dir) {
        Some(sl) => {
            if let Some(old) = sl.key.as_mut() {
                crypto::wipe(old);
            }
            sl.key = key;
            sl.locked = locked;
            sl.v2 = v2;
        }
        None => s.slots.push(Slot { dir: dir.to_path_buf(), key, locked, v2 }),
    }
}

fn cur_dir() -> Result<PathBuf, String> {
    st().cur.clone().ok_or_else(|| "папка данных не выбрана".to_string())
}

pub(super) fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}
pub(super) fn unhex(s: &str) -> Vec<u8> {
    let s = s.trim();
    (0..s.len() / 2).filter_map(|i| u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()).collect()
}

fn meta_path(dir: &Path) -> PathBuf {
    dir.join("vault.json")
}

#[cfg(test)]
fn seal_with(key: &[u8; 32], plain: &[u8]) -> Result<Vec<u8>, String> {
    seal_for_version(true, key, plain)
}

fn seal_for_version(v2: bool, key: &[u8; 32], plain: &[u8]) -> Result<Vec<u8>, String> {
    let nonce = crypto::random_array::<12>()?;
    let mut out = Vec::with_capacity(plain.len() + 32);
    out.extend_from_slice(if v2 { MAGIC2 } else { MAGIC });
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&crypto::seal(v2, key, &nonce, if v2 { MAGIC2 } else { AAD }, plain)?);
    Ok(out)
}

fn open_with(key: &[u8; 32], data: &[u8]) -> Option<Vec<u8>> {
    if !is_sealed(data) || data.len() < 4 + 12 + 16 {
        return None;
    }
    let nonce: [u8; 12] = data[4..16].try_into().ok()?;
    let v2 = data.starts_with(MAGIC2);
    crypto::open(v2, key, &nonce, if v2 { MAGIC2 } else { AAD }, &data[16..])
}

pub fn is_sealed(data: &[u8]) -> bool {
    data.starts_with(MAGIC) || data.starts_with(MAGIC2)
}

/// Как хранится ключ: «account» — защищён учётной записью Windows (и есть файл ключа
/// на случай переезда), «file» — только в файле ключа (флешка): без файла данные не открыть.
#[derive(Clone, Debug, PartialEq)]
pub struct Meta {
    pub v2: bool,
    pub mode: String,
    pub key_file: String,
    pub shown: bool,
    /// пароль входа: без него ключ не открывается (ни учётной записью Windows, ни файлом ключа)
    pub pw: Option<Pw>,
    /// автоблокировка после бездействия, минут (0 — нет)
    pub autolock: u32,
}

/// Пароль входа: соль и число итераций PBKDF2, ключ данных, зашифрованный ключом из
/// пароля (в режиме «account»; в режиме «file» он лежит в файле ключа), и проверка пароля.
#[derive(Clone, Debug, PartialEq)]
pub struct Pw {
    pub kdf: String,
    pub salt: Vec<u8>,
    pub iter: u32,
    pub sealed: Vec<u8>,
    pub check: Vec<u8>,
}

/// Итераций PBKDF2-HMAC-SHA256 для пароля входа (≈0,2–0,4 с на попытку).
pub const PW_ITER: u32 = 150_000;

const ARGON: &str = "argon2id-v19-m19456-t2-p1";
const PBKDF: &str = "pbkdf2-sha256";
fn pw_key(kdf: &str, pw: &str, salt: &[u8], iter: u32) -> Result<[u8; 32], String> {
    match kdf {
        ARGON if iter == 2 => crypto::argon_key(pw.as_bytes(), salt),
        PBKDF if salt.len() == 16 && (1..=1_000_000).contains(&iter) => Ok(crypto::pbkdf2(pw.as_bytes(), salt, iter)),
        _ => Err("неизвестный или повреждённый профиль ключа".into())
    }
}

fn write_meta(dir: &Path, key: &[u8; 32], m: &Meta) -> bool {
    let Ok(check) = seal_for_version(m.v2, key, CHECK) else { return false };
    let mut doc = Json::obj()
        .with("v", if m.v2 { 2 } else { 1 })
        .with("mode", m.mode.as_str())
        .with("check", hex(&check))
        .with("key_file", m.key_file.as_str())
        .with("recovery_shown", m.shown)
        .with("autolock", m.autolock)
        .with("note", "Ключ шифрования данных «Проверки заданий». Без него, файла ключа или кода восстановления данные не открыть.");
    match &m.pw {
        Some(pw) => {
            // с паролем ключ учётной записью Windows не защищается — только паролем
            let mut j = Json::obj().with("kdf", pw.kdf.as_str()).with("salt", hex(&pw.salt)).with("iter", pw.iter).with("check", hex(&pw.check));
            if m.mode != "file" {
                j.set("sealed", hex(&pw.sealed));
            }
            doc.set("pw", j);
        }
        None => {
            if m.mode != "file" {
                let Some(wrapped) = crypto::protect_key(key) else { return false };
                doc.set("wrapped", hex(&wrapped));
            }
        }
    }
    write_atomic(&meta_path(dir), doc.pretty().as_bytes()).is_ok()
}

pub(super) fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut name = path.file_name().ok_or_else(|| std::io::Error::other("нет имени файла"))?.to_os_string();
    name.push(".tmp");
    let tmp = path.with_file_name(name);
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(data)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(tmp, path)
}

fn read_meta(dir: &Path) -> Option<Json> {
    std::fs::read_to_string(meta_path(dir)).ok().and_then(|t| json::parse(&t).ok())
}

pub fn meta() -> Meta {
    cur_dir().map(|d| meta_in(&d)).unwrap_or(Meta { v2: true, mode: "account".into(), key_file: String::new(), shown: false, pw: None, autolock: 0 })
}

pub fn meta_in(dir: &Path) -> Meta {
    let m = read_meta(dir).unwrap_or(Json::Null);
    let pw = m.get("pw");
    let pw = if pw.is_null() {
        None
    } else {
        Some(Pw { kdf: pw.get("kdf").str_or(PBKDF), salt: unhex(&pw.get("salt").str_or("")), iter: pw.get("iter").f64_or(PW_ITER as f64) as u32, sealed: unhex(&pw.get("sealed").str_or("")), check: unhex(&pw.get("check").str_or("")) })
    };
    Meta { v2: m.get("v").f64_or(1.0) == 2.0, mode: m.get("mode").str_or("account"), key_file: m.get("key_file").str_or(""), shown: m.get("recovery_shown").bool_or(false), pw, autolock: m.get("autolock").f64_or(0.0) as u32 }
}

pub fn has_password() -> bool {
    meta().pw.is_some()
}

/// Имя файла ключа.
pub const KEY_FILE_NAME: &str = "Проверка заданий — ключ шифрования.pvkey";

/// Содержимое файла ключа.
fn key_file_text(v2: bool, key: &[u8; 32]) -> Result<String, String> {
    Ok(Json::obj()
        .with("type", "proverka-key")
        .with("v", 1)
        .with("key", crypto::to_code(key))
        .with("check", hex(&seal_for_version(v2, key, CHECK)?))
        .with("note", "Файл ключа «Проверки заданий». Им расшифровываются данные приложения, резервные копии и пакеты переноса. Храните его отдельно от компьютера (флешка, сейф) и никому не передавайте.")
        .pretty())
}

/// Файл ключа, защищённый паролем (версия 2): сам по себе данные не открывает.
fn key_file_text_pw(v2: bool, key: &[u8; 32], pw: &Pw, pwk: &[u8; 32]) -> Result<String, String> {
    Ok(Json::obj()
        .with("type", "proverka-key")
        .with("v", if pw.kdf == ARGON { 3 } else { 2 })
        .with("kdf", pw.kdf.as_str())
        .with("salt", hex(&pw.salt))
        .with("iter", pw.iter)
        .with("sealed", hex(&seal_for_version(v2, pwk, key)?))
        .with("check", hex(&seal_for_version(v2, key, CHECK)?))
        .with("note", "Файл ключа «Проверки заданий», защищённый паролем: данные открываются только этим файлом вместе с паролем входа. Храните его отдельно от компьютера (флешка, сейф).")
        .pretty())
}

/// Что лежит в файле ключа: ключ как есть (v1) или ключ под паролем (v2).
pub enum KeyFile {
    Plain([u8; 32]),
    Locked { kdf: String, salt: Vec<u8>, iter: u32, sealed: Vec<u8>, check: Vec<u8> },
}

pub fn read_key_file(path: &str) -> Option<KeyFile> {
    let t = std::fs::read_to_string(path).ok()?;
    let j = json::parse(t.trim_start_matches('\u{feff}')).ok()?;
    if j.get("type").str_or("") != "proverka-key" {
        return None;
    }
    let version = j.get("v").f64_or(1.0);
    if version == 2.0 || version == 3.0 {
        let kdf = j.get("kdf").str_or(PBKDF);
        if (version == 2.0 && kdf != PBKDF) || (version == 3.0 && kdf != ARGON) { return None; }
        return Some(KeyFile::Locked { kdf, salt: unhex(&j.get("salt").str_or("")), iter: j.get("iter").f64_or(PW_ITER as f64) as u32, sealed: unhex(&j.get("sealed").str_or("")), check: unhex(&j.get("check").str_or("")) });
    }
    if version != 1.0 { return None; }
    let k: [u8; 32] = crypto::from_code(&j.get("key").str_or(""), 32)?.try_into().ok()?;
    (open_with(&k, &unhex(&j.get("check").str_or(""))).as_deref() == Some(CHECK)).then_some(KeyFile::Plain(k))
}

/// Ключ из файла ключа без пароля (или None — не файл ключа либо файл под паролем).
pub fn key_from_file(path: &str) -> Option<[u8; 32]> {
    match read_key_file(path)? {
        KeyFile::Plain(k) => Some(k),
        KeyFile::Locked { .. } => None,
    }
}

/// Ключ из файла ключа с паролем (файл v2) или без (v1).
pub fn key_from_file_pw(path: &str, pw: &str) -> Result<[u8; 32], String> {
    match read_key_file(path).ok_or("это не файл ключа «Проверки заданий» или он повреждён")? {
        KeyFile::Plain(k) => Ok(k),
        KeyFile::Locked { kdf, salt, iter, sealed, check } => {
            let pwk = pw_key(&kdf, pw, &salt, iter)?;
            let k: [u8; 32] = open_with(&pwk, &sealed).and_then(|v| v.try_into().ok()).ok_or("неверный пароль")?;
            if open_with(&k, &check).as_deref() != Some(CHECK) {
                return Err("файл ключа повреждён".into());
            }
            Ok(k)
        }
    }
}

/// Код восстановления из файла ключа (для пакетов переноса).
pub fn code_from_file(path: &str) -> Result<String, String> {
    match read_key_file(path) {
        Some(KeyFile::Plain(k)) => Ok(crypto::to_code(&k)),
        Some(KeyFile::Locked { .. }) => Err("файл ключа защищён паролем — откройте пакет кодом восстановления".into()),
        None => Err("это не файл ключа «Проверки заданий» или он повреждён".into()),
    }
}

/// Папка «Документы» пользователя: туда при первом запуске кладётся файл ключа.
/// Файлы ключа, которые приложение само кладёт в «Документы» (для удаления приложения).
#[allow(dead_code, reason = "Вход установщика Windows из Tauri отсутствует у devserver")]
pub fn default_key_files() -> Vec<PathBuf> {
    vec![documents_dir().join(KEY_FILE_NAME)]
}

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
    init_slot(dir);
    st().cur = Some(dir.to_path_buf());
}

pub(super) fn init_slot(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    if let Some(m) = read_meta(dir) {
        if !matches!(m.get("v").as_f64(), Some(1.0) | Some(2.0)) {
            set_slot(dir, None, true);
            return;
        }
        if !m.get("pw").is_null() {
            set_slot(dir, None, true);
            return;
        }
        let check = unhex(&m.get("check").str_or(""));
        let good = |k: &[u8; 32]| open_with(k, &check).as_deref() == Some(CHECK);
        let key = if m.get("mode").str_or("account") == "file" {
            find_key_file(&m.get("key_file").str_or("")).map(|x| x.1)
        } else {
            crypto::unprotect_key(&unhex(&m.get("wrapped").str_or(""))).and_then(|mut bytes| {
                let key = <[u8; 32]>::try_from(bytes.as_slice()).ok();
                crypto::wipe(&mut bytes);
                key
            })
        };
        match key {
            Some(k) if good(&k) => set_slot(dir, Some(k), false),
            _ => {
                set_slot(dir, None, true);
                // флешки с ключом нет — данные откроются сами, когда её вставят
                if m.get("mode").str_or("") == "file" {
                    ABSENT.store(true, std::sync::atomic::Ordering::SeqCst);
                }
            }
        }
        return;
    }
    // При обычном переносе vault.json копируется вместе с данными.
    // При потере метаданных исходные файлы должны дождаться кода восстановления.
    let locked = match std::fs::symlink_metadata(meta_path(dir)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => dir.join(ROTATION).exists() || stats(dir).0 > 0,
        _ => true,
    };
    set_slot(dir, None, locked);
}

/// Включить шифрование: новый ключ (защищён учётной записью Windows), все файлы с
/// персональными данными шифруются. Возвращает код восстановления — его нужно записать.
pub fn enable_in(dir: &Path) -> Result<String, String> {
    let _journal_guard = super::journal_store::allow_encryption(dir)?;
    super::journal_store::migration_backups(dir,false)?;
    let _writes = FILE_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    if key_in(dir)?.is_some() {
        return Err("шифрование уже включено".into());
    }
    match std::fs::symlink_metadata(meta_path(dir)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        _ => return Err("Файл ключа уже существует или недоступен. Сначала восстановите доступ к хранилищу.".into()),
    }
    let k = crypto::random_array::<32>()?;
    if !write_meta(dir, &k, &Meta { v2: true, mode: "account".into(), key_file: String::new(), shown: true, pw: None, autolock: 0 }) {
        return Err("не удалось сохранить ключ".into());
    }
    set_slot(dir, Some(k), false);
    drop(_writes);
    migrate(dir);
    if let Err(e)=super::journal_store::migration_backups(dir,true) {
        // Ключ уже сохранён: не отзываем его и не теряем зашифрованные файлы.
        // Код ещё не был показан; при следующем запуске остаётся напоминание.
        let _writes=FILE_WRITES.lock().unwrap_or_else(|e|e.into_inner());
        let mut m=meta_in(dir);m.shown=false;
        if !write_meta(dir,&k,&m){return Err(format!("{e} Не удалось сохранить отметку показа кода восстановления."))}
        return Err(e);
    }
    Ok(crypto::to_code(&k))
}

pub fn enable() -> Result<String, String> {
    enable_in(&cur_dir()?)
}

/// Выключить шифрование: все зашифрованные файлы папки данных расшифровываются,
/// ключ удаляется. С паролем входа — только по паролю. Возвращает, сколько файлов
/// расшифровано. Если файл не удалось записать — шифрование остаётся включённым
/// (уже расшифрованные файлы читаются и так).
pub fn disable_in(dir: &Path, pw: &str) -> Result<usize, String> {
    let _writes = FILE_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    if pending_key(dir, &key_in(dir)?.ok_or("шифрование и так выключено")?)?.is_some() {
        return Err("сначала завершите начатую смену ключа в настройках пароля".into());
    }
    let k = key_in(dir)?.ok_or("шифрование и так выключено")?;
    if let Some(p) = meta_in(dir).pw {
        check_pw(&p, pw)?;
    }
    let mut files = Vec::new();
    fn walk(d: &Path, out: &mut Vec<PathBuf>, depth: usize) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth < 10 {
                    walk(&p, out, depth + 1);
                }
            } else {
                out.push(p);
            }
        }
    }
    walk(dir, &mut files, 0);
    let mut n = 0;
    for p in &files {
        let name = p.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        if name == "vault.json" || name.ends_with(".tmp") {
            continue;
        }
        let Ok(b) = std::fs::read(p) else { continue };
        if !is_sealed(&b) {
            continue;
        }
        let plain = open_with(&k, &b).ok_or("Обнаружен повреждённый или чужой файл. Ключ сохранён; отключение шифрования остановлено.")?;
        let tmp = p.with_file_name(format!("{}.plain", name));
        if std::fs::write(&tmp, &plain).is_err() || std::fs::rename(&tmp, p).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("не удалось расшифровать «{}» (файл занят?) — шифрование осталось включённым, попробуйте ещё раз", name));
        }
        n += 1;
    }
    super::journal_store::require_plain_migration_backups(dir)?;
    std::fs::remove_file(meta_path(dir)).map_err(|e| format!("не удалось удалить ключ: {}", e))?;
    set_slot(dir, None, false);
    ABSENT.store(false, std::sync::atomic::Ordering::SeqCst);
    Ok(n)
}

pub fn disable(pw: &str) -> Result<usize, String> {
    disable_in(&cur_dir()?, pw)
}

/// Сохранить файл ключа (на флешку, в надёжное место). С паролем входа файл
/// сохраняется защищённым паролем (`pw` — пароль, его проверяем).
pub fn save_key_file(path: &str, pw: &str) -> Result<(), String> {
    save_key_file_in(&cur_dir()?, path, pw)
}

pub fn save_key_file_in(dir: &Path, path: &str, pw: &str) -> Result<(), String> {
    let k = key_in(dir)?.ok_or("шифрование не включено")?;
    let mut m = meta_in(dir);
    let text = match &m.pw {
        Some(p) => {
            let pwk = check_pw(p, pw)?;
            key_file_text_pw(m.v2, &k, p, &pwk)
        }
        None => key_file_text(m.v2, &k),
    }?;
    std::fs::write(path, text).map_err(|e| format!("не удалось сохранить файл ключа: {}", e))?;
    let ok = match &m.pw {
        Some(_) => key_from_file_pw(path, pw).ok() == Some(k),
        None => key_from_file(path) == Some(k),
    };
    if !ok {
        return Err("файл ключа записался с ошибкой — сохраните ещё раз".into());
    }
    m.key_file = path.to_string();
    m.shown = true;
    write_meta(dir, &k, &m);
    Ok(())
}

/// Проверить пароль входа: ключ из пароля (или ошибка «неверный пароль»).
fn check_pw(p: &Pw, pw: &str) -> Result<[u8; 32], String> {
    throttle()?;
    let pwk = pw_key(&p.kdf, pw, &p.salt, p.iter)?;
    if open_with(&pwk, &p.check).as_deref() == Some(CHECK) {
        fails_reset();
        Ok(pwk)
    } else {
        fails_add();
        Err("неверный пароль".into())
    }
}

/// Защита от перебора пароля: после 5 ошибок подряд — пауза, каждая следующая длиннее.
static FAILS: Mutex<(u32, u64)> = Mutex::new((0, 0));

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn throttle() -> Result<(), String> {
    let f = FAILS.lock().unwrap_or_else(|e| e.into_inner());
    if f.1 > now() {
        return Err(format!("слишком много неверных попыток — подождите {} с", f.1 - now()));
    }
    Ok(())
}

fn fails_add() {
    let mut f = FAILS.lock().unwrap_or_else(|e| e.into_inner());
    f.0 += 1;
    if f.0 >= 5 {
        f.1 = now() + 30 * (1u64 << (f.0 - 5).min(6));
    }
}

fn fails_reset() {
    *FAILS.lock().unwrap_or_else(|e| e.into_inner()) = (0, 0);
}

/// Сменить режим: «file» — ключ только в файле (по `path`), «account» — учётная запись
/// Windows (с паролем входа — только пароль).
pub fn set_mode(mode: &str, path: &str, pw: &str) -> Result<(), String> {
    set_mode_in(&cur_dir()?, mode, path, pw)
}

pub fn set_mode_in(dir: &Path, mode: &str, path: &str, pw: &str) -> Result<(), String> {
    let _writes = FILE_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    let k = key_in(dir)?.ok_or("шифрование не включено")?;
    let mut m = meta_in(dir);
    if let Some(p) = &mut m.pw {
        let pwk = check_pw(p, pw)?;
        if mode != "file" {
            p.sealed = seal_for_version(m.v2, &pwk, &k)?;
        }
    }
    if mode == "file" {
        if path.trim().is_empty() {
            return Err("Выберите, куда сохранить файл ключа (лучше — на флешку)".into());
        }
        save_key_file_in(dir, path, pw)?;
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

/// Поставить или сменить пароль входа. `old` — прежний пароль (если был), `rekey` —
/// сменить сам ключ шифрования: все зашифрованные файлы перешифровываются, старые файлы
/// ключа и старый код восстановления перестают открывать данные. Возвращает
/// (число перешифрованных файлов, путь сохранённого файла ключа).
pub fn set_password(new_pw: &str, old: &str, code: &str, rekey: bool, autolock: u32) -> Result<(usize, String), String> {
    set_password_in(&cur_dir()?, new_pw, old, code, rekey, autolock)
}

/// `code` — код восстановления вместо прежнего пароля («забыли пароль»).
pub fn set_password_in(dir: &Path, new_pw: &str, old: &str, code: &str, rekey: bool, autolock: u32) -> Result<(usize, String), String> {
    if new_pw.chars().count() < 6 {
        return Err("пароль — не короче 6 символов".into());
    }
    let _writes = FILE_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    let old_key = key_in(dir)?.ok_or("шифрование не включено")?;
    let mut m = meta_in(dir);
    if let Some(p) = &m.pw {
        if !code.trim().is_empty() {
            let c: Option<[u8; 32]> = crypto::from_code(code, 32).and_then(|v| v.try_into().ok());
            if c != Some(old_key) {
                return Err("код восстановления не подходит".into());
            }
        } else {
            check_pw(p, old)?;
        }
    }
    if m.mode == "file" && m.key_file.trim().is_empty() {
        return Err("в режиме «только файл ключа» сначала сохраните файл ключа".into());
    }
    let pending = pending_key(dir, &old_key)?;
    if pending.is_some() && !rekey {
        return Err("включите смену ключа, чтобы завершить начатое перешифрование".into());
    }
    let k = if rekey {
        match pending {
            Some(key) => key,
            None => begin_rotation(dir, &old_key)?,
        }
    } else {
        old_key
    };
    let salt = crypto::random(16)?;
    let (kdf, iter) = if m.v2 { (ARGON, 2) } else { (PBKDF, PW_ITER) };
    let pwk = pw_key(kdf, new_pw, &salt, iter)?;
    let p = Pw { kdf: kdf.to_owned(), salt, iter, sealed: seal_for_version(m.v2, &pwk, &k)?, check: seal_for_version(m.v2, &pwk, CHECK)? };
    let key_file = key_file_text_pw(m.v2, &k, &p, &pwk)?;
    let original_file = m.key_file.clone();
    if m.mode == "file" {
        // До сохранения vault.json прежний файл должен открываться старым паролем.
        let name = format!("Проверка заданий — ключ {}.pvkey", hex(&p.salt[..8]));
        let next = Path::new(&original_file).with_file_name(name);
        write_atomic(&next, key_file.as_bytes())
            .map_err(|e| format!("не удалось сохранить новый файл ключа: {}", e))?;
        m.key_file = next.to_string_lossy().into_owned();
    }
    let n = if rekey { rekey_dir(dir, &old_key, &k)? } else { 0 };
    m.pw = Some(p.clone());
    m.autolock = autolock;
    if !write_meta(dir, &k, &m) {
        return Err("не удалось сохранить пароль. Повторите смену ключа после устранения ошибки записи.".into());
    }
    set_slot(dir, Some(k), false);
    if rekey {
        std::fs::remove_file(dir.join(ROTATION))
            .map_err(|e| format!("новый пароль сохранён, но не удалён журнал смены ключа: {}", e))?;
    }
    let mut replaced = if m.mode == "file" { m.key_file.clone() } else { String::new() };
    let auto = documents_dir().join(KEY_FILE_NAME);
    if !cfg!(test) && key_from_file(&auto.to_string_lossy()) == Some(old_key)
        && write_atomic(&auto, key_file.as_bytes()).is_ok()
        && replaced.is_empty()
    {
        replaced = auto.to_string_lossy().into_owned();
    }
    if !original_file.is_empty() && original_file != replaced {
        let _ = write_atomic(Path::new(&original_file), key_file.as_bytes());
    }
    fails_reset();
    Ok((n, replaced))
}

/// Убрать пароль входа: ключ снова открывается учётной записью Windows.
pub fn remove_password(pw: &str) -> Result<(), String> {
    let _writes = FILE_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    let dir = cur_dir()?;
    let k = key_in(&dir)?.ok_or("шифрование не включено")?;
    let mut m = meta_in(&dir);
    let Some(p) = m.pw.clone() else { return Ok(()) };
    check_pw(&p, pw)?;
    m.pw = None;
    m.autolock = 0;
    m.mode = "account".into();
    if !m.key_file.trim().is_empty() {
        let _ = write_atomic(Path::new(&m.key_file), key_file_text(m.v2, &k)?.as_bytes());
    }
    if !write_meta(&dir, &k, &m) {
        return Err("не удалось сохранить настройки ключа".into());
    }
    Ok(())
}

/// Автоблокировка после бездействия (минут, 0 — нет).
pub fn set_autolock(min: u32) -> Result<(), String> {
    let _writes = FILE_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    let dir = cur_dir()?;
    let k = key_in(&dir)?.ok_or("шифрование не включено")?;
    let mut m = meta_in(&dir);
    m.autolock = min;
    if write_meta(&dir, &k, &m) { Ok(()) } else { Err("не удалось сохранить".into()) }
}

/// Проверить пароль (для показа кода восстановления, сохранения файла ключа).
pub fn verify_password(pw: &str) -> Result<(), String> {
    match meta().pw {
        Some(p) => check_pw(&p, pw).map(|_| ()),
        None => Ok(()),
    }
}

/// Открыть данные паролем (в режиме «file» — ещё и файлом ключа: сохранённым,
/// указанным или найденным в корне флешки).
pub fn unlock_password(pw: &str, key_file: &str) -> Result<(), String> {
    unlock_password_in(&cur_dir()?, pw, key_file)
}

pub fn unlock_password_in(dir: &Path, pw: &str, key_file: &str) -> Result<(), String> {
    let _writes = FILE_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    let dir = dir.to_path_buf();
    let m = meta_in(&dir);
    let p = m.pw.clone().ok_or("пароль входа не задан")?;
    let pwk = check_pw(&p, pw)?;
    let k: [u8; 32] = if m.mode == "file" {
        let mut cands: Vec<String> = Vec::new();
        if !key_file.trim().is_empty() {
            cands.push(key_file.to_string());
        }
        if !m.key_file.is_empty() {
            cands.push(m.key_file.clone());
        }
        #[cfg(windows)]
        for d in b'D'..=b'Z' {
            cands.push(format!("{}:\\{}", d as char, KEY_FILE_NAME));
        }
        cands
            .iter()
            .find_map(|c| key_from_file_pw(c, pw).ok())
            .ok_or("файл ключа не найден: вставьте флешку с файлом ключа или укажите его")?
    } else {
        open_with(&pwk, &p.sealed).and_then(|v| v.try_into().ok()).ok_or("ключ под паролем повреждён — откройте данные кодом восстановления")?
    };
    let check = read_meta(&dir).map(|j| unhex(&j.get("check").str_or(""))).unwrap_or_default();
    if open_with(&k, &check).as_deref() != Some(CHECK) {
        return Err("файл ключа — от других данных".into());
    }
    set_slot(&dir, Some(k), false);
    Ok(())
}

/// Режим «только файл ключа»: где сейчас лежит файл ключа к этим данным (сохранённый
/// путь или корень флешки). Пусто — файла нет (флешку вынули, файл переместили).
pub fn key_file_present() -> String {
    let Ok(dir) = cur_dir() else { return String::new() };
    let m = meta_in(&dir);
    if m.mode != "file" {
        return String::new();
    }
    let key = slot_state(&dir).0;
    let mut cands: Vec<String> = Vec::new();
    if !m.key_file.is_empty() {
        cands.push(m.key_file.clone());
    }
    #[cfg(windows)]
    for d in b'D'..=b'Z' {
        cands.push(format!("{}:\\{}", d as char, KEY_FILE_NAME));
    }
    for c in cands {
        if !Path::new(&c).is_file() {
            continue;
        }
        let ok = match (read_key_file(&c), key) {
            (Some(KeyFile::Plain(k)), Some(cur)) => k == cur,
            (Some(KeyFile::Plain(k)), None) => read_meta(&dir).map(|j| open_with(&k, &unhex(&j.get("check").str_or(""))).as_deref() == Some(CHECK)).unwrap_or(false),
            (Some(KeyFile::Locked { check, .. }), Some(cur)) => open_with(&cur, &check).as_deref() == Some(CHECK),
            // под паролем, а данные закрыты — сверим при вводе пароля
            (Some(KeyFile::Locked { .. }), None) => true,
            (None, _) => false,
        };
        if ok {
            return c;
        }
    }
    String::new()
}

/// Данные закрыты потому, что пропал файл ключа (а не кнопкой «Заблокировать»):
/// без пароля они откроются сами, когда файл вернётся.
pub static ABSENT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Файла ключа нет на месте — закрыть данные (режим «только файл ключа», с паролем и без).
pub fn lock_absent() -> Result<(), String> {
    let dir = cur_dir()?;
    if meta_in(&dir).mode != "file" {
        return Err("не тот режим".into());
    }
    set_slot(&dir, None, true);
    clean_temp_in(&dir);
    ABSENT.store(true, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

/// Заблокировать: ключ забывается до ввода пароля. Только при пароле входа
/// (или в режиме «только файл ключа» — тогда открывается снова файлом ключа).
pub fn lock() -> Result<(), String> {
    lock_in(&cur_dir()?)
}

pub fn lock_in(dir: &Path) -> Result<(), String> {
    let _writes = FILE_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    let dir = dir.to_path_buf();
    let m = meta_in(&dir);
    if m.pw.is_none() && m.mode != "file" {
        return Err("сначала поставьте пароль входа — без него блокировка ничего не закрывает: данные открываются сами под вашей учётной записью".into());
    }
    ABSENT.store(false, std::sync::atomic::Ordering::SeqCst);
    set_slot(&dir, None, true);
    clean_temp_in(&dir);
    Ok(())
}

/// Журнал сохраняется до первой замены файла. Старый ключ позволяет читать
/// обе версии файлов до фиксации новых метаданных и повторить операцию после сбоя.
fn begin_rotation(dir: &Path, old: &[u8; 32]) -> Result<[u8; 32], String> {
    let new = crypto::random_array::<32>()?;
    let v2 = meta_in(dir).v2;
    let doc = Json::obj().with("next", hex(&seal_for_version(v2, old, &new)?)).with("check", hex(&seal_for_version(v2, &new, CHECK)?));
    write_atomic(&dir.join(ROTATION), doc.to_string().as_bytes())
        .map_err(|e| format!("не удалось сохранить журнал смены ключа: {}", e))?;
    Ok(new)
}

fn pending_key(dir: &Path, current: &[u8; 32]) -> Result<Option<[u8; 32]>, String> {
    let path = dir.join(ROTATION);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let doc = json::parse(&text)?;
    let check = unhex(&doc.get("check").str_or(""));
    if open_with(current, &check).as_deref() == Some(CHECK) {
        // Метаданные уже сохранены, все файлы читаются текущим ключом.
        return Ok(None);
    }
    let next: [u8; 32] = open_with(current, &unhex(&doc.get("next").str_or("")))
        .and_then(|bytes| bytes.try_into().ok())
        .filter(|key| open_with(key, &check).as_deref() == Some(CHECK))
        .ok_or("повреждён журнал смены ключа")?;
    Ok(Some(next))
}

fn rekey_dir(dir: &Path, old: &[u8; 32], new: &[u8; 32]) -> Result<usize, String> {
    let mut dirs = vec![dir.to_path_buf()];
    let mut n = 0;
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).map_err(|e| format!("{}: {}", dir.display(), e))? {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            let ty = entry.file_type().map_err(|e| e.to_string())?;
            if ty.is_dir() {
                dirs.push(path);
                continue;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !ty.is_file() || name == "vault.json" || name == ROTATION || name.ends_with(".tmp") || name.ends_with(".rekey") {
                continue;
            }
            let data = std::fs::read(&path).map_err(|e| format!("{}: {}", path.display(), e))?;
            if !is_sealed(&data) {
                continue;
            }
            if let Some(plain) = open_with(old, &data) {
                let converted = seal_for_version(data.starts_with(MAGIC2), new, &plain)?;
                if open_with(new, &converted).as_deref() != Some(&plain) { return Err("не удалось проверить смену ключа".into()); }
                write_atomic(&path, &converted).map_err(|e| format!("{}: {}", path.display(), e))?;
                n += 1;
            } else if open_with(new, &data).is_none() {
                return Err(format!("не удалось открыть «{}» при смене ключа", path.display()));
            }
        }
    }
    Ok(n)
}

pub fn is_locked() -> bool {
    cur_dir().map(|d| is_locked_in(&d)).unwrap_or(false)
}

pub(super) fn is_locked_in(dir: &Path) -> bool {
    st().slots.iter().any(|slot| slot.dir == dir && slot.locked)
}

pub(super) fn is_on_in(dir: &Path) -> bool {
    st().slots.iter().any(|slot| slot.dir == dir && slot.key.is_some())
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
fn seal_for(path: Option<&Path>, plain: &[u8]) -> Result<Vec<u8>, String> {
    let Some(dir) = dir_for(path) else { return Ok(plain.to_vec()); };
    let slot = st().slots.iter().find(|s| s.dir == dir).map(|s| (s.key, s.locked, s.v2));
    match slot {
        Some((_, true, _)) => Err(LOCKED_MSG.into()),
        Some((Some(key), false, v2)) => seal_for_version(v2, &zeroize::Zeroizing::new(key), plain),
        _ => Ok(plain.to_vec())
    }
}

fn open_for(path: Option<&Path>, data: Vec<u8>) -> Result<Vec<u8>, String> {
    if !is_sealed(&data) {
        return Ok(data);
    }
    // файл мог быть зашифрован ключом другой открытой папки (переезд данных)
    if let Some(dir) = dir_for(path) {
        if let Some(mut key) = key_in(&dir)? {
            let current = open_with(&key, &data);
            let alternate = if current.is_none() { pending_key(&dir, &key) } else { Ok(None) };
            crypto::wipe(&mut key);
            if let Some(plain) = current {
                return Ok(plain);
            }
            if let Some(mut next) = alternate? {
                let plain = open_with(&next, &data);
                crypto::wipe(&mut next);
                if let Some(plain) = plain {
                    return Ok(plain);
                }
            }
        }
    }
    let result = st().slots.iter().filter_map(|s| s.key.as_ref()).find_map(|key| open_with(key, &data));
    result.ok_or_else(|| "файл зашифрован другим ключом, ключ недоступен или файл повреждён".to_string())
}

/// Записать файл зашифрованным. Если хранилище заблокировано — не пишет (иначе
/// пустые данные затёрли бы зашифрованные).
pub fn write(path: impl AsRef<Path>, data: impl AsRef<[u8]>) -> std::io::Result<()> {
    let p = path.as_ref();
    let _writes = FILE_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    let b = seal_for(Some(p), data.as_ref()).map_err(std::io::Error::other)?;
    std::fs::write(p, b)
}

/// Сохранить зашифрованный снимок и заменить файл под той же блокировкой,
/// чтобы смена ключа не могла вклиниться между записью и переименованием.
pub(super) fn write_sealed_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let _writes = FILE_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    let bytes = seal_for(Some(path), data).map_err(std::io::Error::other)?;
    write_atomic(path, &bytes)
}

pub(super) fn write_import_file(path: &Path, data: &[u8], sealed: bool) -> std::io::Result<()> {
    use std::io::Write;
    let _writes = FILE_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    let encrypted;
    let bytes = if sealed {
        encrypted = seal_for(Some(path), data).map_err(std::io::Error::other)?;
        encrypted.as_slice()
    } else {
        data
    };
    let tmp = path.with_file_name(format!(".pv-import-{}.tmp", crypto::to_code(&crypto::random(10).map_err(std::io::Error::other)?)));
    let mut file = std::fs::OpenOptions::new().create_new(true).write(true).open(&tmp)?;
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}

pub(super) fn copy_snapshot_file(from: PathBuf, to: PathBuf) -> std::io::Result<()> {
    let _writes = FILE_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    write_atomic(&to, &std::fs::read(from)?)
}

pub fn read(path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
    let p = path.as_ref();
    let b = std::fs::read(p)?;
    open_for(Some(p), b).map_err(std::io::Error::other)
}

/// Ограничивает размер входного документа до его распаковки, расшифрования и отрисовки.
pub fn read_document(path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    const LIMIT: u64 = 128 << 20;
    let path = path.as_ref();
    let meta = std::fs::metadata(path)?;
    let too_large = || std::io::Error::new(std::io::ErrorKind::InvalidData, "Документ превышает 128 МиБ");
    if !meta.is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "Ожидается обычный файл"));
    }
    if meta.len() > LIMIT {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(too_large());
    }
    open_for(Some(path), bytes).map_err(std::io::Error::other)
}

pub fn read_to_string(path: impl AsRef<Path>) -> std::io::Result<String> {
    let b = read(path)?;
    String::from_utf8(b).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// Для внешней программы (Word, проводник): зашифрованный файл расшифровывается во
/// временную папку (очищается при запуске и выходе), незашифрованный — как есть.
pub fn plain_path(path: &str) -> Result<String, String> {
    use std::io::Read;
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return Ok(path.to_string());
    }
    let Ok(mut file) = std::fs::File::open(path) else { return Ok(path.to_string()) };
    let mut prefix = [0; 4];
    if file.read_exact(&mut prefix).is_err() || !is_sealed(&prefix) {
        return Ok(path.to_string());
    }
    let plain = read_document(path).map_err(|e| e.to_string())?;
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

fn clean_temp_in(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir.join("открытые-файлы"));
}

/// Папки и файлы с персональными данными (относительно папки данных).
pub const PD_FILES: &[&str] = &["session.json", "journal.json", "lessons.json", "remarks.json", "validation.json", "local-mcp.json"];
pub const PD_DIRS: &[&str] = &["results", "pages", "moodle", "imported", "undo", "backups", "archive", "chat"];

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
            if !is_sealed(&b) {
                let migration_source = name == "journal.json" && p.parent().and_then(Path::file_name)
                    .is_some_and(|n|n.to_string_lossy().starts_with("journal-before-sqlite-"));
                // Эта копия — точные исходные байты до миграции. Не обрезаем
                // оригинал при нехватке места или аварии в ходе шифрования.
                let saved = if migration_source { write_sealed_atomic(p,&b) } else { write(p,&b) };
                if saved.is_ok() { n += 1; }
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
        if ok.is_ok() && is_sealed(&head) {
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
    let _writes = FILE_WRITES.lock().unwrap_or_else(|e| e.into_inner());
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

// If metadata is lost, authenticate an existing file before recreating it.
// A syntactically valid recovery code alone proves nothing about this profile.
fn verified_orphan_format(dir: &Path, key: &[u8;32]) -> Result<bool, String> {
    use std::io::Read;
    if dir.join(ROTATION).exists() {
        return Err("Не завершена смена ключа. Восстановите vault.json из резервной копии.".into());
    }
    let mut queue: Vec<_> = PD_FILES.iter().chain(PD_DIRS).map(|name| dir.join(name)).collect();
    let mut count = 0usize;
    while let Some(path) = queue.pop() {
        count += 1;
        if count > 8192 { break; }
        let Ok(m) = std::fs::symlink_metadata(&path) else { continue };
        if m.is_dir() {
            if let Ok(entries) = std::fs::read_dir(path) {
                for entry in entries.flatten().take(8192 - queue.len().min(8192)) { queue.push(entry.path()); }
            }
        } else if m.is_file() && m.len() <= 32*1024*1024 {
            let Ok(mut f) = std::fs::File::open(&path) else { continue };
            let mut head=[0;4]; if f.read_exact(&mut head).is_err() || !is_sealed(&head) { continue; }
            let mut data=head.to_vec();
            f.take(32*1024*1024 + 1).read_to_end(&mut data).map_err(|e|e.to_string())?;
            if data.len()>32*1024*1024 || open_with(key,&data).is_none() {
                return Err("Код не подтвердил подлинность существующего файла. Данные не изменены.".into());
            }
            return Ok(head==*MAGIC2);
        }
    }
    Err("Для проверки кода не найден зашифрованный файл. Восстановите vault.json из резервной копии.".into())
}

/// Открыть данные кодом восстановления или файлом ключа. В режиме «account» ключ
/// снова защищается учётной записью этого компьютера.
pub fn unlock(code: &str, key_file: &str) -> Result<(), String> {
    unlock_in(&cur_dir()?, code, key_file)
}

pub fn unlock_in(dir: &Path, code: &str, key_file: &str) -> Result<(), String> {
    let _journal_guard = super::journal_store::allow_encryption(dir)?;
    let _writes = FILE_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    let k: [u8; 32] = if !key_file.trim().is_empty() {
        match read_key_file(key_file) {
            Some(KeyFile::Plain(_)) if meta_in(dir).pw.is_some() => return Err("включён пароль входа: откройте данные паролем (файл ключа без пароля не принимается)".into()),
            Some(KeyFile::Plain(k)) => k,
            Some(KeyFile::Locked { .. }) => return Err("файл ключа защищён паролем — введите пароль входа".into()),
            None => return Err("это не файл ключа «Проверки заданий» или он повреждён".into()),
        }
    } else {
        crypto::from_code(code, 32).and_then(|v| v.try_into().ok()).ok_or("код не похож на код восстановления: 52 буквы и цифры")?
    };
    let mut m = meta_in(dir);
    if let Some(raw) = read_meta(dir) {
        if !matches!(raw.get("v").as_f64(), Some(1.0) | Some(2.0)) {
            return Err("Неизвестная версия хранилища. Метаданные сохранены без изменений.".into());
        }
        if open_with(&k, &unhex(&raw.get("check").str_or(""))).as_deref() != Some(CHECK) {
            return Err(if key_file.is_empty() { "код не подходит к данным в этой папке" } else { "этот файл ключа — от других данных" }.into());
        }
    } else {
        match std::fs::symlink_metadata(meta_path(dir)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => m.v2 = verified_orphan_format(dir,&k)?,
            _ => return Err("Метаданные повреждены или недоступны. Файл vault.json не изменён; восстановите его из копии.".into()),
        }
    }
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

const PACK2: &[u8; 4] = b"PVP2";
const PACK: &[u8; 4] = b"PVP1";

/// Зашифровать пакет кодом (код показывается преподавателю при сохранении).
pub fn seal_pack(code: &str, data: &[u8]) -> Result<Vec<u8>, String> {
    let salt = crypto::random(16)?;
    let nonce = crypto::random_array::<12>()?;
    let norm = zeroize::Zeroizing::new(crypto::normalize_code(code));
    let key = zeroize::Zeroizing::new(crypto::argon_key(norm.as_bytes(), &salt)?);
    let mut out = Vec::with_capacity(data.len() + 64);
    out.extend_from_slice(PACK2);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&crypto::seal(true, &key, &nonce, PACK2, data)?);
    Ok(out)
}

pub fn is_pack(data: &[u8]) -> bool {
    data.starts_with(PACK) || data.starts_with(PACK2)
}

pub(super) fn check_pack_size(data: &[u8]) -> Result<(), String> {
    if data.len() < 4 + 16 + 12 + 16 {
        return Err("пакет повреждён".into());
    }
    Ok(())
}

pub fn open_pack(code: &str, data: &[u8]) -> Result<Vec<u8>, String> {
    if !is_pack(data) {
        return Ok(data.to_vec());
    }
    check_pack_size(data)?;
    let nonce: [u8; 12] = data[20..32].try_into().map_err(|_| "пакет повреждён")?;
    let v2 = data.starts_with(PACK2);
    let key = zeroize::Zeroizing::new(if v2 {
        let norm = zeroize::Zeroizing::new(crypto::normalize_code(code));
        crypto::argon_key(norm.as_bytes(), &data[4..20])?
    } else { crypto::legacy_pack_key(code, &data[4..20]) });
    let result = crypto::open(v2, &key, &nonce, if v2 { PACK2 } else { PACK }, &data[32..]);
    result.ok_or_else(|| "код не подходит к этому пакету".to_string())
}

/// Независимый код пакета переноса (128 бит).
pub fn new_pack_code() -> Result<String, String> {
    Ok(crypto::to_code(&crypto::random_array::<16>()?))
}

#[cfg(test)]
mod legacy_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encryption_stops_when_system_random_is_unavailable() {
        crypto::RANDOM_UNAVAILABLE.set(true);
        let vault = seal_with(&[0; 32], b"fixture");
        let archive = seal_pack("fixture-code", b"fixture");
        let code = new_pack_code();
        crypto::RANDOM_UNAVAILABLE.set(false);
        assert!(vault.is_err());
        assert!(archive.is_err());
        assert!(code.is_err());
        assert!(open_pack("fixture-code", PACK).is_err());
    }

    #[test]
    fn roundtrip_lock_unlock_pack() {
        let _rotation = TEST_VAULT_ROTATION.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("pv-vault-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        init(&dir);
        // по умолчанию шифрование выключено: файлы пишутся как есть
        assert!(slot_state(&dir).0.is_none() && !slot_state(&dir).1);
        write(dir.join("journal.json"), "Громобоев Тихон").unwrap();
        assert!(!is_sealed(&std::fs::read(dir.join("journal.json")).unwrap()));
        let code0 = enable_in(&dir).unwrap();
        assert!(is_sealed(&std::fs::read(dir.join("journal.json")).unwrap()), "включение шифрует старые файлы");
        assert_eq!(recovery_code_in(&dir).unwrap(), code0);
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
        assert_eq!(stats(&dir), (3, 0));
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
        save_key_file_in(&dir, &kf, "").unwrap();
        assert_eq!(code_from_file(&kf).unwrap(), code);
        set_mode_in(&dir, "file", &kf, "").unwrap();
        init(&dir);
        assert!(!slot_state(&dir).1);
        std::fs::rename(&kf, dir.join("moved.pvkey")).unwrap();
        init(&dir);
        assert!(slot_state(&dir).1 && read_to_string(&f).is_err());
        assert!(write(&f, "пусто").is_err(), "заблокировано — не перезаписывать");
        unlock_in(&dir, "", &dir.join("moved.pvkey").to_string_lossy()).unwrap();
        assert!(read_to_string(&f).unwrap().contains("Лесовиков"));
        set_mode_in(&dir, "account", "", "").unwrap();
        // пароль входа со сменой ключа: старый код и старый файл ключа больше не открывают
        let kf1 = dir.join("old.pvkey").to_string_lossy().to_string();
        save_key_file_in(&dir, &kf1, "").unwrap();
        assert!(set_password_in(&dir, "123", "", "", true, 15).is_err(), "короткий пароль");
        let old_key = key_in(&dir).unwrap().unwrap();
        let next = begin_rotation(&dir, &old_key).unwrap();
        let data = read(&f).unwrap();
        write_atomic(&f, &seal_with(&next, &data).unwrap()).unwrap();

        // После перезапуска метаданные содержат старый ключ, а файлы используют оба ключа.
        init(&dir);
        assert_eq!(pending_key(&dir, &old_key).unwrap(), Some(next));
        assert_eq!(read(&f).unwrap(), data);
        assert!(read_to_string(dir.join("journal.json")).unwrap().contains("Громобоев"));
        assert!(disable_in(&dir, "").is_err());

        // После перешифрования запись vault.json не удаётся. Старые данные всё ещё открываются.
        let meta_tmp = dir.join("vault.json.tmp");
        std::fs::create_dir(&meta_tmp).unwrap();
        assert!(set_password_in(&dir, "Пароль-2026", "", "", true, 15).is_err());
        assert_eq!(recovery_code_in(&dir).unwrap(), code);
        assert_eq!(read(&f).unwrap(), data);
        std::fs::remove_dir(&meta_tmp).unwrap();
        init(&dir);
        let (n, _) = set_password_in(&dir, "Пароль-2026", "", "", true, 15).unwrap();
        assert_eq!(n, 0, "повторная попытка использует уже перешифрованные файлы");
        assert!(!dir.join(ROTATION).exists());
        assert_eq!(key_in(&dir).unwrap(), Some(next));
        assert!(read_to_string(&f).unwrap().contains("Лесовиков"));
        assert_eq!(meta_in(&dir).autolock, 15);
        init(&dir);
        assert!(slot_state(&dir).1, "с паролем — всегда заблокировано при запуске");
        assert!(unlock_in(&dir, &code, "").is_err(), "старый код — от старого ключа");
        assert!(unlock_in(&dir, "", &kf1).is_err(), "файл ключа без пароля не принимается");
        assert!(unlock_password_in(&dir, "неверный", "").is_err());
        unlock_password_in(&dir, "Пароль-2026", "").unwrap();
        assert!(read_to_string(&f).unwrap().contains("Лесовиков"));
        // новый файл ключа — под паролем: сам по себе не открывает
        let kf2 = dir.join("new.pvkey").to_string_lossy().to_string();
        assert!(save_key_file_in(&dir, &kf2, "неверный").is_err());
        save_key_file_in(&dir, &kf2, "Пароль-2026").unwrap();
        assert!(key_from_file(&kf2).is_none() && code_from_file(&kf2).is_err());
        set_mode_in(&dir, "file", &kf2, "Пароль-2026").unwrap();
        init(&dir);
        assert!(unlock_in(&dir, "", &kf2).is_err(), "файл ключа без пароля");
        std::fs::rename(&kf2, dir.join("flash.pvkey")).unwrap();
        assert!(unlock_password_in(&dir, "Пароль-2026", "").is_err(), "пароль без файла ключа");
        unlock_password_in(&dir, "Пароль-2026", &dir.join("flash.pvkey").to_string_lossy()).unwrap();
        lock_in(&dir).unwrap();
        assert!(read_to_string(&f).is_err() && write(&f, "x").is_err());
        // В режиме файла ключа незавершённое обновление сохраняет прежний пароль и файл.
        let moved_key = dir.join("flash.pvkey").to_string_lossy().into_owned();
        unlock_password_in(&dir, "Пароль-2026", &moved_key).unwrap();
        set_mode_in(&dir, "file", &moved_key, "Пароль-2026").unwrap();
        let before = std::fs::read(&moved_key).unwrap();
        std::fs::create_dir(&meta_tmp).unwrap();
        assert!(set_password_in(&dir, "Новый-пароль", "Пароль-2026", "", false, 0).is_err());
        assert_eq!(std::fs::read(&moved_key).unwrap(), before);
        std::fs::remove_dir(&meta_tmp).unwrap();
        init(&dir);
        unlock_password_in(&dir, "Пароль-2026", "").unwrap();
        let code2 = recovery_code_in(&dir).unwrap();
        let (_, new_file) = set_password_in(&dir, "Новый-пароль", "", &code2, false, 0).unwrap();
        assert_ne!(new_file, moved_key);
        init(&dir);
        unlock_password_in(&dir, "Новый-пароль", "").unwrap();
        fails_reset();
        // выключить шифрование: с паролем — только по паролю; файлы снова обычные
        assert!(disable_in(&dir, "неверный").is_err());
        fails_reset();
        let n = disable_in(&dir, "Новый-пароль").unwrap();
        assert!(n >= 3, "{}", n);
        assert!(!is_sealed(&std::fs::read(&f).unwrap()) && std::fs::read_to_string(&f).unwrap().contains("Лесовиков"));
        init(&dir);
        assert!(slot_state(&dir).0.is_none() && !slot_state(&dir).1 && !meta_path(&dir).exists());
        // Пропавшие или битые метаданные не разрешают перезапись запечатанных файлов.
        std::fs::write(&f, seal_with(&next, &data).unwrap()).unwrap();
        init_slot(&dir);
        assert!(is_locked_in(&dir));
        assert!(write(&f, "пусто").is_err());
        std::fs::write(meta_path(&dir), "{").unwrap();
        init(&dir);
        assert!(is_locked_in(&dir));
        assert_eq!(open_with(&next, &std::fs::read(&f).unwrap()), Some(data));

        // пакет переноса
        let pc = new_pack_code().unwrap();
        let sealed = seal_pack(&pc, b"zipdata").unwrap();
        assert!(is_pack(&sealed));
        assert_eq!(open_pack(&pc, &sealed).unwrap(), b"zipdata");
        assert!(open_pack("WRONG-CODE", &sealed).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
    #[test]
    fn damaged_vault_metadata_refuses_new_key() {
        let dir = std::env::temp_dir().join(format!("pv-damaged-meta-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let damaged = b"{";
        std::fs::write(meta_path(&dir), damaged).unwrap();
        init(&dir);
        assert!(is_locked_in(&dir));
        assert!(enable_in(&dir).is_err());
        assert_eq!(std::fs::read(meta_path(&dir)).unwrap(), damaged);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn document_read_rejects_oversize_and_accepts_small_files() {
        let dir = std::env::temp_dir().join(format!("pv-document-size-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("work.txt");
        std::fs::write(&path, "Работа").unwrap();
        assert_eq!(read_document(&path).unwrap(), "Работа".as_bytes());
        std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_len((128 << 20) + 1).unwrap();
        assert_eq!(read_document(&path).unwrap_err().kind(), std::io::ErrorKind::InvalidData);
        std::fs::remove_dir_all(dir).unwrap();
    }
