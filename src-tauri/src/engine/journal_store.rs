//! Единственный источник журнала: прежний файл ИЛИ фиксированный маркер и SQLite.
//! Ни отсутствие базы, ни ошибка открытия не означают «пустой журнал».
mod lossless;
mod merge;
mod records;
use super::{file_lock::HeldFileLock, journal::Journal, json::Json, vault};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
};
type ResultS<T> = Result<T, String>;
const DB: &str = "journal-storage.sqlite3";
const MARK: &[u8] = b"PV-JOURNAL-SQLITE:1\n";
const APP: i32 = 0x50564a44; // PVJD: рабочий журнал, не PVJR репетиции
const SCHEMA: i32 = 1;
fn sql(e: rusqlite::Error) -> String {
    format!("SQLite: {e}")
}
fn as_io(e: String) -> io::Error {
    io::Error::other(e)
}
fn error(e: io::Error) -> String {
    e.to_string()
}
fn dir(p: &Path) -> ResultS<&Path> {
    p.parent().ok_or_else(|| "Нет папки журнала".into())
}
fn validate(doc: &Json) -> ResultS<()> {
    Journal::validate_document(doc)
}
pub(super) use merge::overlay;
const ERR_AMBIG:&str="Обнаружена БД и отсутствует однозначный указатель на неё. Автоматическая запись остановлена. В настройках хранилища повторите проверенный переход; если копии различаются, сохраните папку целиком для восстановления.";
const RESTRICTED:&str="В режиме «Только проверка» доступен состав групп, но изменить формат нельзя. Откройте полный режим или «Журнал группы».";
fn lock(d: &Path) -> ResultS<HeldFileLock> {
    let f = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(d.join("journal-storage.lock"))
        .map_err(error)?;
    HeldFileLock::exclusive(f)
        .map_err(|e| format!("Другая операция использует журнал или блокировка недоступна: {e}"))
}
// Для уже существующей копии в каталоге только для чтения не создаём
// служебный файл. Если первый писатель успел появиться, перечитываем уже под lock.
fn readonly<T>(d: &Path, mut f: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let p = d.join("journal-storage.lock");
    let shared = || -> io::Result<HeldFileLock> {
        let file = fs::File::open(&p)?;
        HeldFileLock::shared(file).map_err(|e| io::Error::other(format!("Журнал занят: {e}")))
    };
    match shared() {
        Ok(_g) => f(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let out = f();
            if !p.try_exists()? {
                return out;
            }
            let _g = shared()?;
            f()
        }
        Err(e) => Err(e),
    }
}
pub(super) fn digest(b: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(b).into()
}
fn marker(p: &Path) -> ResultS<bool> {
    if !exists(p)? {
        return Ok(false);
    }
    let mut f = match fs::File::open(p) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(error(e)),
    };
    let mut b = [0u8; 32];
    let n = f.read(&mut b).map_err(error)?;
    if b[..n].starts_with(b"PV-JOURNAL-") {
        if &b[..n] == MARK && f.metadata().map_err(error)?.len() == MARK.len() as u64 {
            Ok(true)
        } else {
            Err("Неизвестный или повреждённый указатель хранилища журнала".into())
        }
    } else {
        Ok(false)
    }
}
fn exists(p: &Path) -> ResultS<bool> {
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_file() => Ok(true),
        Ok(_) => Err("Ожидался обычный файл хранилища журнала".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(error(e)),
    }
}
fn orphan_sidecar(d: &Path) -> ResultS<bool> {
    for suffix in ["-wal", "-shm", "-journal"] {
        if exists(&d.join(format!("{DB}{suffix}")))? {
            return Ok(true);
        }
    }
    Ok(false)
}
pub(super) fn active(d: &Path) -> ResultS<bool> {
    let m = marker(&d.join("journal.json"))?;
    let file = exists(&d.join(DB))?;
    if !file && orphan_sidecar(d)? {
        return Err(ERR_AMBIG.into());
    }
    match (m, file) {
        (true, true) => Ok(true),
        (false, false) => Ok(false),
        (true, false) => Err(
            "Указан SQLite, но файл базы журнала отсутствует. Старый JSON не используется.".into(),
        ),
        _ => Err(ERR_AMBIG.into()),
    }
}
pub(super) fn with_inactive_guard<T>(d: &Path, f: impl FnOnce() -> ResultS<T>) -> ResultS<T> {
    let _g = lock(d)?;
    if active(d)? {
        return Err("Сначала верните журнал в JSON в настройках резервных копий.".into());
    }
    f()
}
fn protected(d: &Path) -> ResultS<bool> {
    Ok(vault::is_on_in(d)
        || vault::is_locked_in(d)
        || exists(&d.join("vault.json"))?
        || exists(&d.join("vault-rotation.json"))?)
}
/// Вызывается до создания метаданных или установки ключа, под блокировкой журнала.
pub(super) fn allow_encryption(d: &Path) -> ResultS<HeldFileLock> {
    let g = lock(d)?;
    for item in fs::read_dir(d).map_err(error)? {
        let n = item.map_err(error)?.file_name();
        let n = n.to_string_lossy();
        if n.starts_with(DB) || n.starts_with("journal-storage-stage.") {
            return Err("Для шифрования сначала верните журнал в JSON в разделе «Резервные копии». Открытая БД не будет оставлена рядом с защищённым профилем.".into());
        }
    }
    if marker(&d.join("journal.json"))? {
        return Err("Не удалось проверить журнал SQLite перед включением шифрования".into());
    }
    Ok(g)
}
/// Не считаем включение защиты завершённым, пока собственная исходная копия
/// миграции лежит на диске открытой. На этапе preflight ничего не меняем.
pub(super) fn migration_backups(d: &Path, verify_sealed: bool) -> ResultS<()> {
    check_migration_backups(
        d,
        if verify_sealed {
            CopyCheck::Sealed
        } else {
            CopyCheck::Writable
        },
    )
}
enum CopyCheck {
    Writable,
    Sealed,
    Plain,
}
/// Последний барьер перед удалением ключа: читаем именно сохранённые байты,
/// не расшифровываем их через vault и не пропускаем ошибки обхода.
pub(super) fn require_plain_migration_backups(d: &Path) -> ResultS<()> {
    check_migration_backups(d, CopyCheck::Plain)
        .map_err(|e|format!("Не удалось подтвердить, что исходные копии SQLite доступны без ключа. Ключ сохранён. Проверьте права на backups и повторите отключение защиты: {e}"))
}
fn check_migration_backups(d: &Path, check: CopyCheck) -> ResultS<()> {
    let root = d.join("backups");
    let entries = match fs::read_dir(root) {
        Ok(i) => i,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(error(e)),
    };
    for item in entries {
        let item = item.map_err(error)?;
        if !item
            .file_name()
            .to_string_lossy()
            .starts_with("journal-before-sqlite-")
        {
            continue;
        }
        if !item.file_type().map_err(error)?.is_dir() {
            return Err("Проверьте папку исходной копии SQLite перед включением защиты".into());
        }
        let p = item.path().join("journal.json");
        if !exists(&p)? {
            continue;
        }
        if matches!(check, CopyCheck::Plain) {
            let plain = fs::read_to_string(&p).map_err(error)?;
            Journal::parse_document(&plain)?;
            continue;
        }
        let writable = matches!(check, CopyCheck::Writable);
        if writable && fs::metadata(&p).map_err(error)?.permissions().readonly() {
            return Err("Исходная копия SQLite помечена «Только чтение». Разрешите запись в резервную копию и повторите включение защиты; файл не изменён.".into());
        }
        let mut f = fs::OpenOptions::new()
            .read(true)
            .write(writable)
            .open(&p)
            .map_err(|e| format!("Исходная копия журнала недоступна для шифрования: {e}"))?;
        if !writable {
            let mut magic = [0; 4];
            f.read_exact(&mut magic).map_err(error)?;
            if !vault::is_sealed(&magic) {
                return Err("Ключ создан, но исходная копия журнала ещё не зашифрована. Не передавайте папку. Восстановите доступ на запись к backups и перезапустите программу: она повторит шифрование. Ключ сохранён в профиле.".into());
            }
            // Маркер сам по себе ничего не доказывает: аутентифицируем и
            // разбираем сохранённую копию штатным способом, не выводя её содержимое.
            let plain=vault::read_to_string(&p).map_err(|_|"Исходная копия не прошла проверку расшифрования. Ключ и файл сохранены; не передавайте папку.")?;
            Journal::parse_document(&plain).map_err(|_| {
                "Не удалось подтвердить содержимое исходной копии. Ключ и файл сохранены."
            })?;
        }
    }
    Ok(())
}
fn allow_sql(d: &Path) -> ResultS<()> {
    if protected(d)? {
        return Err("Профиль защищён. Его журнал остаётся в зашифрованном JSON; открытая БД SQLite не используется.".into());
    }
    Ok(())
}
fn open(d: &Path, rw: bool) -> ResultS<Connection> {
    allow_sql(d)?;
    local(d)?;
    let c = Connection::open_with_flags(
        d.join(DB),
        if rw {
            OpenFlags::SQLITE_OPEN_READ_WRITE
        } else {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        },
    )
    .map_err(sql)?;
    c.busy_timeout(std::time::Duration::from_secs(2))
        .map_err(sql)?;
    c.execute_batch("PRAGMA trusted_schema=OFF;PRAGMA temp_store=MEMORY;PRAGMA synchronous=FULL;")
        .map_err(sql)?;
    let id: i32 = c
        .query_row("PRAGMA application_id", [], |r| r.get(0))
        .map_err(sql)?;
    let v: i32 = c
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(sql)?;
    if (id, v) != (APP, SCHEMA) {
        return Err("Неизвестная версия или назначение рабочей БД; изменения запрещены.".into());
    }
    let mode: String = c
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .map_err(sql)?;
    if mode != "wal" {
        return Err("База журнала не в режиме WAL; запись остановлена".into());
    }
    if rw && crate::journal_storage_full_fixture(d) {
        let pages: i64 = c
            .query_row("PRAGMA page_count", [], |r| r.get(0))
            .map_err(sql)?;
        c.pragma_update(None, "max_page_count", pages)
            .map_err(sql)?;
    }
    Ok(c)
}
pub(super) type Revision = (i64, i64, i64);
fn revision(c: &Connection) -> ResultS<Revision> {
    c.query_row(
        "SELECT epoch1, epoch2, revision FROM journal_revision WHERE singleton=1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .map_err(sql)
}
fn load_db(d: &Path) -> ResultS<(Json, Revision)> {
    let mut c = open(d, false)?;
    let tx = c.transaction().map_err(sql)?;
    let rev = revision(&tx)?;
    Ok((records::project(&tx, cfg!(feature = "checking-only"))?, rev))
}
type Loaded = (Json, Option<Revision>, bool, Option<[u8; 32]>);
pub(super) fn load(path: &Path) -> io::Result<Loaded> {
    let d = dir(path).map_err(as_io)?;
    readonly(d, || {
        if active(d).map_err(as_io)? {
            return load_db(d)
                .map(|(j, r)| (j, Some(r), true, None))
                .map_err(as_io);
        }
        let text = vault::read_to_string(path)?;
        let doc = Journal::parse_document(&text).map_err(as_io)?;
        let exact = lossless::exact(&text, &doc);
        Ok((doc, None, exact, Some(digest(text.as_bytes()))))
    })
}
pub(super) fn read(path: &Path) -> io::Result<String> {
    let d = dir(path).map_err(as_io)?;
    readonly(d, || {
        if active(d).map_err(as_io)? {
            return load_db(d).map(|(j, _)| j.pretty()).map_err(as_io);
        }
        vault::read_to_string(path)
    })
}
fn persist(
    path: &Path,
    doc: &Json,
    expected: Option<Option<Revision>>,
) -> ResultS<Option<Revision>> {
    validate(doc)?;
    let d = dir(path)?;
    let sqlite = active(d)?;
    if expected.is_some_and(|r| r.is_some() != sqlite) {
        return Err(
            "Формат журнала изменён другим окном. Перезапустите программу до следующей записи."
                .into(),
        );
    }
    if !sqlite {
        vault::write_sealed_atomic(path, doc.pretty().as_bytes()).map_err(error)?;
        return Ok(None);
    }
    if doc.to_string().len() > 128 << 20 {
        return Err("Рабочий журнал превышает предел проверяемого обратного переноса в этой версии (128 МиБ). Запись не выполнена.".into());
    }
    let mut c = open(d, true)?;
    let tx = c
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(sql)?;
    let rev = revision(&tx)?;
    if expected.flatten().is_some_and(|e| e != rev) {
        return Err(
            "Журнал изменён другим окном. Текущая версия не перезаписана; откройте журнал заново."
                .into(),
        );
    }
    let before = records::project(&tx, cfg!(feature = "checking-only"))?;
    if before == *doc {
        return Ok(Some(rev));
    }
    records::apply(&tx, Some(&before), doc, cfg!(feature = "checking-only"))?;
    let next = revision(&tx)?;
    crate::journal_storage_fault(d, "before_db_commit");
    tx.commit().map_err(sql)?;
    crate::journal_storage_fault(d, "after_db_commit");
    Ok(Some(next))
}
pub(super) fn save(
    path: &Path,
    doc: &Json,
    expected: Option<Revision>,
) -> ResultS<Option<Revision>> {
    let _g = lock(dir(path)?)?;
    persist(path, doc, Some(expected))
}
pub(super) fn save_typed(
    path: &Path,
    doc: &Json,
    rev: Option<Revision>,
    legacy: Option<[u8; 32]>,
) -> ResultS<(Option<Revision>, Option<[u8; 32]>)> {
    let d = dir(path)?;
    let _g = lock(d)?;
    if rev.is_none() && !active(d)? {
        let now = match vault::read(path) {
            Ok(b) => Some(digest(&b)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(error(e)),
        };
        if now != legacy {
            return Err("Исходный журнал изменён другим окном; сохранение остановлено, откройте профиль заново.".into());
        }
    }
    let next = persist(path, doc, Some(rev))?;
    let hash = next.is_none().then(|| digest(doc.pretty().as_bytes()));
    Ok((next, hash))
}
pub(super) fn write_if_current(path: &Path, current: &str, next: &Json) -> ResultS<()> {
    let d = dir(path)?;
    let _g = lock(d)?;
    let now = if active(d)? {
        load_db(d)?.0
    } else {
        let raw = vault::read_to_string(path).map_err(error)?;
        let parsed = Journal::parse_document(&raw)?;
        if !lossless::exact(&raw, &parsed) {
            return Err("Замена не подтверждена: исходный JSON не сохраняется без потерь".into());
        }
        parsed
    };
    if now != Journal::parse_document(current)? {
        return Err("Журнал изменён во время подготовки; повторите операцию.".into());
    }
    persist(path, next, None).map(|_| ())
}

#[cfg(unix)]
fn sync_dir(d: &Path) -> ResultS<()> {
    fs::File::open(d).and_then(|f| f.sync_all()).map_err(error)
}
#[cfg(not(unix))]
fn sync_dir(_: &Path) -> ResultS<()> {
    Ok(())
}
#[cfg(not(windows))]
fn move_durable(src: &Path, dst: &Path) -> ResultS<()> {
    fs::rename(src, dst).map_err(error)?;
    sync_dir(dir(dst)?)
}
#[cfg(windows)]
fn move_durable(src: &Path, dst: &Path) -> ResultS<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(a: *const u16, b: *const u16, flags: u32) -> i32;
    }
    let wide = |p: &Path| {
        p.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    let (a, b) = (wide(src), wide(dst));
    // Both paths share a volume. REPLACE_EXISTING | WRITE_THROUGH.
    if unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), 0x1 | 0x8) } == 0 {
        return Err(error(io::Error::last_os_error()));
    }
    Ok(())
}
#[cfg(windows)]
fn local(d: &Path) -> ResultS<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetVolumePathNameW(p: *const u16, v: *mut u16, n: u32) -> i32;
        fn GetDriveTypeW(p: *const u16) -> u32;
        fn GetVolumeInformationW(
            p: *const u16,
            label: *mut u16,
            label_size: u32,
            serial: *mut u32,
            max_name: *mut u32,
            flags: *mut u32,
            fs_name: *mut u16,
            fs_size: u32,
        ) -> i32;
    }
    let path = d
        .canonicalize()
        .map_err(error)?
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let mut vol = vec![0u16; 32768];
    if unsafe { GetVolumePathNameW(path.as_ptr(), vol.as_mut_ptr(), vol.len() as u32) } == 0
        || unsafe { GetDriveTypeW(vol.as_ptr()) } != 3
    {
        return Err("SQLite доступен только на локальном несъёмном диске.".into());
    }
    let mut name = [0u16; 64];
    let null = std::ptr::null_mut();
    let ok = unsafe {
        GetVolumeInformationW(
            vol.as_ptr(),
            std::ptr::null_mut(),
            0,
            null,
            null,
            null,
            name.as_mut_ptr(),
            name.len() as u32,
        )
    };
    let fs_name =
        String::from_utf16_lossy(&name[..name.iter().position(|v| *v == 0).unwrap_or(name.len())]);
    if ok == 0 || !["NTFS", "REFS"].contains(&fs_name.to_ascii_uppercase().as_str()) {
        return Err("Для рабочего журнала нужен локальный диск NTFS или ReFS.".into());
    }
    Ok(())
}
#[cfg(target_os = "linux")]
fn local(d: &Path) -> ResultS<()> {
    let p = d.canonicalize().map_err(error)?;
    let mounts = fs::read_to_string("/proc/self/mountinfo").map_err(error)?;
    let best = mounts
        .lines()
        .filter_map(|s| {
            let (a, b) = s.split_once(" - ")?;
            let m = a
                .split_whitespace()
                .nth(4)?
                .replace("\\040", " ")
                .replace("\\011", "\t")
                .replace("\\134", "\\");
            p.starts_with(&m)
                .then_some((m.len(), b.split_whitespace().next()?))
        })
        .max_by_key(|v| v.0);
    if !best.is_some_and(|(_, fs)| {
        matches!(
            fs,
            "ext2"
                | "ext3"
                | "ext4"
                | "xfs"
                | "btrfs"
                | "zfs"
                | "tmpfs"
                | "overlay"
                | "f2fs"
                | "bcachefs"
                | "ntfs3"
        )
    }) {
        return Err("Не подтверждена поддержка локальной файловой системы для SQLite WAL.".into());
    }
    Ok(())
}
#[cfg(not(any(windows, target_os = "linux")))]
fn local(_: &Path) -> ResultS<()> {
    Err("Рабочий SQLite пока не проверен для этой платформы".into())
}
fn checked_db(d: &Path) -> ResultS<Json> {
    let c = open(d, false)?;
    let ok: String = c
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .map_err(sql)?;
    if ok != "ok" {
        return Err("SQLite не прошёл integrity_check".into());
    }
    records::reconstruct(&c)
}
fn build(d: &Path, doc: &Json) -> ResultS<()> {
    let db = d.join(DB);
    let mut c = Connection::open(&db).map_err(sql)?;
    let mode: String = c
        .query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))
        .map_err(sql)?;
    if mode != "wal" {
        return Err("WAL не поддержан".into());
    }
    c.execute_batch("PRAGMA synchronous=FULL;PRAGMA trusted_schema=OFF;PRAGMA temp_store=MEMORY")
        .map_err(sql)?;
    let tx = c
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(sql)?;
    records::schema(&tx)?;
    tx.pragma_update(None, "application_id", APP).map_err(sql)?;
    tx.pragma_update(None, "user_version", SCHEMA)
        .map_err(sql)?;
    records::replace(&tx, None, doc)?;
    tx.commit().map_err(sql)?;
    let (busy, log, done): (i64, i64, i64) = c
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .map_err(sql)?;
    if busy != 0 || log != done {
        return Err("Не завершён перенос WAL в основной файл".into());
    }
    c.close().map_err(|(_, e)| sql(e))?;
    if &checked_db(d)? != doc {
        return Err(
            "После повторного открытия данные отличаются; рабочий журнал не переключён".into(),
        );
    }
    fs::OpenOptions::new()
        .write(true)
        .open(&db)
        .and_then(|f| f.sync_all())
        .map_err(error)?;
    Ok(())
}
const STAGE_NOTE: &[u8] = b"Proverka journal storage staging area: v1\n";
fn staging(d: &Path) -> ResultS<tempfile::TempDir> {
    let s = tempfile::Builder::new()
        .prefix("journal-storage-stage.")
        .tempdir_in(d)
        .map_err(error)?;
    let owner = s.path().join("owner");
    fs::write(&owner, STAGE_NOTE).map_err(error)?;
    fs::OpenOptions::new()
        .write(true)
        .open(owner)
        .and_then(|f| f.sync_all())
        .map_err(error)?;
    sync_dir(s.path())?;
    Ok(s)
}
fn put_verified(path: &Path, data: &[u8]) -> ResultS<()> {
    put_verified_from(dir(path)?, path, data)
}
fn put_verified_from(stage_root: &Path, path: &Path, data: &[u8]) -> ResultS<()> {
    let s = staging(stage_root)?;
    let p = s.path().join("prepared-document");
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&p)
        .map_err(error)?;
    f.write_all(data)
        .and_then(|_| f.sync_all())
        .map_err(error)?;
    drop(f);
    if fs::read(&p).map_err(error)? != data {
        return Err("Не удалось проверить сохранённые байты".into());
    }
    move_durable(&p, path)
}
fn drop_db(d: &Path, expected: &Json) -> ResultS<()> {
    // Вызывается только после сверки и публикации нового JSON под profile lock.
    // Последнее соединение закрыто; проверяем, что нет постороннего writer.
    let mut c = open(d, true)?;
    c.execute_batch("PRAGMA locking_mode=EXCLUSIVE")
        .map_err(sql)?;
    let tx = c
        .transaction_with_behavior(TransactionBehavior::Exclusive)
        .map_err(sql)?;
    if &records::reconstruct(&tx)? != expected {
        return Err(ERR_AMBIG.into());
    }
    tx.commit().map_err(sql)?;
    let busy: i64 = c
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
        .map_err(sql)?;
    if busy != 0 {
        return Err("Осталось открытое соединение SQLite".into());
    }
    c.close().map_err(|(_, e)| sql(e))?;
    for suffix in ["-wal", "-shm", "-journal", ""] {
        match fs::remove_file(d.join(format!("{DB}{suffix}"))) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(error(e)),
        }
    }
    sync_dir(d)
}
fn backup(d: &Path, data: &[u8]) -> ResultS<String> {
    let root = d.join("backups");
    fs::create_dir_all(&root).map_err(error)?;
    if !fs::symlink_metadata(&root).map_err(error)?.is_dir() {
        return Err("Папка backups должна быть обычной папкой внутри профиля".into());
    }
    let b = tempfile::Builder::new()
        .prefix("journal-before-sqlite-")
        .tempdir_in(&root)
        .map_err(error)?;
    let dest = b.path().join("journal.json");
    // До атомарной публикации исходные открытые байты остаются только
    // в помеченном staging корня профиля: даже после kill allow_encryption
    // его обнаружит. Внутри конечного архивного каталога нет полуфайлов.
    put_verified_from(d, &dest, data)?;
    if fs::read(&dest).map_err(error)? != data {
        return Err("Не удалось проверить копию исходного журнала".into());
    }
    let keep = b.keep();
    sync_dir(&keep)?;
    sync_dir(&root)?;
    sync_dir(d)?;
    Ok(keep
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned())
}
fn prune_stage(d: &Path) -> ResultS<()> {
    // Специально созданные временные объекты: не следуем по ссылкам, не
    // удаляем неожиданные пользовательские файлы в одноимённой папке.
    for e in fs::read_dir(d).map_err(error)? {
        let e = e.map_err(error)?;
        if !e
            .file_name()
            .to_string_lossy()
            .starts_with("journal-storage-stage.")
        {
            continue;
        }
        let ty = e.file_type().map_err(error)?;
        let p = e.path();
        if ty.is_dir() {
            let tag = p.join("owner");
            if !fs::symlink_metadata(&tag)
                .is_ok_and(|m| m.is_file() && m.len() == STAGE_NOTE.len() as u64)
                || fs::read(tag).map_err(error)? != STAGE_NOTE
            {
                return Err("Неизвестная временная папка; она сохранена, проверьте её перед включением шифрования.".into());
            }
            for c in fs::read_dir(&p).map_err(error)? {
                let c = c.map_err(error)?;
                let n = c.file_name();
                if !c.file_type().map_err(error)?.is_file()
                    || ![
                        "owner",
                        "prepared-document",
                        "journal-storage.sqlite3",
                        "journal-storage.sqlite3-wal",
                        "journal-storage.sqlite3-shm",
                        "journal-storage.sqlite3-journal",
                    ]
                    .contains(&n.to_string_lossy().as_ref())
                {
                    return Err("Во временной папке обнаружены посторонние файлы; она оставлена без изменений.".into());
                }
            }
            fs::remove_dir_all(&p).map_err(error)?;
        } else {
            return Err("Неожиданный тип временного файла SQLite".into());
        }
    }
    sync_dir(d)
}
pub(super) fn status(core: &super::core::Core) -> ResultS<Json> {
    if core.app_mode() == super::app_mode::Mode::Checking {
        return Err(RESTRICTED.into());
    }
    let d = &core.data_dir;
    let _g = lock(d)?;
    let (backend, issue) = match active(d) {
        Ok(true) => ("sqlite", String::new()),
        Ok(false) => ("json", String::new()),
        Err(reason) => ("recovery", reason),
    };
    let cleanup = fs::read_dir(d).map_err(error)?.flatten().any(|f| {
        f.file_name()
            .to_string_lossy()
            .starts_with("journal-storage-stage.")
    });
    Ok(Json::obj()
        .with("backend", backend)
        .with("protected", protected(d)?)
        .with("cleanup", cleanup)
        .with("issue", issue))
}
pub(super) fn switch(core: &super::core::Core, target: &str, confirmed: bool) -> ResultS<Json> {
    if !confirmed || !matches!(target, "sqlite" | "json") {
        return Err("Укажите формат и явно подтвердите переход.".into());
    }
    if core.app_mode() == super::app_mode::Mode::Checking {
        return Err(RESTRICTED.into());
    }
    core.ensure_loaded()?;
    let d = &core.data_dir;
    let p = d.join("journal.json");
    let mut live = core.journal.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = &live.save_error {
        return Err(format!("Сначала сохраните изменения журнала: {e}"));
    }
    let g = lock(d)?;
    allow_sql(d)?;
    local(d)?;
    let m = marker(&p)?;
    let has = exists(&d.join(DB))?;
    if !has && orphan_sidecar(d)? {
        return Err(ERR_AMBIG.into());
    }
    if m && !has {
        return Err("База журнала отсутствует; восстановите проверенную копию.".into());
    }
    let mut copy = String::new();
    if !m {
        let bytes = match vault::read_document(&p) {
            Ok(b) => b,
            Err(e) if !has && e.kind() == io::ErrorKind::NotFound => {
                let fresh = live.checked_document()?.pretty().into_bytes();
                if target == "sqlite" {
                    // Один явно зафиксированный исходный документ даже в профиле
                    // без сделанной ранее записи; это даёт восстановление на первой границе.
                    put_verified(&p, &fresh)?;
                }
                fresh
            }
            Err(e) => return Err(error(e)),
        };
        let raw =
            Journal::parse_document(std::str::from_utf8(&bytes).map_err(|_| "Журнал не в UTF-8")?)?;
        if !lossless::exact(
            std::str::from_utf8(&bytes).map_err(|_| "Журнал не в UTF-8")?,
            &raw,
        ) {
            return Err("Исходный JSON содержит повторные ключи или число, не сохраняемое без округления. Перенос остановлен, исходный файл не изменён.".into());
        }
        if has && checked_db(d)? != raw {
            return Err(ERR_AMBIG.into());
        }
        if target == "sqlite" {
            copy = backup(d, &bytes)?;
            if !has {
                let staging = staging(d)?;
                build(staging.path(), &raw)?;
                move_durable(&staging.path().join(DB), &d.join(DB))?;
                if checked_db(d)? != raw {
                    return Err("База не совпала после переноса. Исходный журнал сохранён.".into());
                }
            }
            crate::journal_storage_fault(d, "before_sqlite_marker");
            put_verified(&p, MARK)?;
            crate::journal_storage_fault(d, "after_sqlite_marker");
        } else if has {
            drop_db(d, &raw)?;
        }
    } else if target == "json" {
        let mut writer = open(d, true)?;
        let fence = writer
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sql)?;
        let ok: String = fence
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .map_err(sql)?;
        if ok != "ok" {
            return Err("SQLite не прошёл integrity_check".into());
        }
        let raw = records::reconstruct(&fence)?;
        let mut bytes = raw.pretty().into_bytes();
        if bytes.len() > 128 << 20 {
            bytes = raw.to_string().into_bytes();
        }
        if bytes.len() > 128 << 20 {
            return Err("Предел проверяемого переноса превышен; база не изменена".into());
        }
        if Journal::parse_document(std::str::from_utf8(&bytes).map_err(|_| "Кодировка")?)? != raw
        {
            return Err("Обратный экспорт не совпал; SQLite остаётся основным.".into());
        }
        crate::journal_storage_fault(d, "before_json_marker");
        put_verified(&p, &bytes)?;
        crate::journal_storage_fault(d, "after_json_marker");
        if fs::read(&p).map_err(error)? != bytes {
            return Err("Проверка записанного JSON не прошла; база сохранена.".into());
        }
        fence.commit().map_err(sql)?;
        drop(writer);
        drop_db(d, &raw)?;
    }
    prune_stage(d)?;
    drop(g);
    *live = Journal::try_load(d)?;
    Ok(Json::obj()
        .with("backend", target)
        .with("backup", copy)
        .with("verified", true))
}
/// Только новый отдельный каталог полного переносимого бэкапа (не restore).
pub(super) fn portable_snapshot(from: &Path, to: &Path) -> io::Result<()> {
    let src = dir(from).map_err(as_io)?;
    if to.try_exists()? {
        return Err(io::Error::other("Файл копии уже существует"));
    }
    let bytes = readonly(src, || {
        if !active(src).map_err(as_io)? {
            return fs::read(from);
        }
        if cfg!(feature = "checking-only") {
            return Err(io::Error::other(
                "Для полной копии SQLite-журнала откройте редакцию с журналом",
            ));
        }
        Ok(load_db(src).map_err(as_io)?.0.pretty().into_bytes())
    })?;
    put_verified(to, &bytes).map_err(as_io)
}
#[cfg(all(test, not(feature = "checking-only")))]
mod tests {
    use super::*;
    fn j(s: &str) -> Json {
        super::super::json::parse(s).unwrap()
    }
    #[test]
    fn preserves_legacy_missing_date_and_future_fields_when_editing() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("journal.json");
        let raw = r#"{"entries":[{"group":"G","student":"S","code":"X","grade":4,"future":"private S"}],"futureTop":{"v":1},"groups":[{"name":"G","extra":3}],"topics":{"G":{"X":{"title":"Same","semester":"2","future":42}}}}"#;
        fs::write(&p, raw).unwrap();
        let mut book = Journal::try_load(d.path()).unwrap();
        book.entries[0].grade = Some(5.);
        book.save().unwrap();
        let doc = j(&fs::read_to_string(p).unwrap());
        assert_eq!(doc.get("entries").as_arr().len(), 1);
        assert_eq!(doc.get("entries").idx(0).get("grade"), &Json::from(5));
        assert_eq!(
            doc.get("entries").idx(0).get("future").as_str(),
            Some("private S")
        );
        assert!(!doc
            .get("entries")
            .idx(0)
            .as_obj()
            .iter()
            .any(|(s, _)| s == "date"));
        assert_eq!(doc.get("topics"), j(raw).get("topics"));
        assert_eq!(doc.get("groups"), j(raw).get("groups"));
        assert_eq!(doc.get("futureTop"), j(raw).get("futureTop"));
        book.entries[0].date = 1700000000;
        book.entries[0].file = "вручную".into();
        book.save().unwrap();
        assert_eq!(
            j(&fs::read_to_string(d.path().join("journal.json")).unwrap())
                .get("entries")
                .idx(0)
                .get("future")
                .as_str(),
            Some("private S")
        );
        book.entries.clear();
        book.save().unwrap();
        book.entries.push(super::super::journal::Entry {
            group: "G".into(),
            student: "S".into(),
            code: "X".into(),
            grade: Some(3.),
            ..Default::default()
        });
        book.save().unwrap();
        assert!(
            j(&fs::read_to_string(d.path().join("journal.json")).unwrap())
                .get("entries")
                .idx(0)
                .get("future")
                .is_null()
        );
    }
    #[test]
    fn unrelated_replacement_and_ambiguous_duplicates_never_move_extension() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("journal.json");
        let a = r#"{"entries":[{"group":"G","student":"S","code":"X","future":"private S","grade":4}]}"#;
        fs::write(&p, a).unwrap();
        let mut b = Journal::try_load(d.path()).unwrap();
        b.entries[0].student = "T".into();
        assert!(b.save().is_err());
        assert_eq!(fs::read_to_string(&p).unwrap(), a);
        let a = r#"{"entries":[{"group":"G","student":"S","code":"X","future":"a","grade":4},{"group":"G","student":"S","code":"X","future":"b","grade":4}]}"#;
        fs::write(&p, a).unwrap();
        let mut b = Journal::try_load(d.path()).unwrap();
        b.entries.remove(0);
        assert!(b.save().is_err());
        assert_eq!(fs::read_to_string(&p).unwrap(), a);
        let a = r#"{"entries":[{"group":"G","student":"S","code":"X","future":"a","grade":4},{"group":"G","student":"T","code":"X","future":"b","grade":4}]}"#;
        fs::write(&p, a).unwrap();
        let mut b = Journal::try_load(d.path()).unwrap();
        b.entries.remove(0);
        b.save().unwrap();
        let rows = j(&fs::read_to_string(&p).unwrap()).get("entries").clone();
        assert_eq!(rows.as_arr().len(), 1);
        assert_eq!(rows.idx(0).get("future").as_str(), Some("b"));
    }
    #[test]
    fn normalized_rows_single_cell_update_rollbacks_and_unknown_database_version() {
        let d = tempfile::tempdir().unwrap();
        let a = j(
            r#"{"entries":[{"group":"G","student":"A","code":"X","grade":4},{"group":"G","student":"B","code":"X","grade":null}],"groups":[{"name":"G"}],"rosters":{"G":["A","B"]},"topics":{"G":{"X":{"semester":"1","subject":"M"},"X2":{"semester":"2","subject":"M"}}},"attendance":{"G":{"B":{"2026-01-02":"+"}},"E":{}},"other":[]}"#,
        );
        build(d.path(), &a).unwrap();
        let mut c = open(d.path(), true).unwrap();
        for (t, n) in [
            ("grade_entries", 2),
            ("roster_students", 2),
            ("study_topics", 2),
            ("attendance_cells", 1),
            ("study_groups", 1),
        ] {
            assert_eq!(
                c.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r
                    .get::<_, i64>(0))
                    .unwrap(),
                n
            );
        }
        let mut b = a.clone();
        if let Some(Json::Arr(v)) = b.get_mut("entries") {
            v[1].set("grade", 3);
        }
        let tx = c.transaction().unwrap();
        let before = tx.total_changes();
        assert!(records::replace(&tx, Some(&a), &b).unwrap());
        assert_eq!(
            tx.total_changes() - before,
            2,
            "одна ячейка и номер ревизии"
        );
        tx.rollback().unwrap();
        assert_eq!(records::reconstruct(&c).unwrap(), a);
        c.pragma_update(None, "user_version", 99).unwrap();
        drop(c);
        assert!(open(d.path(), true).is_err());
    }
    #[test]
    fn roster_transaction_needs_no_access_to_grade_or_attendance_tables() {
        let d = tempfile::tempdir().unwrap();
        let data = j(
            r#"{"entries":[{"group":"G","student":"A","code":"X","grade":4,"future":"No copy"}],"rosters":{"G":["A"]},"attendance":{"G":{"A":{"2000-01-01":"+"}}},"topics":{"G":{"X":{"subject":"Y"}}}}"#,
        );
        build(d.path(), &data).unwrap();
        let mut db = open(d.path(), true).unwrap();
        // Даже подготовка запроса к этим именам теперь вызовет ошибку.
        db.execute_batch("ALTER TABLE grade_entries RENAME TO private_grades;ALTER TABLE attendance_cells RENAME TO private_attendance;ALTER TABLE study_topics RENAME TO private_topics;").unwrap();
        let before = records::project(&db, true).unwrap();
        assert_eq!(before.get("entries"), &Json::arr());
        assert!(before.get("attendance").is_null());
        assert!(before.get("topics").is_null());
        let mut after = before.clone();
        after
            .get_mut("rosters")
            .unwrap()
            .get_mut("G")
            .unwrap()
            .push(Json::from("B"));
        let tx = db.transaction().unwrap();
        records::apply(&tx, Some(&before), &after, true).unwrap();
        tx.commit().unwrap();
        db.execute_batch("ALTER TABLE private_grades RENAME TO grade_entries;ALTER TABLE private_attendance RENAME TO attendance_cells;ALTER TABLE private_topics RENAME TO study_topics;").unwrap();
        let doc = records::reconstruct(&db).unwrap();
        for key in ["entries", "topics", "attendance"] {
            assert_eq!(doc.get(key), data.get(key));
        }
        assert_eq!(doc.get("rosters"), after.get("rosters"));
    }
    #[test]
    #[ignore = "замер на 30 000 оценок, запуск с --ignored --nocapture"]
    fn volume_measurement() {
        let d = tempfile::tempdir().unwrap();
        let mut data = Json::obj().with(
            "entries",
            Json::Arr(
                (0..30_000)
                    .map(|i| {
                        Json::obj()
                            .with("group", format!("G-{}", i / 750))
                            .with("student", format!("S-{}", i / 30 % 25))
                            .with("code", format!("P-{}", i % 30))
                            .with("grade", 2 + i % 4)
                            .with("date", 1700000000 + i)
                            .with("comment", "Синтетическое замечание")
                    })
                    .collect(),
            ),
        );
        let t = std::time::Instant::now();
        build(d.path(), &data).unwrap();
        let load_ms = t.elapsed().as_millis();
        fs::write(d.path().join("journal.json"), MARK).unwrap();
        let mut c = open(d.path(), true).unwrap();
        let plan:String=c.query_row("EXPLAIN QUERY PLAN SELECT ord FROM grade_entries WHERE json_extract(value,'$.group')=? AND json_extract(value,'$.student')=? AND json_extract(value,'$.code')=?",["G-17","S-15","P-11"],|r|r.get(3)).unwrap();
        assert!(plan.contains("grade_lookup"));
        let tx = c.transaction().unwrap();
        let read = std::time::Instant::now();
        let before = records::reconstruct(&tx).unwrap();
        let read_ms = read.elapsed().as_millis();
        assert_eq!(before, data);
        let write = std::time::Instant::now();
        if let Some(Json::Arr(rows)) = data.get_mut("entries") {
            rows[13_211].set("grade", 1)
        }
        let initial = tx.total_changes();
        records::apply(&tx, Some(&before), &data, false).unwrap();
        let changes = tx.total_changes() - initial;
        tx.commit().unwrap();
        let write_ms = write.elapsed().as_millis();
        assert_eq!(changes, 2);
        assert_eq!(records::reconstruct(&c).unwrap(), data);
        println!("30k: create/verify={load_ms}ms, reconstruct={read_ms}ms, compute diff+commit={write_ms}ms, changed={changes}, file={} bytes, query={plan}",fs::metadata(d.path().join(DB)).unwrap().len());
    }
    #[test]
    fn readonly_pre_sqlite_copy_cannot_be_reported_as_protected() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("backups/journal-before-sqlite-fixture");
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("journal.json");
        let plain = br#"{"entries":[],"synthetic_id":"example only"}"#;
        fs::write(&file, plain).unwrap();
        let original = fs::metadata(&file).unwrap().permissions();
        let mut ro = original.clone();
        ro.set_readonly(true);
        fs::set_permissions(&file, ro).unwrap();
        assert!(vault::enable_in(d.path()).is_err());
        assert!(!d.path().join("vault.json").exists());
        assert_eq!(fs::read(&file).unwrap(), plain);
        assert!(migration_backups(d.path(), true).is_err());
        fs::set_permissions(&file, original).unwrap();
        vault::init_slot(d.path());
        vault::enable_in(d.path()).unwrap();
        migration_backups(d.path(), true).unwrap();
        assert!(vault::is_sealed(&fs::read(&file).unwrap()));
        assert_eq!(vault::read(&file).unwrap(), plain);
        fs::write(&file, b"PVX2").unwrap();
        assert!(
            migration_backups(d.path(), true).is_err(),
            "magic alone is not protection"
        );
    }
    #[test]
    fn do_not_discard_vault_key_when_original_archive_is_unavailable() {
        let d = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let folder = d.path().join("backups/journal-before-sqlite-fixture");
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("journal.json");
        let bytes = br#"{"entries":[],"fixture":"key-retention"}"#;
        fs::write(&file, bytes).unwrap();
        vault::init_slot(d.path());
        vault::enable_in(d.path()).unwrap();
        assert!(require_plain_migration_backups(d.path()).is_err());
        let sealed = outside.path().join("original");
        fs::rename(&file, &sealed).unwrap();
        fs::create_dir(&file).unwrap(); // недоступный путь даже при запуске теста администратором
        assert!(vault::disable_in(d.path(), "").is_err());
        assert!(d.path().join("vault.json").is_file());
        assert!(vault::is_on_in(d.path()));
        fs::remove_dir(&file).unwrap();
        fs::rename(&sealed, &file).unwrap();
        vault::disable_in(d.path(), "").unwrap();
        assert_eq!(fs::read(&file).unwrap(), bytes);
        assert!(!d.path().join("vault.json").exists());
    }
    #[test]
    fn missing_db_marker_and_conflicting_writer_are_not_empty() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("journal.json");
        fs::write(&p, MARK).unwrap();
        assert!(Journal::try_load(d.path()).is_err());
        let a = j(r#"{"entries":[]}"#);
        build(d.path(), &a).unwrap();
        let mut b1 = Journal::try_load(d.path()).unwrap();
        let mut b2 = Journal::try_load(d.path()).unwrap();
        b1.variant_is_number = false;
        b1.save().unwrap();
        b2.groups.push(super::super::journal::GroupInfo {
            name: "race".into(),
            ..Default::default()
        });
        assert!(b2.save().is_err());
        assert_eq!(load_db(d.path()).unwrap().0.get("entries"), &Json::arr());
        fs::write(&p, br#"{"entries":[]}"#).unwrap();
        assert!(active(d.path()).is_err());
    }
}

#[cfg(all(test, feature = "checking-only"))]
pub(super) fn seed_test_store(dir: &Path, doc: &Json) -> Result<(), String> {
    build(dir, doc)?;
    put_verified(&dir.join("journal.json"), MARK)
}
