use std::fs::File;
use std::io::Read;
use std::path::Path;

use rusqlite::{Connection, Transaction, TransactionBehavior};

use crate::{Error, Result};

/// Marks the SQLite file as a Kryv vault ("KRYV" in ASCII).
pub(crate) const APPLICATION_ID: i32 = 0x4b52_5956;

/// Size of the header of a SQLite file.
const HEADER_LEN: usize = 100;
const MAGIC: &[u8; 16] = b"SQLite format 3\0";

/// The file of a vault that an early version created and never closed. The rest of it is zeros.
const UNCLOSED_LEN: usize = 4096;
const UNCLOSED_START: &[u8; 106] = b"SQLite format 3\0\
    \x10\x00\x02\x02\x00\x40\x20\x20\x00\x00\x00\x01\x00\x00\x00\x01\
    \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
    \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01\
    \x00\x2e\x9d\x98\x0d\x00\x00\x00\x00\x10";

/// Each entry upgrades the schema by one version. Released entries must never change.
const MIGRATIONS: &[&str] = &[
    include_str!("migrations/0001_initial.sql"),
    include_str!("migrations/0002_delivery_mode.sql"),
    include_str!("migrations/0003_missing_tables.sql"),
    include_str!("migrations/0004_sync.sql"),
    include_str!("migrations/0005_key_rotation.sql"),
];
pub(crate) const LATEST: u32 = MIGRATIONS.len() as u32;

pub(crate) fn configure(conn: &Connection) -> Result<()> {
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "FULL")?;
    conn.pragma_update(None, "secure_delete", "ON")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "trusted_schema", "OFF")?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    Ok(())
}

/// What the first bytes of a file say about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileKind {
    Vault,
    /// A vault of an early version that was never closed, so that everything, even the
    /// application id, is still in the write-ahead log. Its schema has to be checked too.
    Unclosed,
}

/// Rejects a file that is not a vault, or that a newer version wrote, from its first bytes. Unlike
/// SQLite, this never creates files next to it. `log` is the write-ahead log, if it has changes.
///
/// On Unix, closing the file releases every lock that the process holds on it, so nothing else in
/// the process may be writing to the vault.
pub(crate) fn check_file(path: &Path, log: Option<&Path>) -> Result<FileKind> {
    // One byte more than an unclosed vault has.
    let header = read_start(path, UNCLOSED_LEN + 1)?;
    if header.len() < HEADER_LEN || !header.starts_with(MAGIC) {
        return Err(Error::NotAVault);
    }
    if number(&header, 68) != APPLICATION_ID {
        let Some(log) = log.filter(|_| is_unclosed(&header)) else {
            return Err(Error::NotAVault);
        };
        let starts = log_starts_a_vault(log);
        if matches!(starts, Ok(true)) {
            return Ok(FileKind::Unclosed);
        }
        // Another program may have moved the log into the file after the header was read.
        if read_start(path, UNCLOSED_LEN + 1)? != header {
            return check_file(path, Some(log));
        }
        return Err(starts.err().unwrap_or(Error::NotAVault));
    }
    match number(&header, 60) {
        // The version may still be in the log.
        0 if log.is_some() => {}
        version => check_version(version.into())?,
    }
    Ok(FileKind::Vault)
}

/// Whether a file without an application id is exactly what the early versions wrote before the
/// log: an empty page.
fn is_unclosed(file: &[u8]) -> bool {
    file.len() == UNCLOSED_LEN
        && file.starts_with(UNCLOSED_START)
        && file[UNCLOSED_START.len()..].iter().all(|byte| *byte == 0)
}

/// Whether the first change in a log gives the application id to an empty database, which is how
/// the early versions created a vault.
fn log_starts_a_vault(log: &Path) -> Result<bool> {
    const LOG_HEADER: usize = 32;
    const PAGE: usize = LOG_HEADER + 24;
    let log = read_start(log, PAGE + HEADER_LEN)?;
    Ok(log.len() == PAGE + HEADER_LEN
        // The format of the log, its version, and the size of its pages.
        && log.starts_with(&[0x37, 0x7f, 0x06, 0x82, 0x00, 0x2d, 0xe2, 0x18, 0, 0, 0x10, 0])
        && number(&log, LOG_HEADER) == 1
        // Otherwise the page is left from an older log.
        && log[LOG_HEADER + 8..LOG_HEADER + 16] == log[16..24]
        && log[PAGE..].starts_with(MAGIC)
        && number(&log, PAGE + 68) == APPLICATION_ID)
}

fn read_start(path: &Path, len: usize) -> Result<Vec<u8>> {
    let mut start = Vec::with_capacity(len);
    File::open(path)?.take(len as u64).read_to_end(&mut start)?;
    Ok(start)
}

fn number(bytes: &[u8], at: usize) -> i32 {
    i32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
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

/// Whether opening the vault would change its format.
pub(crate) fn is_outdated(conn: &Connection) -> Result<bool> {
    let version: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    Ok(version < LATEST)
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

/// Whether the database has exactly the objects of the version that it says to be.
pub(crate) fn is_known(conn: &Connection) -> Result<bool> {
    let _snapshot = snapshot(conn)?;
    let (version, reference) = reference(conn)?;
    let found = objects(conn)?;
    if found == objects(&reference)? {
        return Ok(true);
    }
    // The first builds had not added these tables to version 1 yet.
    reference.execute_batch("DROP TABLE env_file_state; DROP TABLE scan_root")?;
    Ok(version == 1 && found == objects(&reference)?)
}

/// Whether every object of the database comes from the migrations. A trigger or a view added by
/// somebody else would run as part of later reads and writes, and could undo them.
pub(crate) fn has_only_known(conn: &Connection) -> Result<bool> {
    let _snapshot = snapshot(conn)?;
    let known = objects(&reference(conn)?.1)?;
    Ok(objects(conn)?.iter().all(|object| known.contains(object)))
}

/// Until it is dropped, every read sees the same database. Without it, another program could upgrade the vault
/// between reading its version and its objects, which would then not match.
fn snapshot(conn: &Connection) -> Result<Transaction<'_>> {
    Ok(conn.unchecked_transaction()?)
}

/// The version that a database says to have, and an empty database of that version.
fn reference(conn: &Connection) -> Result<(u32, Connection)> {
    let version: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let reference = Connection::open_in_memory()?;
    for migration in MIGRATIONS.iter().take(version as usize) {
        reference.execute_batch(migration)?;
    }
    Ok((version, reference))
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
