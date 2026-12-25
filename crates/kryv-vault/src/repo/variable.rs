use kryv_crypto::Aad;
use rusqlite::{Connection, OptionalExtension, Row, params};
use secrecy::{ExposeSecret, SecretString};

use super::audit::{self, AuditAction, AuditObject};
use super::{Contents, check_rev, env_file};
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
        live(conn, keys, env_file_id)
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
        let (data, deletion) = keys.open(TABLE, &self.aad(), &self.payload, |fields| {
            read(self.deleted, fields)
        })?;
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

fn read(
    deleted: i64,
    [key, value, description, is_secret, deletion]: [Option<&[u8]>; 5],
) -> Result<(VariableData, Option<DeletionId>), Malformed> {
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
    Ok((data, codec::deletion(deleted, deletion)?))
}

/// Reads what another device sent, or what was kept of this one.
pub(crate) fn decode(contents: &Contents) -> Result<VariableData, Malformed> {
    Ok(read(contents.is_deleted.into(), codec::decode(&contents.body)?)?.0)
}

/// Returns a variable as another device needs it, with its local revision.
pub(crate) fn contents(
    conn: &Connection,
    keys: &Keys,
    id: VariableId,
) -> Result<Option<(u32, Contents)>> {
    let row = conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM variable WHERE id = ?1"),
            [id],
            Sealed::from_row,
        )
        .optional()?;
    row.map(|row| {
        let contents = Contents {
            parent: Some(*row.env_file_id.as_bytes()),
            updated_at: row.updated_at,
            is_deleted: row.deleted != 0,
            body: keys.open_raw(TABLE, &row.aad(), &row.payload)?,
        };
        Ok((row.rev, contents))
    })
    .transpose()
}

/// Stores a variable as another device sent it. Its previous value is not added to the history,
/// because the other device sends that too.
pub(crate) fn put(
    tx: &Connection,
    keys: &Keys,
    id: VariableId,
    rev: u32,
    contents: &Contents,
) -> Result<()> {
    let malformed = || Error::Integrity { table: TABLE };
    let fields = codec::decode(&contents.body).map_err(|_| malformed())?;
    let (data, deletion) = read(contents.is_deleted.into(), fields).map_err(|_| malformed())?;
    let variable = Variable {
        id,
        env_file_id: EnvFileId::from_bytes(contents.parent.ok_or_else(malformed)?),
        rev,
        updated_at: contents.updated_at,
        data,
    };
    save(tx, keys, &variable, deletion)
}

/// Returns a previous value as another device needs it. It never changes, so it has no revision.
pub(crate) fn version_contents(
    conn: &Connection,
    keys: &Keys,
    id: VersionId,
) -> Result<Option<Contents>> {
    let row = conn
        .query_row(
            "SELECT variable_id, payload, changed_at FROM variable_version WHERE id = ?1",
            [id],
            |row| {
                Ok((
                    row.get::<_, VariableId>(0)?,
                    row.get::<_, Vec<u8>>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            },
        )
        .optional()?;
    row.map(|(variable_id, payload, changed_at)| {
        let aad = version_aad(id, variable_id, changed_at);
        Ok(Contents {
            parent: Some(*variable_id.as_bytes()),
            updated_at: changed_at,
            is_deleted: false,
            body: keys.open_raw(VERSION_TABLE, &aad, &payload)?,
        })
    })
    .transpose()
}

/// Stores a previous value as another device sent it.
pub(crate) fn put_version(
    tx: &Connection,
    keys: &Keys,
    id: VersionId,
    contents: &Contents,
) -> Result<()> {
    let malformed = || Error::Integrity {
        table: VERSION_TABLE,
    };
    let variable_id = VariableId::from_bytes(contents.parent.ok_or_else(malformed)?);
    let [value] = codec::decode(&contents.body).map_err(|_| malformed())?;
    codec::text(value).map_err(|_| malformed())?;
    let aad = version_aad(id, variable_id, contents.updated_at);
    let payload = keys.seal(&aad, [value])?;
    tx.execute(
        "INSERT INTO variable_version (id, variable_id, payload, changed_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![id, variable_id, payload, contents.updated_at],
    )?;
    Ok(())
}

/// Adds a variable that came from another file.
pub(crate) fn insert(
    tx: &Connection,
    keys: &Keys,
    env_file_id: EnvFileId,
    data: VariableData,
) -> Result<()> {
    let variable = Variable {
        id: VariableId::generate()?,
        env_file_id,
        rev: 1,
        updated_at: now_ms(),
        data,
    };
    save(tx, keys, &variable, None)
}

/// Marks a variable as deleted, on its own.
pub(crate) fn delete_one(tx: &Connection, keys: &Keys, variable: Variable) -> Result<()> {
    delete(tx, keys, variable, DeletionId::generate()?)
}

/// The variables of a file that are not deleted.
pub(crate) fn live(
    conn: &Connection,
    keys: &Keys,
    env_file_id: EnvFileId,
) -> Result<Vec<Variable>> {
    Ok(list(conn, keys, env_file_id)?
        .into_iter()
        .filter_map(|(variable, deleted)| deleted.is_none().then_some(variable))
        .collect())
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

/// Brings back the variables of an env file that were deleted by `deletion`. The value that one had
/// can be missing, if a server had already forgotten it. Then an older one takes its place and the
/// name is returned, or, with `only_sure`, the variable stays deleted.
pub(super) fn restore_all(
    tx: &Connection,
    keys: &Keys,
    env_file_id: EnvFileId,
    deletion: DeletionId,
    only_sure: bool,
) -> Result<Vec<String>> {
    let mut unsure = Vec::new();
    for (variable, deleted_by) in list(tx, keys, env_file_id)? {
        if deleted_by == Some(deletion) {
            let id = variable.id;
            let mut history = history(tx, keys, id)?;
            // Deleting a variable archives its value with that same time. Another entry can be newer, if
            // two devices deleted it, or almost as new, if the server hides the right one.
            let deleted = history
                .iter()
                .position(|it| it.changed_at == variable.updated_at);
            let is_sure = deleted.is_some();
            let last = (!history.is_empty()).then(|| history.swap_remove(deleted.unwrap_or(0)));
            if !is_sure {
                unsure.push(variable.data.key.clone());
                if only_sure {
                    continue;
                }
            }
            let Some(last) = last else { continue };
            let data = VariableData {
                value: last.value,
                ..variable.data.clone()
            };
            save(tx, keys, &next(variable, data), None)?;
            audit::record(tx, keys, AuditAction::Restored, AuditObject::Variable(id))?;
        }
    }
    Ok(unsure)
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

pub(super) fn rekey(tx: &Connection, old: &Keys, next: &Keys) -> Result<()> {
    super::reseal(tx, old, next, TABLE, COLUMNS, |row| {
        Ok(Sealed::from_row(row)?.aad())
    })?;
    let columns = "id, variable_id, changed_at";
    super::reseal(tx, old, next, VERSION_TABLE, columns, |row| {
        Ok(version_aad(row.get(0)?, row.get(1)?, row.get(2)?))
    })
}

pub(crate) fn load(
    conn: &Connection,
    keys: &Keys,
    id: VariableId,
) -> Result<(Variable, Option<DeletionId>)> {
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
    let changed_at = archive(tx, keys, &variable)?;
    let data = VariableData {
        value: SecretString::default(),
        ..variable.data.clone()
    };
    let mut tombstone = next(variable, data);
    // What tells that the newest entry of the history is the value that was deleted.
    tombstone.updated_at = changed_at;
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
fn archive(tx: &Connection, keys: &Keys, variable: &Variable) -> Result<i64> {
    archive_value(tx, keys, variable.id, &variable.data.value)
}

/// Adds a value to the history of a variable, as its newest one. The clock of another device may be
/// ahead, and restoring a deleted variable depends on which value is the last.
pub(crate) fn archive_value(
    tx: &Connection,
    keys: &Keys,
    variable_id: VariableId,
    value: &SecretString,
) -> Result<i64> {
    let last = newest(tx, variable_id)?;
    let changed_at = now_ms().max(last.map_or(i64::MIN, |last| last.saturating_add(1)));
    archive_at(tx, keys, variable_id, value, changed_at)?;
    Ok(changed_at)
}

/// A value of this device that another one replaced.
pub(crate) struct Replaced {
    current: Variable,
    newest: Option<i64>,
}

/// Remembers the value of a variable that is about to be replaced with what another device sent.
pub(crate) fn before_replacing(
    tx: &Connection,
    keys: &Keys,
    id: VariableId,
) -> Result<Option<Replaced>> {
    let (current, deleted) = load(tx, keys, id)?;
    let newest = newest(tx, id)?;
    Ok(deleted.is_none().then_some(Replaced { current, newest }))
}

/// Keeps that value in the history, unless the other device sent it too. A server can say that it
/// forgot it, and that must not be a way to lose it.
pub(crate) fn keep_replaced(tx: &Connection, keys: &Keys, replaced: &Replaced) -> Result<()> {
    let Replaced { current, newest } = replaced;
    let value = current.data.value.expose_secret();
    let is_current = load(tx, keys, current.id)?.0.data.value.expose_secret() == value;
    let is_kept = |it: &VariableVersion| {
        it.changed_at >= current.updated_at && it.value.expose_secret() == value
    };
    if is_current || history(tx, keys, current.id)?.iter().any(is_kept) {
        return Ok(());
    }
    // Before whatever arrived now, which is newer.
    let after = newest.map_or(i64::MIN, |newest| newest.saturating_add(1));
    let changed_at = current.updated_at.max(after);
    archive_at(tx, keys, current.id, &current.data.value, changed_at)
}

fn newest(tx: &Connection, id: VariableId) -> Result<Option<i64>> {
    Ok(tx.query_row(
        "SELECT max(changed_at) FROM variable_version WHERE variable_id = ?1",
        [id],
        |row| row.get(0),
    )?)
}

fn archive_at(
    tx: &Connection,
    keys: &Keys,
    variable_id: VariableId,
    value: &SecretString,
    changed_at: i64,
) -> Result<()> {
    let id = VersionId::generate()?;
    let payload = keys.seal(
        &version_aad(id, variable_id, changed_at),
        [Some(value.expose_secret().as_bytes())],
    )?;
    tx.execute(
        "INSERT INTO variable_version (id, variable_id, payload, changed_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![id, variable_id, payload, changed_at],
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
         WHERE variable_id = ?1 ORDER BY changed_at DESC, rowid DESC",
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
