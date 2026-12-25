use kryv_crypto::Aad;
use rusqlite::{Connection, params};

use crate::codec::{self, Malformed};
use crate::seal::{Keys, now_ms};
use crate::{EnvFileId, ProjectId, Result, VariableId, Vault};

const TABLE: &str = "audit_event";

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AuditAction {
    /// The object was created.
    Created,
    /// The object was changed.
    Updated,
    /// The object was deleted.
    Deleted,
    /// A previous value was restored.
    Restored,
    /// The master password was replaced.
    PasswordChanged,
    /// The vault key was replaced, with the recovery key.
    KeyChanged,
}

/// What it happened to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AuditObject {
    /// The vault itself.
    Vault,
    /// A project.
    Project(ProjectId),
    /// An env file.
    EnvFile(EnvFileId),
    /// A variable.
    Variable(VariableId),
}

/// An entry of the audit log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEvent {
    /// Position in the log.
    pub id: i64,
    /// When it happened, in Unix milliseconds.
    pub at: i64,
    /// What happened.
    pub action: AuditAction,
    /// What it happened to.
    pub object: AuditObject,
}

/// Access to the audit log. The vault writes to it on its own.
#[derive(Debug)]
pub struct Audit<'a> {
    pub(crate) vault: &'a mut Vault,
}

impl Audit<'_> {
    /// Returns up to `limit` events, newest first.
    pub fn recent(&self, limit: u32) -> Result<Vec<AuditEvent>> {
        let (conn, keys) = self.vault.read();
        let mut statement =
            conn.prepare("SELECT id, at, payload FROM audit_event ORDER BY id DESC LIMIT ?1")?;
        let rows = statement.query_map([limit], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get::<_, Vec<u8>>(2)?))
        })?;
        rows.map(|row| {
            let (id, at, payload) = row?;
            let (action, object) = keys.open(TABLE, &aad(id, at), &payload, read)?;
            Ok(AuditEvent {
                id,
                at,
                action,
                object,
            })
        })
        .collect()
    }
}

pub(crate) fn record(
    tx: &Connection,
    keys: &Keys,
    action: AuditAction,
    object: AuditObject,
) -> Result<()> {
    // The id is part of the associated data, so it has to be known before inserting.
    let id: i64 = tx.query_row(
        "SELECT COALESCE(MAX(id), 0) + 1 FROM audit_event",
        [],
        |row| row.get(0),
    )?;
    let at = now_ms();
    let action = [match action {
        AuditAction::Created => 1,
        AuditAction::Updated => 2,
        AuditAction::Deleted => 3,
        AuditAction::Restored => 4,
        AuditAction::PasswordChanged => 5,
        AuditAction::KeyChanged => 6,
    }];
    let (kind, object_id) = match &object {
        AuditObject::Vault => ([1], None),
        AuditObject::Project(id) => ([2], Some(id.as_bytes().as_slice())),
        AuditObject::EnvFile(id) => ([3], Some(id.as_bytes().as_slice())),
        AuditObject::Variable(id) => ([4], Some(id.as_bytes().as_slice())),
    };
    let payload = keys.seal(&aad(id, at), [Some(&action), Some(&kind), object_id])?;
    tx.execute(
        "INSERT INTO audit_event (id, at, payload) VALUES (?1, ?2, ?3)",
        params![id, at, payload],
    )?;
    Ok(())
}

pub(super) fn rekey(tx: &Connection, old: &Keys, next: &Keys) -> Result<()> {
    super::reseal(tx, old, next, TABLE, "id, at", |row| {
        Ok(aad(row.get(0)?, row.get(1)?))
    })
}

fn aad(id: i64, at: i64) -> Aad {
    Aad::new(TABLE, &id.to_le_bytes(), 1).int(at)
}

fn read([action, kind, id]: [Option<&[u8]>; 3]) -> Result<(AuditAction, AuditObject), Malformed> {
    let action = match codec::byte(action)? {
        1 => AuditAction::Created,
        2 => AuditAction::Updated,
        3 => AuditAction::Deleted,
        4 => AuditAction::Restored,
        5 => AuditAction::PasswordChanged,
        6 => AuditAction::KeyChanged,
        _ => return Err(Malformed),
    };
    let id = id
        .map(|id| <[u8; 16]>::try_from(id).map_err(|_| Malformed))
        .transpose()?;
    let object = match (codec::byte(kind)?, id) {
        (1, None) => AuditObject::Vault,
        (2, Some(id)) => AuditObject::Project(ProjectId::from_bytes(id)),
        (3, Some(id)) => AuditObject::EnvFile(EnvFileId::from_bytes(id)),
        (4, Some(id)) => AuditObject::Variable(VariableId::from_bytes(id)),
        _ => return Err(Malformed),
    };
    Ok((action, object))
}
