use kryv_crypto::Aad;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use super::audit::{self, AuditAction, AuditObject};
use super::{check_rev, project, variable};
use crate::codec;
use crate::seal::{Keys, now_ms};
use crate::{EnvFileId, Error, ProjectId, Result, Vault};

const TABLE: &str = "env_file";
const COLUMNS: &str = "id, project_id, payload, rev, updated_at, deleted";

/// Encrypted contents of an env file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvFileData {
    /// Path relative to the project folder, such as `.env.local`.
    pub path: String,
    /// Kind of environment, such as `local` or `production`.
    pub environment: String,
}

/// A stored env file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvFile {
    /// Stable id.
    pub id: EnvFileId,
    /// Project it belongs to.
    pub project_id: ProjectId,
    /// Revision, incremented on every change.
    pub rev: u32,
    /// Last change, in Unix milliseconds.
    pub updated_at: i64,
    /// Decrypted contents.
    pub data: EnvFileData,
}

/// Access to env files.
#[derive(Debug)]
pub struct EnvFiles<'a> {
    pub(crate) vault: &'a mut Vault,
}

impl EnvFiles<'_> {
    /// Adds an env file to a project.
    pub fn create(&mut self, project_id: ProjectId, data: EnvFileData) -> Result<EnvFile> {
        let file = EnvFile {
            id: EnvFileId::generate()?,
            project_id,
            rev: 1,
            updated_at: now_ms(),
            data,
        };
        let (tx, keys) = self.vault.write()?;
        project::load(&tx, keys, project_id)?;
        save(&tx, keys, &file, false)?;
        audit::record(
            &tx,
            keys,
            AuditAction::Created,
            AuditObject::EnvFile(file.id),
        )?;
        tx.commit()?;
        Ok(file)
    }

    /// Returns an env file.
    pub fn get(&self, id: EnvFileId) -> Result<EnvFile> {
        let (conn, keys) = self.vault.read();
        load(conn, keys, id)
    }

    /// Returns the env files of a project in creation order.
    pub fn list(&self, project_id: ProjectId) -> Result<Vec<EnvFile>> {
        let (conn, keys) = self.vault.read();
        list(conn, keys, project_id)
    }

    /// Replaces the contents of an env file that is still at `expected_rev`.
    pub fn update(
        &mut self,
        id: EnvFileId,
        expected_rev: u32,
        data: EnvFileData,
    ) -> Result<EnvFile> {
        let (tx, keys) = self.vault.write()?;
        let current = load(&tx, keys, id)?;
        check_rev(expected_rev, current.rev)?;
        let file = EnvFile {
            rev: current.rev + 1,
            updated_at: now_ms(),
            data,
            ..current
        };
        save(&tx, keys, &file, false)?;
        audit::record(&tx, keys, AuditAction::Updated, AuditObject::EnvFile(id))?;
        tx.commit()?;
        Ok(file)
    }

    /// Deletes an env file and its variables.
    pub fn delete(&mut self, id: EnvFileId, expected_rev: u32) -> Result<()> {
        let (tx, keys) = self.vault.write()?;
        let file = load(&tx, keys, id)?;
        check_rev(expected_rev, file.rev)?;
        delete(&tx, keys, file)?;
        tx.commit()?;
        Ok(())
    }
}

struct Sealed {
    id: EnvFileId,
    project_id: ProjectId,
    payload: Vec<u8>,
    rev: u32,
    updated_at: i64,
    deleted: i64,
}

impl Sealed {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            project_id: row.get(1)?,
            payload: row.get(2)?,
            rev: row.get(3)?,
            updated_at: row.get(4)?,
            deleted: row.get(5)?,
        })
    }

    fn aad(&self) -> Aad {
        Aad::new(TABLE, self.id.as_bytes(), self.rev.into())
            .bytes(self.project_id.as_bytes())
            .int(self.updated_at)
            .int(self.deleted)
    }

    fn open(self, keys: &Keys) -> Result<(EnvFile, bool)> {
        let data = keys.open(TABLE, &self.aad(), &self.payload, |[path, environment]| {
            Ok(EnvFileData {
                path: codec::text(path)?.to_owned(),
                environment: codec::text(environment)?.to_owned(),
            })
        })?;
        let file = EnvFile {
            id: self.id,
            project_id: self.project_id,
            rev: self.rev,
            updated_at: self.updated_at,
            data,
        };
        Ok((file, self.deleted != 0))
    }
}

pub(super) fn load(conn: &Connection, keys: &Keys, id: EnvFileId) -> Result<EnvFile> {
    let sealed = conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM env_file WHERE id = ?1"),
            [id],
            Sealed::from_row,
        )
        .optional()?
        .ok_or(Error::NotFound)?;
    match sealed.open(keys)? {
        (file, false) => Ok(file),
        (_, true) => Err(Error::NotFound),
    }
}

/// Marks every env file of a project as deleted.
pub(super) fn delete_all(tx: &Transaction<'_>, keys: &Keys, project_id: ProjectId) -> Result<()> {
    for file in list(tx, keys, project_id)? {
        delete(tx, keys, file)?;
    }
    Ok(())
}

fn list(conn: &Connection, keys: &Keys, project_id: ProjectId) -> Result<Vec<EnvFile>> {
    let mut statement = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM env_file WHERE project_id = ?1 ORDER BY rowid"
    ))?;
    let rows = statement.query_map([project_id], Sealed::from_row)?;
    let mut files = Vec::new();
    for row in rows {
        let (file, deleted) = row?.open(keys)?;
        if !deleted {
            files.push(file);
        }
    }
    Ok(files)
}

fn delete(tx: &Transaction<'_>, keys: &Keys, mut file: EnvFile) -> Result<()> {
    variable::delete_all(tx, keys, file.id)?;
    file.rev += 1;
    file.updated_at = now_ms();
    save(tx, keys, &file, true)?;
    audit::record(
        tx,
        keys,
        AuditAction::Deleted,
        AuditObject::EnvFile(file.id),
    )
}

fn save(tx: &Transaction<'_>, keys: &Keys, file: &EnvFile, deleted: bool) -> Result<()> {
    let mut row = Sealed {
        id: file.id,
        project_id: file.project_id,
        payload: Vec::new(),
        rev: file.rev,
        updated_at: file.updated_at,
        deleted: deleted.into(),
    };
    row.payload = keys.seal(
        &row.aad(),
        [
            Some(file.data.path.as_bytes()),
            Some(file.data.environment.as_bytes()),
        ],
    )?;
    tx.execute(
        "INSERT INTO env_file (id, project_id, payload, rev, updated_at, deleted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (id) DO UPDATE SET
             payload = excluded.payload,
             rev = excluded.rev,
             updated_at = excluded.updated_at,
             deleted = excluded.deleted",
        params![
            row.id,
            row.project_id,
            row.payload,
            row.rev,
            row.updated_at,
            row.deleted
        ],
    )?;
    Ok(())
}
