use std::fmt;

use kryv_crypto::Aad;
use rusqlite::{Connection, OptionalExtension, Row, params};
use zeroize::Zeroizing;

use super::audit::{self, AuditAction, AuditObject};
use super::{Contents, check_rev, project, variable};
use crate::codec;
use crate::id::DeletionId;
use crate::seal::{Keys, now_ms};
use crate::{EnvFileId, Error, ProjectId, Result, Vault};

const TABLE: &str = "env_file";
const COLUMNS: &str = "id, project_id, payload, rev, updated_at, deleted";

/// Encrypted contents of an env file.
#[derive(Clone, PartialEq, Eq)]
pub struct EnvFileData {
    /// Path relative to the project folder, such as `.env.local`.
    pub path: String,
    /// Kind of environment, such as `local` or `production`.
    pub environment: String,
    /// The file without its values: comments, order and quoting. Erased from memory when dropped,
    /// because a commented-out line can hold a value.
    pub layout: Option<Zeroizing<String>>,
}

/// Leaves out the layout, because a commented-out line can hold a value.
impl fmt::Debug for EnvFileData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EnvFileData")
            .field("path", &self.path)
            .field("environment", &self.environment)
            .finish_non_exhaustive()
    }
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
        save(&tx, keys, &file, None)?;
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
        save(&tx, keys, &file, None)?;
        audit::record(&tx, keys, AuditAction::Updated, AuditObject::EnvFile(id))?;
        tx.commit()?;
        Ok(file)
    }

    /// Deletes an env file and its variables.
    pub fn delete(&mut self, id: EnvFileId, expected_rev: u32) -> Result<()> {
        let (tx, keys) = self.vault.write()?;
        let file = load(&tx, keys, id)?;
        check_rev(expected_rev, file.rev)?;
        delete(&tx, keys, file, DeletionId::generate()?)?;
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

    fn open(self, keys: &Keys) -> Result<(EnvFile, Option<DeletionId>)> {
        let (data, deletion) = keys.open(TABLE, &self.aad(), &self.payload, |fields| {
            read(self.deleted, fields)
        })?;
        let file = EnvFile {
            id: self.id,
            project_id: self.project_id,
            rev: self.rev,
            updated_at: self.updated_at,
            data,
        };
        Ok((file, deletion))
    }
}

fn read(
    deleted: i64,
    [path, environment, layout, deletion]: [Option<&[u8]>; 4],
) -> Result<(EnvFileData, Option<DeletionId>), codec::Malformed> {
    let data = EnvFileData {
        path: codec::text(path)?.to_owned(),
        environment: codec::text(environment)?.to_owned(),
        layout: codec::optional_text(layout)?.map(Zeroizing::new),
    };
    Ok((data, codec::deletion(deleted, deletion)?))
}

/// Returns an env file as another device needs it, with its local revision.
pub(crate) fn contents(
    conn: &Connection,
    keys: &Keys,
    id: EnvFileId,
) -> Result<Option<(u32, Contents)>> {
    let row = conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM env_file WHERE id = ?1"),
            [id],
            Sealed::from_row,
        )
        .optional()?;
    row.map(|row| {
        let contents = Contents {
            parent: Some(*row.project_id.as_bytes()),
            updated_at: row.updated_at,
            is_deleted: row.deleted != 0,
            body: keys.open_raw(TABLE, &row.aad(), &row.payload)?,
        };
        Ok((row.rev, contents))
    })
    .transpose()
}

/// Reads what another device sent.
pub(crate) fn decode(contents: &Contents) -> Result<EnvFileData, codec::Malformed> {
    Ok(read(contents.is_deleted.into(), codec::decode(&contents.body)?)?.0)
}

/// Stores an env file as another device sent it.
pub(crate) fn put(
    tx: &Connection,
    keys: &Keys,
    id: EnvFileId,
    rev: u32,
    contents: &Contents,
) -> Result<()> {
    let malformed = || Error::Integrity { table: TABLE };
    let fields = codec::decode(&contents.body).map_err(|_| malformed())?;
    let (data, deletion) = read(contents.is_deleted.into(), fields).map_err(|_| malformed())?;
    let file = EnvFile {
        id,
        project_id: ProjectId::from_bytes(contents.parent.ok_or_else(malformed)?),
        rev,
        updated_at: contents.updated_at,
        data,
    };
    save(tx, keys, &file, deletion)
}

/// Brings back one deleted env file with the variables that were deleted along with it. Returns its
/// project and the variables whose last value is not here, which stay deleted.
pub(crate) fn revive(
    tx: &Connection,
    keys: &Keys,
    id: EnvFileId,
) -> Result<(ProjectId, Vec<String>)> {
    let (file, deletion) = load_any(tx, keys, id)?;
    let deletion = deletion.ok_or(Error::NotFound)?;
    let project = file.project_id;
    Ok((project, restore(tx, keys, file, deletion, true)?))
}

fn load_any(
    conn: &Connection,
    keys: &Keys,
    id: EnvFileId,
) -> Result<(EnvFile, Option<DeletionId>)> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM env_file WHERE id = ?1"),
        [id],
        Sealed::from_row,
    )
    .optional()?
    .ok_or(Error::NotFound)?
    .open(keys)
}

pub(crate) fn load(conn: &Connection, keys: &Keys, id: EnvFileId) -> Result<EnvFile> {
    match load_any(conn, keys, id)? {
        (file, None) => Ok(file),
        (_, Some(_)) => Err(Error::NotFound),
    }
}

/// Marks every env file of a project as deleted.
pub(super) fn delete_all(
    tx: &Connection,
    keys: &Keys,
    project_id: ProjectId,
    deletion: DeletionId,
) -> Result<()> {
    for file in list(tx, keys, project_id)? {
        delete(tx, keys, file, deletion)?;
    }
    Ok(())
}

/// Brings back the env files of a project that were deleted by `deletion`.
pub(super) fn restore_all(
    tx: &Connection,
    keys: &Keys,
    project_id: ProjectId,
    deletion: DeletionId,
    only_sure: bool,
) -> Result<Vec<String>> {
    let mut unsure = Vec::new();
    for (file, deleted_by) in list_any(tx, keys, project_id)? {
        if deleted_by == Some(deletion) {
            unsure.extend(restore(tx, keys, file, deletion, only_sure)?);
        }
    }
    Ok(unsure)
}

fn restore(
    tx: &Connection,
    keys: &Keys,
    mut file: EnvFile,
    deletion: DeletionId,
    only_sure: bool,
) -> Result<Vec<String>> {
    file.rev += 1;
    file.updated_at = now_ms();
    save(tx, keys, &file, None)?;
    let unsure = variable::restore_all(tx, keys, file.id, deletion, only_sure)?;
    audit::record(
        tx,
        keys,
        AuditAction::Restored,
        AuditObject::EnvFile(file.id),
    )?;
    Ok(unsure)
}

/// Decrypts every env file, deleted ones included.
pub(super) fn verify(conn: &Connection, keys: &Keys) -> Result<()> {
    let mut statement = conn.prepare(&format!("SELECT {COLUMNS} FROM env_file"))?;
    for row in statement.query_map([], Sealed::from_row)? {
        row?.open(keys)?;
    }
    Ok(())
}

pub(super) fn rekey(tx: &Connection, old: &Keys, next: &Keys) -> Result<()> {
    super::reseal(tx, old, next, TABLE, COLUMNS, |row| {
        Ok(Sealed::from_row(row)?.aad())
    })
}

pub(crate) fn list(conn: &Connection, keys: &Keys, project_id: ProjectId) -> Result<Vec<EnvFile>> {
    Ok(list_any(conn, keys, project_id)?
        .into_iter()
        .filter_map(|(file, deletion)| deletion.is_none().then_some(file))
        .collect())
}

fn list_any(
    conn: &Connection,
    keys: &Keys,
    project_id: ProjectId,
) -> Result<Vec<(EnvFile, Option<DeletionId>)>> {
    let mut statement = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM env_file WHERE project_id = ?1 ORDER BY rowid"
    ))?;
    let rows = statement.query_map([project_id], Sealed::from_row)?;
    rows.map(|row| row?.open(keys)).collect()
}

pub(crate) fn delete(
    tx: &Connection,
    keys: &Keys,
    mut file: EnvFile,
    deletion: DeletionId,
) -> Result<()> {
    variable::delete_all(tx, keys, file.id, deletion)?;
    file.rev += 1;
    file.updated_at = now_ms();
    save(tx, keys, &file, Some(deletion))?;
    audit::record(
        tx,
        keys,
        AuditAction::Deleted,
        AuditObject::EnvFile(file.id),
    )
}

fn save(tx: &Connection, keys: &Keys, file: &EnvFile, deletion: Option<DeletionId>) -> Result<()> {
    let mut row = Sealed {
        id: file.id,
        project_id: file.project_id,
        payload: Vec::new(),
        rev: file.rev,
        updated_at: file.updated_at,
        deleted: deletion.is_some().into(),
    };
    row.payload = keys.seal(
        &row.aad(),
        [
            Some(file.data.path.as_bytes()),
            Some(file.data.environment.as_bytes()),
            file.data.layout.as_ref().map(|layout| layout.as_bytes()),
            deletion.as_ref().map(|id| id.as_bytes().as_slice()),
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
