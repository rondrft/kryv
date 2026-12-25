use kryv_crypto::Aad;
use rusqlite::{Connection, OptionalExtension, params};

use super::project;
use crate::codec;
use crate::seal::{Keys, now_ms};
use crate::{DeviceId, ProjectId, Result, Vault};

const TABLE: &str = "project_location";

/// Where a project lives on a device. Never synchronized.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    /// The project.
    pub project_id: ProjectId,
    /// The device.
    pub device_id: DeviceId,
    /// When the folder was last seen, in Unix milliseconds.
    pub last_seen: i64,
    /// Absolute folder path.
    pub path: String,
}

/// Access to project locations.
#[derive(Debug)]
pub struct Locations<'a> {
    pub(crate) vault: &'a mut Vault,
}

impl Locations<'_> {
    /// Records that a project was just seen at `path`, replacing its previous location.
    pub fn set(
        &mut self,
        project_id: ProjectId,
        device_id: DeviceId,
        path: &str,
    ) -> Result<Location> {
        let last_seen = now_ms();
        let (tx, keys) = self.vault.write()?;
        project::load(&tx, keys, project_id)?;
        let payload = keys.seal(
            &aad(project_id, device_id, last_seen),
            [Some(path.as_bytes())],
        )?;
        tx.execute(
            "INSERT INTO project_location (project_id, device_id, payload, last_seen)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (project_id, device_id) DO UPDATE SET
                 payload = excluded.payload,
                 last_seen = excluded.last_seen",
            params![project_id, device_id, payload, last_seen],
        )?;
        tx.commit()?;
        Ok(Location {
            project_id,
            device_id,
            last_seen,
            path: path.to_owned(),
        })
    }

    /// Returns where a project lives on a device, if known.
    pub fn get(&self, project_id: ProjectId, device_id: DeviceId) -> Result<Option<Location>> {
        let (conn, keys) = self.vault.read();
        conn.query_row(
            "SELECT payload, last_seen FROM project_location
             WHERE project_id = ?1 AND device_id = ?2",
            params![project_id, device_id],
            |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get(1)?)),
        )
        .optional()?
        .map(|(payload, last_seen)| open(keys, project_id, device_id, last_seen, &payload))
        .transpose()
    }

    /// Returns the known locations on a device.
    pub fn list(&self, device_id: DeviceId) -> Result<Vec<Location>> {
        let (conn, keys) = self.vault.read();
        let mut statement = conn.prepare(
            "SELECT project_id, payload, last_seen FROM project_location
             WHERE device_id = ?1 ORDER BY rowid",
        )?;
        let rows = statement.query_map([device_id], |row| {
            Ok((row.get(0)?, row.get::<_, Vec<u8>>(1)?, row.get(2)?))
        })?;
        rows.map(|row| {
            let (project_id, payload, last_seen) = row?;
            open(keys, project_id, device_id, last_seen, &payload)
        })
        .collect()
    }

    /// Forgets where a project lives on a device.
    pub fn remove(&mut self, project_id: ProjectId, device_id: DeviceId) -> Result<()> {
        let (tx, _) = self.vault.write()?;
        tx.execute(
            "DELETE FROM project_location WHERE project_id = ?1 AND device_id = ?2",
            params![project_id, device_id],
        )?;
        tx.commit()?;
        Ok(())
    }
}

pub(super) fn rekey(tx: &Connection, old: &Keys, next: &Keys) -> Result<()> {
    let columns = "project_id, device_id, last_seen";
    super::reseal(tx, old, next, TABLE, columns, |row| {
        Ok(aad(row.get(0)?, row.get(1)?, row.get(2)?))
    })
}

fn aad(project_id: ProjectId, device_id: DeviceId, last_seen: i64) -> Aad {
    Aad::new(TABLE, project_id.as_bytes(), 1)
        .bytes(device_id.as_bytes())
        .int(last_seen)
}

fn open(
    keys: &Keys,
    project_id: ProjectId,
    device_id: DeviceId,
    last_seen: i64,
    payload: &[u8],
) -> Result<Location> {
    let aad = aad(project_id, device_id, last_seen);
    let path = keys.open(TABLE, &aad, payload, |[path]| {
        codec::text(path).map(str::to_owned)
    })?;
    Ok(Location {
        project_id,
        device_id,
        last_seen,
        path,
    })
}
