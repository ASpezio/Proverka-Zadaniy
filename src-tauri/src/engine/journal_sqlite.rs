//! Опыт миграции, а НЕ основное хранилище. Рабочий журнал здесь никогда не
//! открывается на запись. В SQLite (включая WAL и backup) уходит только
//! защищённый пакет с одноразовым случайным кодом, который остаётся в памяти.
use super::{core::Core, journal::Journal, json::Json, vault};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use std::path::Path;

const APP_ID: i32 = 0x50564a52; // PVJR
const VERSION: i32 = 1;

fn db_error(e: rusqlite::Error) -> String {
    format!("SQLite: {e}")
}

fn upgrade(conn: &mut Connection) -> Result<(), String> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(db_error)?;
    let id: i32 = tx
        .query_row("PRAGMA application_id", [], |r| r.get(0))
        .map_err(db_error)?;
    let version: i32 = tx
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(db_error)?;
    match (id, version) {
        (0, 0) => {
            let objects: i64 = tx
                .query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))
                .map_err(db_error)?;
            if objects != 0 {
                return Err("Это не новая база журнала".into());
            }
            tx.execute_batch(
                "CREATE TABLE journal_snapshot (
                    revision INTEGER PRIMARY KEY CHECK(revision > 0),
                    payload BLOB NOT NULL CHECK(typeof(payload) = 'blob' AND length(payload)>0)
                ) STRICT;",
            )
            .map_err(db_error)?;
            tx.pragma_update(None, "application_id", APP_ID)
                .map_err(db_error)?;
            tx.pragma_update(None, "user_version", VERSION)
                .map_err(db_error)?;
        }
        (APP_ID, VERSION) => {}
        _ => return Err("Неизвестная версия или назначение базы; изменение запрещено".into()),
    }
    tx.commit().map_err(db_error)
}

fn verify(conn: &Connection, sealed: &[u8]) -> Result<Vec<u8>, String> {
    let ok: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .map_err(db_error)?;
    if ok != "ok" {
        return Err("База не прошла проверку целостности".into());
    }
    let id: i32 = conn
        .query_row("PRAGMA application_id", [], |r| r.get(0))
        .map_err(db_error)?;
    let v: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(db_error)?;
    let rows: i64 = conn
        .query_row("SELECT count(*) FROM journal_snapshot", [], |r| r.get(0))
        .map_err(db_error)?;
    if (id, v, rows) != (APP_ID, VERSION, 1) {
        return Err("Неверная схема или число ревизий после отката".into());
    }
    let payload: Vec<u8> = conn
        .query_row(
            "SELECT payload FROM journal_snapshot WHERE revision=1",
            [],
            |r| r.get(0),
        )
        .map_err(db_error)?;
    if payload != sealed || !vault::is_pack(&payload) {
        return Err("Восстановленная копия не совпала с исходным пакетом".into());
    }
    Ok(payload)
}

fn rehearse(dir: &Path, plain: &[u8]) -> Result<Json, String> {
    let document =
        Journal::parse_document(std::str::from_utf8(plain).map_err(|_| "Журнал не в UTF-8")?)?;
    let entries = document.get("entries").as_arr().len();
    drop(document);
    let code = vault::new_pack_code()?;
    let sealed = vault::seal_pack(&code, plain)?;
    if !vault::is_pack(&sealed) || sealed == plain {
        return Err("Шифрование тестового пакета не выполнено".into());
    }

    let mut conn = Connection::open(dir.join("candidate.db")).map_err(db_error)?;
    let mode: String = conn
        .query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))
        .map_err(db_error)?;
    if mode != "wal" {
        return Err("Файловая система не поддерживает WAL".into());
    }
    conn.execute_batch(
        "PRAGMA synchronous=FULL; PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY;",
    )
    .map_err(db_error)?;
    upgrade(&mut conn)?;
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(db_error)?;
    tx.execute(
        "INSERT INTO journal_snapshot(revision,payload) VALUES(1,?)",
        [&sealed],
    )
    .map_err(db_error)?;
    tx.commit().map_err(db_error)?;

    // Отменённая транзакция не должна стереть последнюю зафиксированную ревизию.
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(db_error)?;
    tx.execute("DELETE FROM journal_snapshot WHERE revision=1", [])
        .map_err(db_error)?;
    tx.rollback().map_err(db_error)?;
    verify(&conn, &sealed)?;

    // Online backup includes committed WAL pages. Never copy a live .db file by itself.
    let backup = dir.join("backup.db");
    conn.backup(rusqlite::MAIN_DB, &backup, rusqlite::backup::NO_PROGRESS)
        .map_err(db_error)?;
    drop(conn);
    let restored =
        Connection::open_with_flags(backup, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(db_error)?;
    let bytes = vault::open_pack(&code, &verify(&restored, &sealed)?)?;
    if bytes != plain {
        return Err("Восстановленный журнал отличается от исходного".into());
    }
    // Exact bytes preserve extensions and old schemas; also exercise the production parser on restore.
    Journal::parse_document(std::str::from_utf8(&bytes).map_err(|_| "Неверная кодировка копии")?)?;
    Ok(Json::obj()
        .with("entries", entries)
        .with("bytes", plain.len())
        .with("schema", VERSION as i64)
        .with("mode", mode)
        .with("rollback", true)
        .with("backup", true)
        .with("identical", true))
}

pub(super) fn run(core: &Core, confirmed: bool) -> Result<Json, String> {
    if !confirmed {
        return Err("Для проверки нужна явная команда преподавателя".into());
    }
    core.ensure_loaded()?;
    if core.app_mode() == super::app_mode::Mode::Checking {
        return Err("Откройте модуль журнала".into());
    }
    // Read the committed file rather than reserializing the model, silently
    // discarding unknown fields, or flushing unsaved state into the user's file.
    let path = core.data_dir.join("journal.json");
    let plain = if super::journal_store::active(&core.data_dir)? {
        super::journal_store::read(&path).map(String::into_bytes)
    } else {
        vault::read_document(&path)
    }
    .map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "Сохранённого журнала ещё нет".to_owned()
        } else {
            format!("Не удалось прочитать сохранённый журнал: {e}")
        }
    })?;
    if plain.len() > (128 << 20) {
        return Err("Журнал превышает 128 МиБ".into());
    }
    let scratch = tempfile::Builder::new()
        .prefix("pv-journal-rehearsal-")
        .tempdir()
        .map_err(|e| format!("Не удалось создать временную папку: {e}"))?;
    let result = rehearse(scratch.path(), &plain);
    scratch
        .close()
        .map_err(|e| format!("Не удалось удалить временную зашифрованную копию: {e}"))?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    const ORIGINAL: &[u8] = br#"{"entries":[{"student":"SYNTHETIC_52f569_grade"}],"future_extension":{"new_key":[1,2]}}"#;

    #[test]
    fn encrypted_wal_backup_restores_every_byte() {
        let dir = tempfile::tempdir().unwrap();
        let r = rehearse(dir.path(), ORIGINAL).unwrap();
        assert_eq!(r.get("entries").i64_or(-1), 1);
        assert!(r.get("identical").bool_or(false) && r.get("rollback").bool_or(false));
        for file in std::fs::read_dir(dir.path()).unwrap() {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            assert!(!bytes.windows(12).any(|s| s == b"SYNTHETIC_52"));
        }
    }

    #[test]
    fn rejects_bad_document_without_creating_database() {
        let dir = tempfile::tempdir().unwrap();
        assert!(rehearse(dir.path(), br#"{"entries":7}"#).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn unknown_schema_is_not_downgraded_and_broken_payload_rejected() {
        let mut db = Connection::open_in_memory().unwrap();
        upgrade(&mut db).unwrap();
        db.execute_batch("PRAGMA user_version=9").unwrap();
        assert!(upgrade(&mut db).is_err());
        assert_eq!(
            db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            9
        );
        db.execute_batch(
            "PRAGMA user_version=1; INSERT INTO journal_snapshot VALUES(1, x'000102')",
        )
        .unwrap();
        assert!(verify(&db, b"synthetic").is_err());
        let mut foreign = Connection::open_in_memory().unwrap();
        foreign
            .execute_batch("CREATE TABLE unrelated(a INTEGER)")
            .unwrap();
        assert!(upgrade(&mut foreign).is_err());
    }
}
