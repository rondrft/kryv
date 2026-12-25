use kryv_crypto::Aad;
use rusqlite::{Connection, OptionalExtension, params};

use super::env_file;
use crate::codec::Malformed;
use crate::seal::{Keys, now_ms};
use crate::{DeviceId, EnvFileId, Result, Vault};

const TABLE: &str = "env_file_state";

/// Access to what was last written to disk for each env file. Never synchronized.
#[derive(Debug)]
pub struct FileStates<'a> {
    pub(crate) vault: &'a mut Vault,
}

impl FileStates<'_> {
    /// Records the digest of an env file as it is now on this device's disk.
    pub fn set(&mut self, id: EnvFileId, device_id: DeviceId, digest: &[u8; 32]) -> Result<()> {
        let written_at = now_ms();
        let (tx, keys) = self.vault.write()?;
        env_file::load(&tx, keys, id)?;
        let payload = keys.seal(&aad(id, device_id, written_at), [Some(digest)])?;
        tx.execute(
            "INSERT INTO env_file_state (env_file_id, device_id, payload, written_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (env_file_id, device_id) DO UPDATE SET
                 payload = excluded.payload,
                 written_at = excluded.written_at",
            params![id, device_id, payload, written_at],
        )?;
        tx.commit()
    }

    /// Returns the digest recorded for an env file, if any.
    pub fn get(&self, id: EnvFileId, device_id: DeviceId) -> Result<Option<[u8; 32]>> {
        let (conn, keys) = self.vault.read();
        conn.query_row(
            "SELECT payload, written_at FROM env_file_state
             WHERE env_file_id = ?1 AND device_id = ?2",
            params![id, device_id],
            |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get(1)?)),
        )
        .optional()?
        .map(|(payload, written_at)| {
            keys.open(
                TABLE,
                &aad(id, device_id, written_at),
                &payload,
                |[digest]| digest.ok_or(Malformed)?.try_into().map_err(|_| Malformed),
            )
        })
        .transpose()
    }
}

pub(super) fn rekey(tx: &Connection, old: &Keys, next: &Keys) -> Result<()> {
    let columns = "env_file_id, device_id, written_at";
    super::reseal(tx, old, next, TABLE, columns, |row| {
        Ok(aad(row.get(0)?, row.get(1)?, row.get(2)?))
    })
}

fn aad(id: EnvFileId, device_id: DeviceId, written_at: i64) -> Aad {
    Aad::new(TABLE, id.as_bytes(), 1)
        .bytes(device_id.as_bytes())
        .int(written_at)
}
