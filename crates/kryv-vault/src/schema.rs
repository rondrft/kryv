use std::fs::File;
use std::io::Read;
use std::path::Path;

use rusqlite::{Connection, TransactionBehavior};

use crate::{Error, Result};

/// Marks the SQLite file as a Kryv vault ("KRYV" in ASCII).
pub(crate) const APPLICATION_ID: i32 = 0x4b52_5956;

/// Size of the header of a SQLite file.
const HEADER_LEN: usize = 100;
const MAGIC: &[u8; 16] = b"SQLite format 3\0";

/// Each entry upgrades the schema by one version. Released entries must never change.
const MIGRATIONS: &[&str] = &[
    include_str!("migrations/0001_initial.sql"),
    include_str!("migrations/0002_delivery_mode.sql"),
];
const LATEST: u32 = MIGRATIONS.len() as u32;

pub(crate) fn configure(conn: &Connection) -> Result<()> {
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "FULL")?;
    conn.pragma_update(None, "secure_delete", "ON")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "trusted_schema", "OFF")?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    Ok(())
}

/// Rejects a file that is not a vault, or that a newer version wrote, from its first bytes. Unlike
/// SQLite, this never creates files next to it. `has_log` is whether there are changes that are
/// still only in the write-ahead log.
///
/// On Unix, closing the file releases every lock that the process holds on it, so nothing else in
/// the process may be writing to the vault.
pub(crate) fn check_file(path: &Path, has_log: bool) -> Result<()> {
    let mut header = Vec::with_capacity(HEADER_LEN);
    File::open(path)?
        .take(HEADER_LEN as u64)
        .read_to_end(&mut header)?;
    if header.len() < HEADER_LEN || !header.starts_with(MAGIC) {
        return Err(Error::NotAVault);
    }
    let number = |at: usize| {
        let bytes = [header[at], header[at + 1], header[at + 2], header[at + 3]];
        i32::from_be_bytes(bytes)
    };
    if number(68) != APPLICATION_ID {
        return Err(Error::NotAVault);
    }
    match number(60) {
        // The version may still be in the log.
        0 if has_log => Ok(()),
        version => check_version(version.into()),
    }
}

/// Rejects a vault that this version cannot read, without writing to it.
pub(crate) fn check(conn: &Connection) -> Result<()> {
    check_version(conn.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

fn check_version(version: i64) -> Result<()> {
    if version == 0 {
        // Its creation never finished.
        return Err(Error::NotAVault);
    }
    if !(1..=i64::from(LATEST)).contains(&version) {
        return Err(Error::UnsupportedVersion);
    }
    Ok(())
}

pub(crate) fn migrate(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current: u32 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let pending = MIGRATIONS
        .get(current as usize..)
        .ok_or(Error::UnsupportedVersion)?;
    if pending.is_empty() {
        return Ok(());
    }
    for migration in pending {
        tx.execute_batch(migration)?;
    }
    tx.pragma_update(None, "user_version", LATEST)?;
    tx.commit()?;
    Ok(())
}

/// Whether the database has exactly the objects created by the migrations.
pub(crate) fn is_pristine(conn: &Connection) -> Result<bool> {
    let mut reference = Connection::open_in_memory()?;
    migrate(&mut reference)?;
    Ok(objects(conn)? == objects(&reference)?)
}

fn objects(conn: &Connection) -> Result<Vec<(String, String, Option<String>)>> {
    let mut statement = conn.prepare("SELECT type, name, sql FROM sqlite_schema ORDER BY name")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn pragma(conn: &Connection, name: &str) -> String {
        conn.query_row(
            &format!("SELECT CAST({name} AS TEXT) FROM pragma_{name}"),
            [],
            |row| row.get(0),
        )
        .unwrap()
    }

    #[test]
    fn migrations_run_once() {
        let mut conn = Connection::open_in_memory().unwrap();
        for _ in 0..2 {
            migrate(&mut conn).unwrap();
            assert_eq!(pragma(&conn, "user_version"), LATEST.to_string());
        }
    }

    #[test]
    fn newer_schema_is_rejected() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", LATEST + 1)
            .unwrap();
        assert!(matches!(migrate(&mut conn), Err(Error::UnsupportedVersion)));
    }

    #[test]
    fn connections_are_hardened() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("test.db")).unwrap();
        configure(&conn).unwrap();
        assert_eq!(pragma(&conn, "journal_mode"), "wal");
        assert_eq!(pragma(&conn, "secure_delete"), "1");
        assert_eq!(pragma(&conn, "foreign_keys"), "1");
    }
}
