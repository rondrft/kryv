use kryv_crypto::{Aad, IndexField};
use rusqlite::{Connection, OptionalExtension, Row, params};

use super::audit::{self, AuditAction, AuditObject};
use super::{Contents, check_rev, env_file};
use crate::codec;
use crate::id::DeletionId;
use crate::seal::{Keys, now_ms};
use crate::{Error, ProjectId, Result, Vault};

const TABLE: &str = "project";
const COLUMNS: &str = "id, remote_idx, root_commit_idx, payload, rev, updated_at, deleted";

/// How the variables of a project reach its programs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Delivery {
    /// Env files in the project folder.
    #[default]
    Files,
    /// Only in memory, with `kryv run`.
    Run,
}

/// Encrypted contents of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectData {
    /// Display name.
    pub name: String,
    /// Git remote, already normalized (`github.com/acme/shop`). Lookups match it exactly.
    pub remote: Option<String>,
    /// Hash of the repository's first commit.
    pub root_commit: Option<String>,
    /// Free-form notes.
    pub notes: Option<String>,
    /// How its variables are used.
    pub delivery: Delivery,
}

/// A stored project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// Stable id.
    pub id: ProjectId,
    /// Revision, incremented on every change.
    pub rev: u32,
    /// Last change, in Unix milliseconds.
    pub updated_at: i64,
    /// Decrypted contents.
    pub data: ProjectData,
}

/// Access to projects.
#[derive(Debug)]
pub struct Projects<'a> {
    pub(crate) vault: &'a mut Vault,
}

impl Projects<'_> {
    /// Adds a project.
    pub fn create(&mut self, data: ProjectData) -> Result<Project> {
        let project = Project {
            id: ProjectId::generate()?,
            rev: 1,
            updated_at: now_ms(),
            data,
        };
        let (tx, keys) = self.vault.write()?;
        save(&tx, keys, &project, None)?;
        audit::record(
            &tx,
            keys,
            AuditAction::Created,
            AuditObject::Project(project.id),
        )?;
        tx.commit()?;
        Ok(project)
    }

    /// Returns a project.
    pub fn get(&self, id: ProjectId) -> Result<Project> {
        let (conn, keys) = self.vault.read();
        load(conn, keys, id)
    }

    /// Returns all projects in creation order.
    pub fn list(&self) -> Result<Vec<Project>> {
        self.select("1", [], false)
    }

    /// Returns the deleted projects, which can be restored.
    pub fn list_deleted(&self) -> Result<Vec<Project>> {
        self.select("deleted <> 0", [], true)
    }

    /// Returns the projects with this normalized remote.
    pub fn find_by_remote(&self, remote: &str) -> Result<Vec<Project>> {
        self.find("remote_idx = ?1", IndexField::Remote, remote)
    }

    /// Returns the projects with this first commit. Forks share it.
    pub fn find_by_root_commit(&self, hash: &str) -> Result<Vec<Project>> {
        self.find("root_commit_idx = ?1", IndexField::RootCommit, hash)
    }

    /// Replaces the contents of a project that is still at `expected_rev`.
    pub fn update(
        &mut self,
        id: ProjectId,
        expected_rev: u32,
        data: ProjectData,
    ) -> Result<Project> {
        let (tx, keys) = self.vault.write()?;
        let current = load(&tx, keys, id)?;
        check_rev(expected_rev, current.rev)?;
        let project = Project {
            id,
            rev: current.rev + 1,
            updated_at: now_ms(),
            data,
        };
        save(&tx, keys, &project, None)?;
        audit::record(&tx, keys, AuditAction::Updated, AuditObject::Project(id))?;
        tx.commit()?;
        Ok(project)
    }

    /// Deletes a project with its env files and variables, and forgets its locations.
    pub fn delete(&mut self, id: ProjectId, expected_rev: u32) -> Result<()> {
        let (tx, keys) = self.vault.write()?;
        let mut project = load(&tx, keys, id)?;
        check_rev(expected_rev, project.rev)?;
        let deletion = DeletionId::generate()?;
        env_file::delete_all(&tx, keys, id, deletion)?;
        tx.execute("DELETE FROM project_location WHERE project_id = ?1", [id])?;
        project.rev += 1;
        project.updated_at = now_ms();
        save(&tx, keys, &project, Some(deletion))?;
        audit::record(&tx, keys, AuditAction::Deleted, AuditObject::Project(id))?;
        tx.commit()?;
        Ok(())
    }

    /// Brings back a deleted project with the env files and variables that were deleted along
    /// with it. What had been deleted earlier stays deleted. Also returns the names of the variables
    /// whose last value is missing, because a server had forgotten it, and that got an older one or
    /// stay deleted.
    pub fn restore(&mut self, id: ProjectId, expected_rev: u32) -> Result<(Project, Vec<String>)> {
        let (tx, keys) = self.vault.write()?;
        let (project, deletion) = load_any(&tx, keys, id)?;
        if deletion.is_none() {
            return Err(Error::NotFound);
        }
        check_rev(expected_rev, project.rev)?;
        let restored = revive(&tx, keys, id, false)?;
        tx.commit()?;
        Ok(restored)
    }

    fn find(&self, filter: &str, field: IndexField, value: &str) -> Result<Vec<Project>> {
        let (_, keys) = self.vault.read();
        let index = keys.index.blind_index(field, value.as_bytes());
        self.select(filter, [index], false)
    }

    fn select(
        &self,
        filter: &str,
        params: impl rusqlite::Params,
        deleted: bool,
    ) -> Result<Vec<Project>> {
        let (conn, keys) = self.vault.read();
        let mut statement = conn.prepare(&format!(
            "SELECT {COLUMNS} FROM project WHERE {filter} ORDER BY rowid"
        ))?;
        let rows = statement.query_map(params, Sealed::from_row)?;
        let mut projects = Vec::new();
        for row in rows {
            let (project, deletion) = row?.open(keys)?;
            if deletion.is_some() == deleted {
                projects.push(project);
            }
        }
        Ok(projects)
    }
}

/// A row as stored. Deleted rows are filtered only after decryption, because the flag cannot be
/// trusted until it has been authenticated.
struct Sealed {
    id: ProjectId,
    remote_idx: Option<Vec<u8>>,
    root_commit_idx: Option<Vec<u8>>,
    payload: Vec<u8>,
    rev: u32,
    updated_at: i64,
    deleted: i64,
}

impl Sealed {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            remote_idx: row.get(1)?,
            root_commit_idx: row.get(2)?,
            payload: row.get(3)?,
            rev: row.get(4)?,
            updated_at: row.get(5)?,
            deleted: row.get(6)?,
        })
    }

    fn aad(&self) -> Aad {
        Aad::new(TABLE, self.id.as_bytes(), self.rev.into())
            .optional(self.remote_idx.as_deref())
            .optional(self.root_commit_idx.as_deref())
            .int(self.updated_at)
            .int(self.deleted)
    }

    fn open(self, keys: &Keys) -> Result<(Project, Option<DeletionId>)> {
        let (data, deletion) = keys.open(TABLE, &self.aad(), &self.payload, |fields| {
            read(self.deleted, fields)
        })?;
        let project = Project {
            id: self.id,
            rev: self.rev,
            updated_at: self.updated_at,
            data,
        };
        Ok((project, deletion))
    }
}

fn read(
    deleted: i64,
    [name, remote, root_commit, notes, deletion, delivery]: [Option<&[u8]>; 6],
) -> Result<(ProjectData, Option<DeletionId>), codec::Malformed> {
    let data = ProjectData {
        name: codec::text(name)?.to_owned(),
        remote: codec::optional_text(remote)?,
        root_commit: codec::optional_text(root_commit)?,
        notes: codec::optional_text(notes)?,
        delivery: match delivery {
            None => Delivery::Files,
            Some([1]) => Delivery::Run,
            Some(_) => return Err(codec::Malformed),
        },
    };
    Ok((data, codec::deletion(deleted, deletion)?))
}

/// Returns a project as another device needs it, with its local revision.
pub(crate) fn contents(
    conn: &Connection,
    keys: &Keys,
    id: ProjectId,
) -> Result<Option<(u32, Contents)>> {
    let row = conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM project WHERE id = ?1"),
            [id],
            Sealed::from_row,
        )
        .optional()?;
    row.map(|row| {
        let contents = Contents {
            parent: None,
            updated_at: row.updated_at,
            is_deleted: row.deleted != 0,
            body: keys.open_raw(TABLE, &row.aad(), &row.payload)?,
        };
        Ok((row.rev, contents))
    })
    .transpose()
}

/// Reads what another device sent.
pub(crate) fn decode(contents: &Contents) -> Result<ProjectData, codec::Malformed> {
    Ok(read(contents.is_deleted.into(), codec::decode(&contents.body)?)?.0)
}

/// Stores a project as another device sent it.
pub(crate) fn put(
    tx: &Connection,
    keys: &Keys,
    id: ProjectId,
    rev: u32,
    contents: &Contents,
) -> Result<()> {
    let malformed = |_| Error::Integrity { table: TABLE };
    let fields = codec::decode(&contents.body).map_err(malformed)?;
    let (data, deletion) = read(contents.is_deleted.into(), fields).map_err(malformed)?;
    let project = Project {
        id,
        rev,
        updated_at: contents.updated_at,
        data,
    };
    save(tx, keys, &project, deletion)?;
    if deletion.is_some() {
        tx.execute("DELETE FROM project_location WHERE project_id = ?1", [id])?;
    }
    Ok(())
}

/// Changes a project, as part of a larger operation.
pub(crate) fn replace(
    tx: &Connection,
    keys: &Keys,
    id: ProjectId,
    data: ProjectData,
) -> Result<()> {
    let current = load(tx, keys, id)?;
    let project = Project {
        id,
        rev: current.rev + 1,
        updated_at: now_ms(),
        data,
    };
    save(tx, keys, &project, None)
}

/// Brings back a deleted project with everything that was deleted along with it.
pub(crate) fn revive(
    tx: &Connection,
    keys: &Keys,
    id: ProjectId,
    only_sure: bool,
) -> Result<(Project, Vec<String>)> {
    let (mut project, deletion) = load_any(tx, keys, id)?;
    let deletion = deletion.ok_or(Error::NotFound)?;
    project.rev += 1;
    project.updated_at = now_ms();
    save(tx, keys, &project, None)?;
    let unsure = env_file::restore_all(tx, keys, id, deletion, only_sure)?;
    audit::record(tx, keys, AuditAction::Restored, AuditObject::Project(id))?;
    Ok((project, unsure))
}

fn load_any(
    conn: &Connection,
    keys: &Keys,
    id: ProjectId,
) -> Result<(Project, Option<DeletionId>)> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM project WHERE id = ?1"),
        [id],
        Sealed::from_row,
    )
    .optional()?
    .ok_or(Error::NotFound)?
    .open(keys)
}

/// Decrypts every project, deleted ones included.
pub(super) fn verify(conn: &Connection, keys: &Keys) -> Result<()> {
    let mut statement = conn.prepare(&format!("SELECT {COLUMNS} FROM project"))?;
    for row in statement.query_map([], Sealed::from_row)? {
        row?.open(keys)?;
    }
    Ok(())
}

/// The indexes depend on the key too, so each project is stored again whole.
pub(super) fn rekey(tx: &Connection, old: &Keys, next: &Keys) -> Result<()> {
    let mut statement = tx.prepare(&format!("SELECT {COLUMNS} FROM project"))?;
    let rows = statement.query_map([], Sealed::from_row)?;
    for row in rows.collect::<rusqlite::Result<Vec<_>>>()? {
        let (project, deletion) = row.open(old)?;
        save(tx, next, &project, deletion)?;
    }
    Ok(())
}

pub(crate) fn load(conn: &Connection, keys: &Keys, id: ProjectId) -> Result<Project> {
    match load_any(conn, keys, id)? {
        (project, None) => Ok(project),
        (_, Some(_)) => Err(Error::NotFound),
    }
}

fn save(
    tx: &Connection,
    keys: &Keys,
    project: &Project,
    deletion: Option<DeletionId>,
) -> Result<()> {
    let data = &project.data;
    let index = |field, value: &Option<String>| {
        let value = value.as_ref()?;
        Some(keys.index.blind_index(field, value.as_bytes()).to_vec())
    };
    let mut row = Sealed {
        id: project.id,
        remote_idx: index(IndexField::Remote, &data.remote),
        root_commit_idx: index(IndexField::RootCommit, &data.root_commit),
        payload: Vec::new(),
        rev: project.rev,
        updated_at: project.updated_at,
        deleted: deletion.is_some().into(),
    };
    row.payload = keys.seal(
        &row.aad(),
        [
            Some(data.name.as_bytes()),
            data.remote.as_deref().map(str::as_bytes),
            data.root_commit.as_deref().map(str::as_bytes),
            data.notes.as_deref().map(str::as_bytes),
            deletion.as_ref().map(|id| id.as_bytes().as_slice()),
            match data.delivery {
                Delivery::Files => None,
                Delivery::Run => Some(&[1]),
            },
        ],
    )?;
    tx.execute(
        "INSERT INTO project (id, remote_idx, root_commit_idx, payload, rev, updated_at, deleted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (id) DO UPDATE SET
             remote_idx = excluded.remote_idx,
             root_commit_idx = excluded.root_commit_idx,
             payload = excluded.payload,
             rev = excluded.rev,
             updated_at = excluded.updated_at,
             deleted = excluded.deleted",
        params![
            row.id,
            row.remote_idx,
            row.root_commit_idx,
            row.payload,
            row.rev,
            row.updated_at,
            row.deleted
        ],
    )?;
    Ok(())
}
