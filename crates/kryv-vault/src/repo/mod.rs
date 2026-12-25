pub(crate) mod audit;
pub(crate) mod env_file;
pub(crate) mod file_state;
pub(crate) mod location;
pub(crate) mod project;
pub(crate) mod scan_root;
pub(crate) mod variable;

use kryv_crypto::Aad;
use rusqlite::{Connection, Row, params};
use zeroize::Zeroizing;

use crate::seal::Keys;
use crate::{Error, Result};

pub(crate) fn verify(conn: &Connection, keys: &Keys) -> Result<()> {
    project::verify(conn, keys)?;
    env_file::verify(conn, keys)?;
    variable::verify(conn, keys)?;
    crate::sync::verify(conn, keys)?;
    crate::rotation::verify(conn, keys)
}

/// Encrypts every record again with another key. Nothing else about them changes.
pub(crate) fn rekey(tx: &Connection, old: &Keys, next: &Keys) -> Result<()> {
    project::rekey(tx, old, next)?;
    env_file::rekey(tx, old, next)?;
    variable::rekey(tx, old, next)?;
    location::rekey(tx, old, next)?;
    file_state::rekey(tx, old, next)?;
    scan_root::rekey(tx, old, next)?;
    audit::rekey(tx, old, next)
}

/// Encrypts the payloads of a table again. `columns` are the ones that `aad` reads.
pub(crate) fn reseal(
    tx: &Connection,
    old: &Keys,
    next: &Keys,
    table: &'static str,
    columns: &str,
    aad: impl Fn(&Row<'_>) -> rusqlite::Result<Aad>,
) -> Result<()> {
    let mut rows = tx.prepare(&format!("SELECT rowid FROM {table}"))?;
    let rows = rows.query_map([], |row| row.get::<_, i64>(0))?;
    // All of them first, because changing a table while reading it can show a row twice.
    let rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut read = tx.prepare(&format!(
        "SELECT {columns}, payload AS sealed FROM {table} WHERE rowid = ?1"
    ))?;
    let mut write = tx.prepare(&format!("UPDATE {table} SET payload = ?2 WHERE rowid = ?1"))?;
    for id in rows {
        let (aad, sealed) = read.query_row([id], |row| {
            Ok((aad(row)?, row.get::<_, Vec<u8>>("sealed")?))
        })?;
        let plain = old.open_raw(table, &aad, &sealed)?;
        write.execute(params![id, next.seal_raw(&aad, &plain)?])?;
    }
    Ok(())
}

/// A record as another device needs it: with everything but the revision, which each device counts.
pub(crate) struct Contents {
    /// The project of an env file, the env file of a variable, or the variable of a previous value.
    pub(crate) parent: Option<[u8; 16]>,
    pub(crate) updated_at: i64,
    pub(crate) is_deleted: bool,
    /// The decrypted payload.
    pub(crate) body: Zeroizing<Vec<u8>>,
}

fn check_rev(expected: u32, current: u32) -> Result<()> {
    if expected != current {
        return Err(Error::Conflict { expected, current });
    }
    Ok(())
}
