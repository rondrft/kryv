use std::io;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::vault::{connect, remove_files};
use crate::{Error, Result, Vault, repo, schema};

/// Tables that only make sense on the device that wrote them.
const LOCAL_TABLES: [&str; 9] = [
    "project_location",
    "env_file_state",
    "scan_root",
    "audit_event",
    "sync_account",
    "sync_state",
    "sync_conflict",
    "sync_sending",
    "sync_rotation",
];

impl Vault {
    /// Writes an encrypted copy of the vault to `path`, which must not exist. It opens with the
    /// same password and recovery key, and leaves out everything tied to this device.
    pub fn export(&self, path: &Path) -> Result<()> {
        if path.try_exists()? {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists).into());
        }
        let mut partial = path.as_os_str().to_owned();
        partial.push(format!(
            ".{:08x}.partial",
            u32::from_le_bytes(kryv_crypto::random_bytes()?)
        ));
        let partial = PathBuf::from(partial);
        let result = self
            .copy_to(&partial)
            .and_then(|()| Ok(std::fs::rename(&partial, path)?));
        if result.is_err() {
            remove_files(&partial);
        }
        result
    }

    /// Decrypts every synchronized record and checks the database structure. Meant for vaults
    /// that come from outside, such as a backup.
    pub fn verify(&self) -> Result<()> {
        let (conn, keys) = self.read();
        check_structure(conn)?;
        repo::verify(conn, keys)
    }

    /// Deletes everything tied to one device, which a vault that comes from outside may still have.
    pub fn forget_local_data(&mut self) -> Result<()> {
        let (tx, _) = self.write()?;
        delete_local_data(&tx)?;
        tx.commit()
    }

    fn copy_to(&self, path: &Path) -> Result<()> {
        let target = path
            .to_str()
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        // SQLite accepts an empty file, and would create one with the permissions of the folder.
        kryv_platform::create_private(path)?;
        self.read().0.execute("VACUUM INTO ?1", [target])?;
        let copy = connect(path)?;
        strip_local_data(&copy)?;
        copy.close().map_err(|(_, error)| error)?;
        Ok(())
    }
}

/// Copies the whole vault before a change of format, which has no way back. The name appears only once
/// the copy is complete and on the disk, so an interruption never leaves half of one.
pub(crate) fn save_before_upgrade(conn: &Connection, path: &Path) -> Result<()> {
    let mut partial = path.as_os_str().to_owned();
    partial.push(format!(
        ".{:08x}.partial",
        u32::from_le_bytes(kryv_crypto::random_bytes()?)
    ));
    let partial = PathBuf::from(partial);
    let target = partial
        .to_str()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    kryv_platform::create_private(&partial)?;
    let copied = conn
        .execute("VACUUM INTO ?1", [target])
        .map_err(Error::from)
        .and_then(|_| {
            let copy = connect(&partial)?;
            // Another program may have upgraded the vault just before the copy.
            let is_old = schema::is_outdated(&copy)?;
            copy.close().map_err(|(_, error)| error)?;
            std::fs::OpenOptions::new()
                .write(true)
                .open(&partial)?
                .sync_all()?;
            // If it has done it since then, that one has the copy.
            if is_old && schema::is_outdated(conn)? {
                std::fs::rename(&partial, path)?;
            }
            Ok(())
        });
    remove_files(&partial);
    copied
}

pub(crate) fn check_structure(conn: &Connection) -> Result<()> {
    let report: String = conn.query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))?;
    let mut foreign_keys = conn.prepare("PRAGMA foreign_key_check")?;
    // A trigger or view added to the file would run as part of later writes.
    if report != "ok" || foreign_keys.exists([])? || !schema::is_pristine(conn)? {
        return Err(Error::Integrity { table: "schema" });
    }
    Ok(())
}

fn strip_local_data(copy: &Connection) -> Result<()> {
    // A single file is easier to move around than one with a write-ahead log.
    copy.pragma_update(None, "journal_mode", "DELETE")?;
    copy.pragma_update(None, "secure_delete", "ON")?;
    delete_local_data(copy)?;
    copy.execute_batch("VACUUM")?;
    Ok(())
}

fn delete_local_data(conn: &Connection) -> Result<()> {
    for table in LOCAL_TABLES {
        conn.execute(&format!("DELETE FROM {table}"), [])?;
    }
    Ok(())
}
