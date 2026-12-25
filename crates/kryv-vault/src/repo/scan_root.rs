use kryv_crypto::Aad;
use rusqlite::Connection;

use crate::codec::{self, Malformed};
use crate::seal::Keys;
use crate::{Result, ScanRootId, Vault};

const TABLE: &str = "scan_root";

/// A folder where projects are looked for. Never synchronized.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanRoot {
    /// Stable id.
    pub id: ScanRootId,
    /// Absolute folder path.
    pub path: String,
    /// How many levels below the folder are searched.
    pub depth: u32,
}

/// Access to the watched root folders.
#[derive(Debug)]
pub struct ScanRoots<'a> {
    pub(crate) vault: &'a mut Vault,
}

impl ScanRoots<'_> {
    /// Watches a folder, or changes the depth of one that is already watched.
    pub fn set(&mut self, path: &str, depth: u32) -> Result<ScanRoot> {
        let known = self.list()?.into_iter().find(|root| root.path == path);
        let root = ScanRoot {
            id: known.map_or_else(ScanRootId::generate, |root| Ok(root.id))?,
            path: path.to_owned(),
            depth,
        };
        let (tx, keys) = self.vault.write()?;
        let payload = keys.seal(
            &aad(root.id),
            [Some(path.as_bytes()), Some(&depth.to_le_bytes())],
        )?;
        tx.execute(
            "INSERT INTO scan_root (id, payload) VALUES (?1, ?2)
             ON CONFLICT (id) DO UPDATE SET payload = excluded.payload",
            (root.id, payload),
        )?;
        tx.commit()?;
        Ok(root)
    }

    /// Returns the watched folders.
    pub fn list(&self) -> Result<Vec<ScanRoot>> {
        let (conn, keys) = self.vault.read();
        let mut statement = conn.prepare("SELECT id, payload FROM scan_root ORDER BY rowid")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get::<_, Vec<u8>>(1)?)))?;
        rows.map(|row| {
            let (id, payload) = row?;
            keys.open(TABLE, &aad(id), &payload, |[path, depth]| {
                let depth = depth.ok_or(Malformed)?.try_into().map_err(|_| Malformed)?;
                Ok(ScanRoot {
                    id,
                    path: codec::text(path)?.to_owned(),
                    depth: u32::from_le_bytes(depth),
                })
            })
        })
        .collect()
    }

    /// Stops watching a folder.
    pub fn remove(&mut self, id: ScanRootId) -> Result<()> {
        let (tx, _) = self.vault.write()?;
        tx.execute("DELETE FROM scan_root WHERE id = ?1", [id])?;
        tx.commit()
    }
}

pub(super) fn rekey(tx: &Connection, old: &Keys, next: &Keys) -> Result<()> {
    super::reseal(tx, old, next, TABLE, "id", |row| Ok(aad(row.get(0)?)))
}

fn aad(id: ScanRootId) -> Aad {
    Aad::new(TABLE, id.as_bytes(), 1)
}
