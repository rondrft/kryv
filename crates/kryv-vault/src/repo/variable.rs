use kryv_crypto::Aad;
use rusqlite::{Connection, OptionalExtension, Row, params};
use secrecy::{ExposeSecret, SecretString};

use super::audit::{self, AuditAction, AuditObject};
use super::{check_rev, env_file};
use crate::codec::{self, Malformed};
use crate::id::DeletionId;
use crate::seal::{Keys, now_ms};
use crate::{EnvFileId, Error, Result, VariableId, Vault, VersionId};

const TABLE: &str = "variable";
const COLUMNS: &str = "id, env_file_id, payload, rev, updated_at, deleted";
const VERSION_TABLE: &str = "variable_version";

/// Encrypted contents of a variable.
#[derive(Debug, Clone)]
pub struct VariableData {
    /// Name, such as `DB_PASSWORD`.
    pub key: String,
    /// Current value.
    pub value: SecretString,
    /// What the variable is for.
    pub description: Option<String>,
    /// Whether the value should be masked when shown.
    pub is_secret: bool,
}

/// A stored variable.
#[derive(Debug, Clone)]
pub struct Variable {
    /// Stable id.
    pub id: VariableId,
    /// Env file it belongs to.
    pub env_file_id: EnvFileId,
    /// Revision, incremented on every change.
    pub rev: u32,
    /// Last change, in Unix milliseconds.
    pub updated_at: i64,
    /// Decrypted contents.
    pub data: VariableData,
}

/// A deleted variable. Its last value is the newest entry of its history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedVariable {
    /// Stable id.
    pub id: VariableId,
    /// Revision to pass when restoring.
    pub rev: u32,
    /// Deletion time, in Unix milliseconds.
    pub deleted_at: i64,
    /// Name.
    pub key: String,
}

/// A previous value of a variable.
#[derive(Debug, Clone)]
pub struct VariableVersion {
    /// Stable id.
    pub id: VersionId,
    /// When the value stopped being current, in Unix milliseconds.
    pub changed_at: i64,
    /// The previous value.
    pub value: SecretString,
}

/// Access to variables.
#[derive(Debug)]
pub struct Variables<'a> {
    pub(crate) vault: &'a mut Vault,
}

impl Variables<'_> {
    /// Adds a variable to an env file.
    pub fn create(&mut self, env_file_id: EnvFileId, data: VariableData) -> Result<Variable> {
        let variable = Variable {
            id: VariableId::generate()?,
            env_file_id,
            rev: 1,
            updated_at: now_ms(),
            data,
        };
        let (tx, keys) = self.vault.write()?;
        env_file::load(&tx, keys, env_file_id)?;
        save(&tx, keys, &variable, None)?;
        audit::record(
            &tx,
            keys,
            AuditAction::Created,
            AuditObject::Variable(variable.id),
        )?;
        tx.commit()?;
        Ok(variable)
    }

    /// Returns a variable.
    pub fn get(&self, id: VariableId) -> Result<Variable> {
        let (conn, keys) = self.vault.read();
        load_live(conn, keys, id)
    }

    /// Returns the variables of an env file in creation order.
    pub fn list(&self, env_file_id: EnvFileId) -> Result<Vec<Variable>> {
        let (conn, keys) = self.vault.read();
        Ok(list(conn, keys, env_file_id)?
            .into_iter()
            .filter_map(|(variable, deleted)| deleted.is_none().then_some(variable))
            .collect())
    }

    /// Returns the deleted variables of an env file.
    pub fn list_deleted(&self, env_file_id: EnvFileId) -> Result<Vec<DeletedVariable>> {
        let (conn, keys) = self.vault.read();
        Ok(list(conn, keys, env_file_id)?
            .into_iter()
            .filter(|(_, deleted)| deleted.is_some())
            .map(|(variable, _)| DeletedVariable {
                id: variable.id,
                rev: variable.rev,
                deleted_at: variable.updated_at,
                key: variable.data.key,
            })
            .collect())
    }

    /// Replaces the contents of a variable that is still at `expected_rev`. If the value
    /// changes, the previous one is added to the history.
    pub fn update(
        &mut self,
        id: VariableId,
        expected_rev: u32,
        data: VariableData,
    ) -> Result<Variable> {
        let (tx, keys) = self.vault.write()?;
        let current = load_live(&tx, keys, id)?;
        check_rev(expected_rev, current.rev)?;
        let variable = replace(&tx, keys, current, data)?;
        audit::record(&tx, keys, AuditAction::Updated, AuditObject::Variable(id))?;
        tx.commit()?;
        Ok(variable)
    }

    /// Deletes a variable. Its value is erased from the record and kept only in the history.
    pub fn delete(&mut self, id: VariableId, expected_rev: u32) -> Result<()> {
        let (tx, keys) = self.vault.write()?;
        let variable = load_live(&tx, keys, id)?;
        check_rev(expected_rev, variable.rev)?;
        delete(&tx, keys, variable, DeletionId::generate()?)?;
        tx.commit()?;
        Ok(())
    }

    /// Returns the previous values of a variable, newest first. Works on deleted variables.
    pub fn history(&self, id: VariableId) -> Result<Vec<VariableVersion>> {
        let (conn, keys) = self.vault.read();
        load(conn, keys, id)?;
        history(conn, keys, id)
    }

    /// Makes a previous value current again, undeleting the variable if needed.
    pub fn restore(
        &mut self,
        id: VariableId,
        expected_rev: u32,
        version_id: VersionId,
    ) -> Result<Variable> {
        let (tx, keys) = self.vault.write()?;
        let (current, deleted) = load(&tx, keys, id)?;
        env_file::load(&tx, keys, current.env_file_id)?;
        check_rev(expected_rev, current.rev)?;
        let (payload, changed_at) = tx
            .query_row(
                "SELECT payload, changed_at FROM variable_version
                 WHERE id = ?1 AND variable_id = ?2",
                params![version_id, id],
                |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or(Error::NotFound)?;
        let data = VariableData {
            value: open_version(keys, version_id, id, changed_at, &payload)?.value,
            ..current.data.clone()
        };
        let variable = if deleted.is_some() {
            // The value was moved to the history on deletion; there is nothing to archive.
            let variable = next(current, data);
            save(&tx, keys, &variable, None)?;
            variable
        } else {
            replace(&tx, keys, current, data)?
        };
        audit::record(&tx, keys, AuditAction::Restored, AuditObject::Variable(id))?;
        tx.commit()?;
        Ok(variable)
    }
}

struct Sealed {
    id: VariableId,
    env_file_id: EnvFileId,
    payload: Vec<u8>,
    rev: u32,
    updated_at: i64,
    deleted: i64,
}

impl Sealed {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            env_file_id: row.get(1)?,
            payload: row.get(2)?,
            rev: row.get(3)?,
            updated_at: row.get(4)?,
            deleted: row.get(5)?,
        })
    }

    fn aad(&self) -> Aad {
        Aad::new(TABLE, self.id.as_bytes(), self.rev.into())
            .bytes(self.env_file_id.as_bytes())
            .int(self.updated_at)
            .int(self.deleted)
    }

    fn open(self, keys: &Keys) -> Result<(Variable, Option<DeletionId>)> {
        let (data, deletion) = keys.open(
            TABLE,
            &self.aad(),
            &self.payload,
            |[key, value, description, is_secret, deletion]| {
                let data = VariableData {
                    key: codec::text(key)?.to_owned(),
                    value: SecretString::from(codec::text(value)?),
                    description: codec::optional_text(description)?,
                    is_secret: match codec::byte(is_secret)? {
                        0 => false,
                        1 => true,
                        _ => return Err(Malformed),
                    },
                };
                Ok((data, codec::deletion(self.deleted, deletion)?))
            },
        )?;
        let variable = Variable {
            id: self.id,
            env_file_id: self.env_file_id,
            rev: self.rev,
            updated_at: self.updated_at,
            data,
        };
        Ok((variable, deletion))
    }
}

/// Marks every variable of an env file as deleted.
pub(super) fn delete_all(
    tx: &Connection,
    keys: &Keys,
    env_file_id: EnvFileId,
    deletion: DeletionId,
) -> Result<()> {
    for (variable, deleted) in list(tx, keys, env_file_id)? {
        if deleted.is_none() {
            delete(tx, keys, variable, deletion)?;
        }
    }
    Ok(())
}

/// Brings back the variables of an env file that were deleted by `deletion`.
pub(super) fn restore_all(
    tx: &Connection,
    keys: &Keys,
    env_file_id: EnvFileId,
    deletion: DeletionId,
) -> Result<()> {
    for (variable, deleted_by) in list(tx, keys, env_file_id)? {
        if deleted_by == Some(deletion) {
            let id = variable.id;
            // Deleting a variable always archives its value, so the newest entry is that value.
            let last = history(tx, keys, id)?.into_iter().next();
            let data = VariableData {
                value: last
                    .ok_or(Error::Integrity {
                        table: VERSION_TABLE,
                    })?
                    .value,
                ..variable.data.clone()
            };
            save(tx, keys, &next(variable, data), None)?;
            audit::record(tx, keys, AuditAction::Restored, AuditObject::Variable(id))?;
        }
    }
    Ok(())
}

/// Decrypts every variable and its history, deleted ones included.
pub(super) fn verify(conn: &Connection, keys: &Keys) -> Result<()> {
    let mut statement = conn.prepare(&format!("SELECT {COLUMNS} FROM variable"))?;
    for row in statement.query_map([], Sealed::from_row)? {
        let (variable, _) = row?.open(keys)?;
        history(conn, keys, variable.id)?;
    }
    Ok(())
}

fn load(conn: &Connection, keys: &Keys, id: VariableId) -> Result<(Variable, Option<DeletionId>)> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM variable WHERE id = ?1"),
        [id],
        Sealed::from_row,
    )
    .optional()?
    .ok_or(Error::NotFound)?
    .open(keys)
}

fn load_live(conn: &Connection, keys: &Keys, id: VariableId) -> Result<Variable> {
    match load(conn, keys, id)? {
        (variable, None) => Ok(variable),
        (_, Some(_)) => Err(Error::NotFound),
    }
}

fn list(
    conn: &Connection,
    keys: &Keys,
    env_file_id: EnvFileId,
) -> Result<Vec<(Variable, Option<DeletionId>)>> {
    let mut statement = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM variable WHERE env_file_id = ?1 ORDER BY rowid"
    ))?;
    let rows = statement.query_map([env_file_id], Sealed::from_row)?;
    rows.map(|row| row?.open(keys)).collect()
}

fn next(current: Variable, data: VariableData) -> Variable {
    Variable {
        rev: current.rev + 1,
        updated_at: now_ms(),
        data,
        ..current
    }
}

fn replace(
    tx: &Connection,
    keys: &Keys,
    current: Variable,
    data: VariableData,
) -> Result<Variable> {
    if current.data.value.expose_secret() != data.value.expose_secret() {
        archive(tx, keys, &current)?;
    }
    let variable = next(current, data);
    save(tx, keys, &variable, None)?;
    Ok(variable)
}

fn delete(tx: &Connection, keys: &Keys, variable: Variable, deletion: DeletionId) -> Result<()> {
    archive(tx, keys, &variable)?;
    let data = VariableData {
        value: SecretString::default(),
        ..variable.data.clone()
    };
    let tombstone = next(variable, data);
    save(tx, keys, &tombstone, Some(deletion))?;
    audit::record(
        tx,
        keys,
        AuditAction::Deleted,
        AuditObject::Variable(tombstone.id),
    )
}

fn save(
    tx: &Connection,
    keys: &Keys,
    variable: &Variable,
    deletion: Option<DeletionId>,
) -> Result<()> {
    let data = &variable.data;
    let mut row = Sealed {
        id: variable.id,
        env_file_id: variable.env_file_id,
        payload: Vec::new(),
        rev: variable.rev,
        updated_at: variable.updated_at,
        deleted: deletion.is_some().into(),
    };
    row.payload = keys.seal(
        &row.aad(),
        [
            Some(data.key.as_bytes()),
            Some(data.value.expose_secret().as_bytes()),
            data.description.as_deref().map(str::as_bytes),
            Some(&[data.is_secret.into()]),
            deletion.as_ref().map(|id| id.as_bytes().as_slice()),
        ],
    )?;
    tx.execute(
        "INSERT INTO variable (id, env_file_id, payload, rev, updated_at, deleted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (id) DO UPDATE SET
             payload = excluded.payload,
             rev = excluded.rev,
             updated_at = excluded.updated_at,
             deleted = excluded.deleted",
        params![
            row.id,
            row.env_file_id,
            row.payload,
            row.rev,
            row.updated_at,
            row.deleted
        ],
    )?;
    Ok(())
}

/// Adds the current value of a variable to its history.
fn archive(tx: &Connection, keys: &Keys, variable: &Variable) -> Result<()> {
    let id = VersionId::generate()?;
    let changed_at = now_ms();
    let payload = keys.seal(
        &version_aad(id, variable.id, changed_at),
        [Some(variable.data.value.expose_secret().as_bytes())],
    )?;
    tx.execute(
        "INSERT INTO variable_version (id, variable_id, payload, changed_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![id, variable.id, payload, changed_at],
    )?;
    Ok(())
}

// History entries are never modified, so their version is constant.
fn version_aad(id: VersionId, variable_id: VariableId, changed_at: i64) -> Aad {
    Aad::new(VERSION_TABLE, id.as_bytes(), 1)
        .bytes(variable_id.as_bytes())
        .int(changed_at)
}

fn open_version(
    keys: &Keys,
    id: VersionId,
    variable_id: VariableId,
    changed_at: i64,
    payload: &[u8],
) -> Result<VariableVersion> {
    let aad = version_aad(id, variable_id, changed_at);
    let value = keys.open(VERSION_TABLE, &aad, payload, |[value]| {
        codec::text(value).map(SecretString::from)
    })?;
    Ok(VariableVersion {
        id,
        changed_at,
        value,
    })
}

fn history(conn: &Connection, keys: &Keys, id: VariableId) -> Result<Vec<VariableVersion>> {
    let mut statement = conn.prepare(
        "SELECT id, payload, changed_at FROM variable_version
         WHERE variable_id = ?1 ORDER BY rowid DESC",
    )?;
    let rows = statement.query_map([id], |row| {
        Ok((row.get(0)?, row.get::<_, Vec<u8>>(1)?, row.get(2)?))
    })?;
    rows.map(|row| {
        let (version_id, payload, changed_at) = row?;
        open_version(keys, version_id, id, changed_at, &payload)
    })
    .collect()
}
