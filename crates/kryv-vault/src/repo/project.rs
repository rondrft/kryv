use kryv_crypto::{Aad, IndexField};
use rusqlite::{Connection, OptionalExtension, Row, params};

use super::audit::{self, AuditAction, AuditObject};
use super::{check_rev, env_file};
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
    /// with it. What had been deleted earlier stays deleted.
    pub fn restore(&mut self, id: ProjectId, expected_rev: u32) -> Result<Project> {
        let (tx, keys) = self.vault.write()?;
        let (mut project, deletion) = load_any(&tx, keys, id)?;
        let deletion = deletion.ok_or(Error::NotFound)?;
        check_rev(expected_rev, project.rev)?;
        project.rev += 1;
        project.updated_at = now_ms();
        save(&tx, keys, &project, None)?;
        env_file::restore_all(&tx, keys, id, deletion)?;
        audit::record(&tx, keys, AuditAction::Restored, AuditObject::Project(id))?;
        tx.commit()?;
        Ok(project)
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
        let (data, deletion) = keys.open(
            TABLE,
            &self.aad(),
            &self.payload,
            |[name, remote, root_commit, notes, deletion, delivery]| {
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
                Ok((data, codec::deletion(self.deleted, deletion)?))
            },
        )?;
        let project = Project {
            id: self.id,
            rev: self.rev,
            updated_at: self.updated_at,
            data,
        };
        Ok((project, deletion))
    }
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

pub(super) fn load(conn: &Connection, keys: &Keys, id: ProjectId) -> Result<Project> {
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
