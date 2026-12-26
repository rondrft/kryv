//! What synchronization needs from the vault: what to send, already encrypted, and what to do with
//! what other devices sent. Nothing here uses the network, and nothing here trusts what comes from
//! it.
//!
//! The server accepts a group of changes only on top of the last one, and each group has a link that
//! names the previous one and the hash of every record. The links are authenticated with a key that
//! the server does not have. So it can stop serving, but not invent, change, reorder or skip.

use std::collections::{HashMap, HashSet};

use kryv_crypto::{Aad, KdfParams, SecretKey, ServerKeys, SyncKeys, VaultKey, WrappedKey, sha256};
use rusqlite::{Connection, OptionalExtension, params};
use secrecy::{ExposeSecret, SecretString};
use zeroize::Zeroizing;

use crate::codec::{self, Malformed};
use crate::link::{Entry, Flags, Link, MAX_ENTRIES};
use crate::repo::{self, Contents, env_file, project, variable};
use crate::rotation;
use crate::seal::{Keys, now_ms};
use crate::{
    Delivery, EnvFile, EnvFileId, Error, ProjectData, ProjectId, Result, Variable, VariableData,
    VariableId, Vault, VersionId,
};

const ACCOUNT_TABLE: &str = "sync_account";
const STATE_TABLE: &str = "sync_state";
const CONFLICT_TABLE: &str = "sync_conflict";
const SENDING_TABLE: &str = "sync_sending";
const RECORD: &str = "sync_record";

// They share a byte of the stored account.
const IS_KEY_UNSAVED: u8 = 1;
const IS_PASSWORD_ELSEWHERE: u8 = 2;
const IS_KEY_CHANGED: u8 = 4;
const IS_ROTATION_DUE: u8 = 8;

/// Contents are padded to a multiple of this, so that the size says little about a value.
const BLOCK: usize = 256;
/// The largest encrypted record that a server accepts.
const MAX_RECORD: usize = 256 * 1024;
/// Encrypted bytes in one group, well under what a server accepts once written as text.
const MAX_BATCH: usize = 2 * 1024 * 1024;

/// Why what a server says cannot be true. Synchronization stops, and the vault stays as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Distrust {
    /// Something that no device of the user wrote.
    #[error("it returned something that none of your devices wrote")]
    Forged,
    /// It has less than what this device had already seen.
    #[error("it returned an older state than the one that this device had already seen")]
    Rollback,
    /// It has a different history than the one that this device had seen.
    #[error("its history is not the one that this device had already seen")]
    Fork,
    /// A record that has to be there is not.
    #[error("it left out something that one of your devices sent")]
    Missing,
}

/// The account of this vault, and how far this device has synchronized with it.
#[derive(Debug, Clone)]
pub struct Account {
    /// Origin of the server.
    pub server: String,
    /// The account.
    pub id: [u8; 16],
    /// Name of the user in the provider, only to show it.
    pub login: String,
    /// Absent after signing out. The rest stays, to continue from there.
    pub session: Option<Session>,
    /// Secret Key of the copy of the vault key in the server, if it has one.
    pub secret_key: Option<SecretString>,
    /// Version of that copy that this device knows. Zero if there is none yet.
    pub keys_version: u64,
    /// Whether the user has a new Secret Key without having said that it is saved. If this program
    /// ends before showing it, nobody has it.
    pub is_key_unsaved: bool,
    /// Whether another device changed the copy of the server first, so the password of this vault, and a
    /// Secret Key that was new here, may not open it.
    pub is_password_elsewhere: bool,
    /// How many vault keys the account has had, counting the one of this vault.
    pub generation: u64,
    /// Whether another device changed the vault key. Until this one receives the new one, which needs the
    /// password of the account and its new Secret Key, it cannot synchronize.
    pub is_key_changed: bool,
    /// Whether a device was removed and still has the current vault key.
    pub is_rotation_due: bool,
    /// A new copy that has not reached the server yet, or that this device does not know whether it
    /// did.
    pub pending_keys: Option<PendingKeys>,
    /// Number of the last link that this device has.
    pub seq: u64,
    /// Hash of that link.
    pub head: [u8; 32],
    /// When the last synchronization ended, in Unix milliseconds.
    pub last_sync: Option<i64>,
    /// When the last change was sent, and by which device.
    pub last_change: Option<(i64, [u8; 16])>,
    /// Projects that the user keeps only in this computer.
    pub excluded: Vec<ProjectId>,
    /// What the server said that the plan includes.
    pub limits: Option<Limits>,
}

/// A copy of the vault key that is on its way to the server.
#[derive(Debug, Clone)]
pub struct PendingKeys {
    /// The copy, wrapped.
    pub contents: Vec<u8>,
    /// The Secret Key that it needs, if any. It is the one of the account once the server has it.
    pub secret_key: Option<SecretString>,
    /// Hashes of the copies with the same Secret Key that this one replaced before knowing whether
    /// they had arrived. If the server has one of them, nobody else changed anything.
    pub replaced: Vec<[u8; 32]>,
}

impl Account {
    /// The Secret Key that the user needs from now on, even if the server does not know yet.
    pub fn next_secret_key(&self) -> Option<&SecretString> {
        match &self.pending_keys {
            Some(pending) => pending.secret_key.as_ref(),
            None => self.secret_key.as_ref(),
        }
    }
}

/// What a device needs to talk to the server.
#[derive(Clone)]
pub struct Session {
    /// Id that the server gave to this device.
    pub device: [u8; 16],
    /// Private key of this device, which only this computer can read.
    pub protected_key: Vec<u8>,
    /// Token for the requests.
    pub access: SecretString,
    /// When it stops working, in Unix milliseconds.
    pub access_until: i64,
    /// Token to renew the other one.
    pub refresh: SecretString,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session").finish_non_exhaustive()
    }
}

/// Limits of a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// Name of the plan.
    pub plan: String,
    /// Projects that the server keeps.
    pub projects: u32,
    /// Devices that can synchronize.
    pub devices: u32,
    /// Days that the server keeps previous values.
    pub history_days: u32,
}

/// A link as the server returns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawLink {
    /// Its number.
    pub seq: u64,
    /// Its contents.
    pub link: Vec<u8>,
    /// Its authentication code.
    pub code: [u8; 32],
}

/// A record as the server returns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawRecord {
    /// The id that the server knows.
    pub id: [u8; 16],
    /// Its revision.
    pub rev: u64,
    /// Its encrypted contents.
    pub payload: Vec<u8>,
}

/// Part of what the server has after a link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// The next links, in order.
    pub links: Vec<RawLink>,
    /// Records whose last change is in those links.
    pub records: Vec<RawRecord>,
    /// Number of the last link that there is.
    pub seq: u64,
    /// Hash of the last link that there is.
    pub head: [u8; 32],
    /// Whether another page follows.
    pub more: bool,
}

/// What has been received and checked, but not stored yet.
#[derive(Debug)]
pub struct Incoming {
    pub(crate) sync: SyncKeys,
    pub(crate) account: [u8; 16],
    start: [u8; 32],
    first: u64,
    seq: u64,
    head: [u8; 32],
    /// Hashes of every link that was received.
    pub(crate) heads: HashSet<[u8; 32]>,
    pub(crate) entries: HashMap<[u8; 16], Entry>,
    records: HashMap<[u8; 16], Vec<u8>>,
    last_change: Option<(i64, [u8; 16])>,
}

impl Incoming {
    /// Everything that a server has under a key.
    pub(crate) fn from_nothing(key: &VaultKey, account: [u8; 16]) -> Result<Self> {
        Ok(Self {
            sync: key.sync_keys()?,
            account,
            start: [0; 32],
            first: 0,
            seq: 0,
            head: [0; 32],
            heads: HashSet::new(),
            entries: HashMap::new(),
            records: HashMap::new(),
            last_change: None,
        })
    }

    /// Number of the last link that was received, which the next page has to follow.
    pub fn seq(&self) -> u64 {
        self.seq
    }
}

/// What a vault had about its account.
#[derive(Debug)]
pub struct PreviousSync {
    account: Option<Account>,
    states: Vec<State>,
    sending: Vec<Sent>,
    rotation: Option<Vec<u8>>,
}

/// What a synchronization changed here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Received {
    /// Records that were added or changed.
    pub changed: usize,
    /// Variables that both this device and another one had changed.
    pub conflicts: usize,
    /// Names, paths or settings that both had changed, where the ones of this device were replaced.
    pub replaced: usize,
    /// Variables that stay deleted although what they were in came back, because nobody can tell which
    /// was their last value. With the name of their project.
    pub not_restored: Vec<String>,
}

/// A group of changes, ready to send.
#[derive(Debug)]
pub struct Batch {
    /// Hash of the link that this one follows.
    pub previous: [u8; 32],
    /// The link.
    pub link: Vec<u8>,
    /// Its authentication code.
    pub code: [u8; 32],
    /// The records.
    pub records: Vec<OutRecord>,
    pub(crate) seq: u64,
    pub(crate) change: (i64, [u8; 16]),
    pub(crate) sent: Vec<State>,
}

/// An encrypted record, with what the server needs to know about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutRecord {
    /// The id that the server knows.
    pub id: [u8; 16],
    /// The id of its project that the server knows.
    pub project: [u8; 16],
    /// Revision that it replaces.
    pub base: u64,
    /// Whether it was deleted.
    pub is_deleted: bool,
    /// Whether it is a previous value.
    pub is_history: bool,
    /// Its encrypted contents, or nothing to remove them from the server.
    pub payload: Option<Vec<u8>>,
}

/// How a project is with respect to the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectSync {
    /// The server has everything.
    Synced,
    /// The server has it, but not the last changes.
    Pending,
    /// It has never been sent.
    New,
    /// The user keeps it only in this computer.
    Excluded,
}

/// What there is to synchronize.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overview {
    /// How each project is, in creation order. Deleted ones are not here.
    pub projects: Vec<(ProjectId, ProjectSync)>,
    /// Changes that the server does not have, without counting new projects.
    pub pending: usize,
    /// Projects and names of variables that are too large to send.
    pub too_large: Vec<(ProjectId, String)>,
}

/// A variable that this device and another one changed at the same time.
#[derive(Debug, Clone)]
pub struct SyncConflict {
    /// The variable as the other device left it, which is the one in use.
    pub theirs: Variable,
    /// What this device had.
    pub mine: VariableData,
    /// When it was found, in Unix milliseconds.
    pub found_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub(crate) enum Kind {
    Project = 1,
    EnvFile = 2,
    Variable = 3,
    Version = 4,
}

impl Kind {
    fn from_byte(byte: u8) -> Option<Self> {
        [Self::Project, Self::EnvFile, Self::Variable, Self::Version]
            .into_iter()
            .find(|kind| *kind as u8 == byte)
    }
}

/// What the server has of a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct State {
    pub(crate) kind: Kind,
    pub(crate) id: [u8; 16],
    pub(crate) project: ProjectId,
    /// Revision in the server.
    pub(crate) server_rev: u64,
    /// Local revision that the server has, or zero if it has no contents.
    pub(crate) synced_rev: u32,
}

pub(crate) type States = HashMap<(Kind, [u8; 16]), State>;

/// A record that another device sent, decrypted.
struct Remote {
    kind: Kind,
    id: [u8; 16],
    project: ProjectId,
    server_rev: u64,
    /// What it was under the previous vault key, if it has not changed since then.
    previous: Option<Previous>,
    contents: Contents,
}

/// Which revision a record had before the vault key changed, and under which key. The server counts the
/// changes of key, so its word is not enough to know which one that was.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Previous {
    pub(crate) key: [u8; 16],
    pub(crate) rev: u64,
}

/// What the server had of this vault under the previous vault key.
#[derive(Default)]
pub(crate) struct Seen {
    key: [u8; 16],
    states: States,
}

impl Seen {
    /// Reads it before the key changes. What was sent without an answer does not count, because another device
    /// can have taken that revision.
    pub(crate) fn load(conn: &Connection, keys: &Keys) -> Result<Self> {
        Ok(Self {
            key: keys.vault.sync_keys()?.name(),
            states: load_states(conn, keys)?,
        })
    }

    /// The state of this vault that a record comes from, if nobody else changed it in the meantime.
    fn origin(&self, remote: &Remote) -> Option<State> {
        let previous = remote.previous.filter(|it| it.key == self.key)?;
        let state = self.states.get(&(remote.kind, remote.id))?;
        (state.server_rev == previous.rev).then_some(*state)
    }
}

/// A record of this vault and its revision.
pub(crate) struct Local {
    pub(crate) kind: Kind,
    pub(crate) id: [u8; 16],
    pub(crate) project: ProjectId,
    pub(crate) rev: u32,
}

// The account.

impl Vault {
    /// Returns the account of this vault, if it has ever had one.
    pub fn sync_account(&self) -> Result<Option<Account>> {
        let (conn, keys) = self.read();
        load_account(conn, keys)
    }

    /// Links this vault to an account, from the beginning. Returns what there was about the previous
    /// one, for [`restore_sync`](Self::restore_sync).
    pub fn set_sync_account(&mut self, account: &Account) -> Result<PreviousSync> {
        let (tx, keys) = self.write()?;
        let previous = PreviousSync {
            account: load_account(&tx, keys)?,
            states: load_states(&tx, keys)?.into_values().collect(),
            sending: load_sending(&tx, keys)?,
            rotation: rotation::load_sealed(&tx)?,
        };
        tx.execute("DELETE FROM sync_rotation", [])?;
        tx.execute("DELETE FROM sync_state", [])?;
        tx.execute("DELETE FROM sync_sending", [])?;
        save_account(&tx, keys, account)?;
        tx.commit()?;
        Ok(previous)
    }

    /// Goes back to what there was before linking this vault to an account.
    pub fn restore_sync(&mut self, previous: PreviousSync) -> Result<()> {
        let (tx, keys) = self.write()?;
        for table in [STATE_TABLE, SENDING_TABLE, ACCOUNT_TABLE] {
            tx.execute(&format!("DELETE FROM {table}"), [])?;
        }
        if let Some(account) = &previous.account {
            save_account(&tx, keys, account)?;
            for state in &previous.states {
                save_state(&tx, keys, state)?;
            }
            save_sending(&tx, keys, &previous.sending)?;
            if let Some(sealed) = &previous.rotation {
                rotation::save_sealed(&tx, sealed)?;
            }
        }
        tx.commit()
    }

    /// Changes the account. Whatever another program changed in the meantime is kept.
    pub fn update_sync_account(&mut self, change: impl FnOnce(&mut Account)) -> Result<Account> {
        let (tx, keys) = self.write()?;
        let mut account = require_account(&tx, keys)?;
        change(&mut account);
        save_account(&tx, keys, &account)?;
        tx.commit()?;
        Ok(account)
    }

    /// Forgets the account and everything about it. The projects stay.
    pub fn forget_sync(&mut self) -> Result<()> {
        let (tx, _) = self.write()?;
        tx.execute("DELETE FROM sync_state", [])?;
        tx.execute("DELETE FROM sync_sending", [])?;
        tx.execute("DELETE FROM sync_account", [])?;
        tx.execute("DELETE FROM sync_rotation", [])?;
        tx.commit()
    }

    /// Wraps the vault key for a server.
    pub fn server_keys(
        &self,
        password: &SecretString,
        secret_key: Option<&SecretKey>,
        account: &[u8; 16],
    ) -> Result<ServerKeys> {
        let (conn, keys) = self.read();
        let params = KdfParams::calibrate(crate::vault::UNLOCK_TARGET)?;
        wrap_for_server(conn, keys, password, secret_key, params, account)
    }

    /// Whether the copy of a server seems to be of this vault, without opening it. The server could
    /// lie, so this only decides what to ask.
    pub fn is_probably_in(&self, keys: &ServerKeys) -> Result<bool> {
        let by_recovery = by_recovery(self.read().0)?;
        Ok(keys.by_recovery().to_bytes() == by_recovery)
    }

    /// Whether the copy of a server is of the key of this vault.
    pub fn has_key(&self, key: &VaultKey) -> bool {
        self.read().1.vault.is_same(key)
    }
}

fn wrap_for_server(
    conn: &Connection,
    keys: &Keys,
    password: &SecretString,
    secret_key: Option<&SecretKey>,
    params: KdfParams,
    account: &[u8; 16],
) -> Result<ServerKeys> {
    let by_recovery = by_recovery(conn)?;
    Ok(ServerKeys::wrap(
        &keys.vault,
        password,
        secret_key,
        params,
        WrappedKey::from_bytes(&by_recovery)?,
        account,
    )?)
}

fn by_recovery(conn: &Connection) -> Result<Vec<u8>> {
    let sql = "SELECT recovery_wrapped_vk FROM vault_header WHERE id = 1";
    Ok(conn.query_row(sql, [], |row| row.get(0))?)
}

/// Prepares the copy of the server for a new password, in the transaction that changes it.
pub(crate) fn change_password(
    tx: &Connection,
    keys: &Keys,
    password: &SecretString,
    params: &KdfParams,
) -> Result<()> {
    let Some(mut account) = load_account(tx, keys)? else {
        return Ok(());
    };
    let text = account.next_secret_key().cloned();
    let secret_key = text
        .as_ref()
        .map(|key| SecretKey::parse(key.expose_secret()))
        .transpose()?;
    let params = params.with_new_salt()?;
    let wrapped = wrap_for_server(tx, keys, password, secret_key.as_ref(), params, &account.id)?;
    let mut replaced = Vec::new();
    if let Some(pending) = account.pending_keys.take() {
        replaced = pending.replaced;
        replaced.push(sha256(&[&pending.contents]));
    }
    account.pending_keys = Some(PendingKeys {
        contents: wrapped.to_bytes(),
        secret_key: text,
        replaced,
    });
    save_account(tx, keys, &account)
}

fn account_aad() -> Aad {
    Aad::new(ACCOUNT_TABLE, &[1], 1)
}

pub(crate) fn require_account(conn: &Connection, keys: &Keys) -> Result<Account> {
    load_account(conn, keys)?.ok_or(Error::NotSynchronized)
}

pub(crate) fn load_account(conn: &Connection, keys: &Keys) -> Result<Option<Account>> {
    let payload: Option<Vec<u8>> = conn
        .query_row("SELECT payload FROM sync_account WHERE id = 1", [], |row| {
            row.get(0)
        })
        .optional()?;
    payload
        .map(|payload| keys.open(ACCOUNT_TABLE, &account_aad(), &payload, read_account))
        .transpose()
}

pub(crate) fn save_account(tx: &Connection, keys: &Keys, account: &Account) -> Result<()> {
    let session = account.session.as_ref();
    let access_until = session.map(|it| it.access_until.to_le_bytes());
    let keys_version = account.keys_version.to_le_bytes();
    let seq = account.seq.to_le_bytes();
    let last_sync = account.last_sync.map(i64::to_le_bytes);
    let last_change = account
        .last_change
        .map(|(at, device)| [at.to_le_bytes().as_slice(), &device].concat());
    let excluded: Vec<u8> = account
        .excluded
        .iter()
        .flat_map(|id| *id.as_bytes())
        .collect();
    let limits = account.limits.as_ref().map(|limits| {
        let numbers = [limits.projects, limits.devices, limits.history_days];
        let mut bytes = numbers.map(u32::to_le_bytes).concat();
        bytes.extend_from_slice(limits.plan.as_bytes());
        bytes
    });
    let pending = account.pending_keys.as_ref();
    let pending_secret_key = pending.and_then(|it| it.secret_key.as_ref());
    let replaced = pending.map(|it| it.replaced.concat());
    let flags = [
        (account.is_key_unsaved, IS_KEY_UNSAVED),
        (account.is_password_elsewhere, IS_PASSWORD_ELSEWHERE),
        (account.is_key_changed, IS_KEY_CHANGED),
        (account.is_rotation_due, IS_ROTATION_DUE),
    ];
    let flags = flags.iter().filter(|(is_set, _)| *is_set);
    let flags = flags.fold(0, |all, (_, flag)| all | flag);
    let generation = account.generation.to_le_bytes();
    let payload = keys.seal(
        &account_aad(),
        [
            Some(account.server.as_bytes()),
            Some(account.id.as_slice()),
            Some(account.login.as_bytes()),
            session.map(|it| it.device.as_slice()),
            session.map(|it| it.protected_key.as_slice()),
            session.map(|it| it.access.expose_secret().as_bytes()),
            access_until.as_ref().map(<[u8; 8]>::as_slice),
            session.map(|it| it.refresh.expose_secret().as_bytes()),
            account
                .secret_key
                .as_ref()
                .map(|key| key.expose_secret().as_bytes()),
            Some(&keys_version),
            pending.map(|it| it.contents.as_slice()),
            Some(&seq),
            Some(&account.head),
            last_sync.as_ref().map(<[u8; 8]>::as_slice),
            last_change.as_deref(),
            Some(&excluded),
            limits.as_deref(),
            pending_secret_key.map(|key| key.expose_secret().as_bytes()),
            replaced.as_deref(),
            Some(&[flags]),
            Some(&generation),
        ],
    )?;
    tx.execute(
        "INSERT INTO sync_account (id, payload) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET payload = excluded.payload",
        [payload],
    )?;
    Ok(())
}

fn read_account(fields: [Option<&[u8]>; 21]) -> Result<Account, Malformed> {
    let [
        server,
        id,
        login,
        device,
        protected_key,
        access,
        access_until,
        refresh,
        secret_key,
        keys_version,
        pending_keys,
        seq,
        head,
        last_sync,
        last_change,
        excluded,
        limits,
        pending_secret_key,
        replaced,
        flags,
        generation,
    ] = fields;
    let flags = codec::byte(flags)?;
    let secret = |key: Option<&[u8]>| {
        let key = key.map(|key| codec::text(Some(key)).map(SecretString::from));
        key.transpose()
    };
    let session = match device {
        None => None,
        Some(_) => Some(Session {
            device: array(device)?,
            protected_key: protected_key.ok_or(Malformed)?.to_vec(),
            access: SecretString::from(codec::text(access)?),
            access_until: i64::from_le_bytes(array(access_until)?),
            refresh: SecretString::from(codec::text(refresh)?),
        }),
    };
    let last_change = last_change
        .map(|bytes| {
            let (at, device) = bytes.split_at_checked(8).ok_or(Malformed)?;
            Ok((i64::from_le_bytes(array(Some(at))?), array(Some(device))?))
        })
        .transpose()?;
    let (excluded, rest) = excluded.ok_or(Malformed)?.as_chunks::<16>();
    if !rest.is_empty() {
        return Err(Malformed);
    }
    let limits = limits
        .map(|bytes| {
            let (numbers, plan) = bytes.split_at_checked(12).ok_or(Malformed)?;
            let number = |at: usize| Ok(u32::from_le_bytes(array(Some(&numbers[at..at + 4]))?));
            Ok(Limits {
                plan: codec::text(Some(plan))?.to_owned(),
                projects: number(0)?,
                devices: number(4)?,
                history_days: number(8)?,
            })
        })
        .transpose()?;
    Ok(Account {
        server: codec::text(server)?.to_owned(),
        id: array(id)?,
        login: codec::text(login)?.to_owned(),
        session,
        secret_key: secret(secret_key)?,
        keys_version: u64::from_le_bytes(array(keys_version)?),
        is_key_unsaved: flags & IS_KEY_UNSAVED != 0,
        is_password_elsewhere: flags & IS_PASSWORD_ELSEWHERE != 0,
        is_key_changed: flags & IS_KEY_CHANGED != 0,
        is_rotation_due: flags & IS_ROTATION_DUE != 0,
        // Earlier versions could not change it.
        generation: match generation {
            Some(generation) => u64::from_le_bytes(array(Some(generation))?),
            None => 1,
        },
        pending_keys: match pending_keys {
            Some(contents) => Some(PendingKeys {
                contents: contents.to_vec(),
                secret_key: secret(pending_secret_key)?,
                replaced: match replaced.ok_or(Malformed)?.as_chunks::<32>() {
                    (replaced, []) => replaced.to_vec(),
                    _ => return Err(Malformed),
                },
            }),
            None => None,
        },
        seq: u64::from_le_bytes(array(seq)?),
        head: array(head)?,
        last_sync: last_sync
            .map(|at| Ok(i64::from_le_bytes(array(Some(at))?)))
            .transpose()?,
        last_change,
        excluded: excluded
            .iter()
            .copied()
            .map(ProjectId::from_bytes)
            .collect(),
        limits,
    })
}

fn array<const N: usize>(field: Option<&[u8]>) -> Result<[u8; N], Malformed> {
    field.ok_or(Malformed)?.try_into().map_err(|_| Malformed)
}

// What the server has.

pub(crate) fn load_states(conn: &Connection, keys: &Keys) -> Result<States> {
    let mut statement = conn.prepare("SELECT kind, id, payload FROM sync_state")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, u8>(0)?,
            row.get::<_, [u8; 16]>(1)?,
            row.get::<_, Vec<u8>>(2)?,
        ))
    })?;
    let mut states = States::new();
    for row in rows {
        let (kind, id, payload) = row?;
        let kind = Kind::from_byte(kind).ok_or(Error::Integrity { table: STATE_TABLE })?;
        let aad = state_aad(kind, &id);
        let state = keys.open(STATE_TABLE, &aad, &payload, |[project, server, synced]| {
            Ok(State {
                kind,
                id,
                project: ProjectId::from_bytes(array(project)?),
                server_rev: u64::from_le_bytes(array(server)?),
                synced_rev: u32::from_le_bytes(array(synced)?),
            })
        })?;
        states.insert((kind, id), state);
    }
    Ok(states)
}

pub(crate) fn save_state(tx: &Connection, keys: &Keys, state: &State) -> Result<()> {
    let payload = keys.seal(
        &state_aad(state.kind, &state.id),
        [
            Some(state.project.as_bytes().as_slice()),
            Some(&state.server_rev.to_le_bytes()),
            Some(&state.synced_rev.to_le_bytes()),
        ],
    )?;
    tx.prepare(
        "INSERT INTO sync_state (kind, id, payload) VALUES (?1, ?2, ?3)
         ON CONFLICT (kind, id) DO UPDATE SET payload = excluded.payload",
    )?
    .execute(params![state.kind as u8, state.id, payload])?;
    Ok(())
}

fn state_aad(kind: Kind, id: &[u8; 16]) -> Aad {
    Aad::new(STATE_TABLE, id, 1).bytes(&[kind as u8])
}

/// Length of a state inside the group that is being sent.
pub(crate) const STATE: usize = 1 + 16 + 16 + 8 + 4;

fn sending_aad() -> Aad {
    Aad::new(SENDING_TABLE, &[1], 1)
}

/// A group that was sent: the hash of its link, and what the server has if it accepted it.
type Sent = ([u8; 32], Vec<State>);

/// Groups without an answer that are remembered. Normally there is one at most.
const MOST_SENT: usize = 16;

fn save_sending(tx: &Connection, keys: &Keys, groups: &[Sent]) -> Result<()> {
    let mut bytes = Vec::new();
    for (head, states) in groups {
        bytes.extend_from_slice(head);
        bytes.extend_from_slice(&(states.len() as u32).to_le_bytes());
        for state in states {
            write_state(&mut bytes, state);
        }
    }
    let payload = keys.seal(&sending_aad(), [Some(bytes.as_slice())])?;
    tx.execute(
        "INSERT INTO sync_sending (id, payload) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET payload = excluded.payload",
        [payload],
    )?;
    Ok(())
}

fn load_sending(conn: &Connection, keys: &Keys) -> Result<Vec<Sent>> {
    let payload: Option<Vec<u8>> = conn
        .query_row("SELECT payload FROM sync_sending WHERE id = 1", [], |row| {
            row.get(0)
        })
        .optional()?;
    let Some(payload) = payload else {
        return Ok(Vec::new());
    };
    keys.open(SENDING_TABLE, &sending_aad(), &payload, |[groups]| {
        let mut rest = groups.ok_or(Malformed)?;
        let mut groups = Vec::new();
        while !rest.is_empty() {
            let (start, after) = rest.split_at_checked(36).ok_or(Malformed)?;
            let count = u32::from_le_bytes(array(start.get(32..))?) as usize;
            let length = count.checked_mul(STATE).ok_or(Malformed)?;
            let (states, after) = after.split_at_checked(length).ok_or(Malformed)?;
            let states = states.as_chunks::<STATE>().0.iter().map(read_state);
            groups.push((array(start.get(..32))?, states.collect::<Result<_, _>>()?));
            rest = after;
        }
        Ok(groups)
    })
}

pub(crate) fn write_state(bytes: &mut Vec<u8>, state: &State) {
    bytes.push(state.kind as u8);
    bytes.extend_from_slice(&state.id);
    bytes.extend_from_slice(state.project.as_bytes());
    bytes.extend_from_slice(&state.server_rev.to_le_bytes());
    bytes.extend_from_slice(&state.synced_rev.to_le_bytes());
}

pub(crate) fn read_state(bytes: &[u8; STATE]) -> Result<State, Malformed> {
    Ok(State {
        kind: Kind::from_byte(bytes[0]).ok_or(Malformed)?,
        id: array(bytes.get(1..17))?,
        project: ProjectId::from_bytes(array(bytes.get(17..33))?),
        server_rev: u64::from_le_bytes(array(bytes.get(33..41))?),
        synced_rev: u32::from_le_bytes(array(bytes.get(41..45))?),
    })
}

// Sending.

impl Vault {
    /// Returns the next group of changes to send, or nothing if the server has everything. Leaves
    /// out the projects in `skip`.
    pub fn next_batch(&self, skip: &HashSet<ProjectId>) -> Result<Option<Batch>> {
        let (conn, keys) = self.read();
        let account = require_account(conn, keys)?;
        let session = account.session.as_ref().ok_or(Error::NotSynchronized)?;
        let states = load_states(conn, keys)?;
        let sync = keys.vault.sync_keys()?;
        let excluded: HashSet<ProjectId> = account.excluded.iter().copied().collect();

        let mut group = Group::new(&sync, &account.id);
        let mut purged: Vec<&State> = states
            .values()
            .filter(|state| excluded.contains(&state.project) && state.synced_rev > 0)
            .collect();
        // The project last, because the others need it if this ends halfway.
        purged.sort_by_key(|state| (std::cmp::Reverse(state.kind), state.id));
        for state in purged {
            if !group.remove(state) {
                break;
            }
        }
        let mut absent = HashSet::new();
        for local in changed(conn, &states)? {
            if excluded.contains(&local.project) || skip.contains(&local.project) {
                continue;
            }
            let Some((rev, contents)) = contents(conn, keys, local.kind, local.id)? else {
                continue;
            };
            let state = states.get(&(local.kind, local.id));
            let base = state.map_or(0, |state| state.server_rev);
            // Too large ones are in the overview, for the user to see. Nothing inside them can be
            // sent either, because the other devices would not know where to put it.
            let is_orphan = contents.parent.is_some_and(|id| absent.contains(&id));
            if is_orphan || !fits(&contents) {
                if state.is_none_or(|state| state.synced_rev == 0) {
                    absent.insert(local.id);
                }
                continue;
            }
            if !group.add(&Local { rev, ..local }, base, None, &contents)? {
                break;
            }
        }
        if group.records.is_empty() {
            return Ok(None);
        }
        let seq = account.seq + 1;
        let at = now_ms();
        let link = Link {
            account: account.id,
            seq,
            previous: account.head,
            device: session.device,
            at,
            entries: group.entries,
        }
        .to_bytes();
        Ok(Some(Batch {
            previous: account.head,
            code: sync.link_code(&link),
            link,
            records: group.records,
            seq,
            change: (at, session.device),
            sent: group.sent,
        }))
    }

    /// Remembers a group before sending it, to recognize it if the answer gets lost. The previous ones
    /// stay until the server shows a new link, because it can have accepted any of them.
    pub fn begin_sending(&mut self, batch: &Batch) -> Result<()> {
        let (tx, keys) = self.write()?;
        let mut groups = load_sending(&tx, keys)?;
        if groups.len() >= MOST_SENT {
            groups.remove(0);
        }
        groups.push((batch.head(), batch.sent.clone()));
        save_sending(&tx, keys, &groups)?;
        tx.commit()
    }

    /// Remembers that the server accepted a group. Whatever changed while it was being sent is sent
    /// the next time.
    pub fn confirm_batch(&mut self, batch: Batch) -> Result<()> {
        let (tx, keys) = self.write()?;
        let mut account = require_account(&tx, keys)?;
        if account.head != batch.previous || account.seq + 1 != batch.seq {
            // Another program received it in the meantime.
            return Ok(());
        }
        for state in &batch.sent {
            save_state(&tx, keys, state)?;
        }
        account.seq = batch.seq;
        account.head = batch.head();
        account.last_change = Some(batch.change);
        save_account(&tx, keys, &account)?;
        tx.execute("DELETE FROM sync_sending", [])?;
        tx.commit()
    }

    /// Returns what there is to send.
    pub fn sync_overview(&self) -> Result<Overview> {
        let (conn, keys) = self.read();
        let account = load_account(conn, keys)?;
        let excluded: HashSet<ProjectId> = account
            .iter()
            .flat_map(|account| account.excluded.iter().copied())
            .collect();
        let states = load_states(conn, keys)?;
        let changed = changed(conn, &states)?;
        let on_server = |id: ProjectId| {
            let state = states.get(&(Kind::Project, *id.as_bytes()));
            state.is_some_and(|state| state.synced_rev > 0)
        };
        let mut overview = Overview::default();
        let mut pending = HashSet::new();
        for local in &changed {
            if excluded.contains(&local.project) {
                continue;
            }
            pending.insert(local.project);
            overview.pending += usize::from(on_server(local.project));
            if let Some((_, contents)) = contents(conn, keys, local.kind, local.id)?
                && !fits(&contents)
            {
                let name = name(conn, keys, local.kind, &contents)?;
                overview.too_large.push((local.project, name));
            }
        }
        let mut statement =
            conn.prepare("SELECT id FROM project WHERE deleted = 0 ORDER BY rowid")?;
        for id in statement.query_map([], |row| row.get::<_, ProjectId>(0))? {
            let id = id?;
            let state = if excluded.contains(&id) {
                ProjectSync::Excluded
            } else if !on_server(id) {
                ProjectSync::New
            } else if pending.contains(&id) {
                ProjectSync::Pending
            } else {
                ProjectSync::Synced
            };
            overview.projects.push((id, state));
        }
        Ok(overview)
    }

    /// Chooses whether a project is synchronized. When it stops, its contents are removed from the
    /// server the next time, and every device keeps its own.
    pub fn set_project_synced(&mut self, id: ProjectId, is_synced: bool) -> Result<()> {
        let (tx, keys) = self.write()?;
        project::load(&tx, keys, id)?;
        let mut account = require_account(&tx, keys)?;
        account.excluded.retain(|other| *other != id);
        if !is_synced {
            account.excluded.push(id);
        }
        save_account(&tx, keys, &account)?;
        tx.commit()
    }
}

impl Batch {
    /// Hash of the link, which is the new end of the chain.
    pub fn head(&self) -> [u8; 32] {
        sha256(&[&self.link, &self.code])
    }

    /// Number of the link.
    pub fn seq(&self) -> u64 {
        self.seq
    }
}

/// Builds a group within its limits.
pub(crate) struct Group<'a> {
    sync: &'a SyncKeys,
    account: &'a [u8; 16],
    pub(crate) entries: Vec<Entry>,
    pub(crate) records: Vec<OutRecord>,
    pub(crate) sent: Vec<State>,
    size: usize,
}

impl<'a> Group<'a> {
    pub(crate) fn new(sync: &'a SyncKeys, account: &'a [u8; 16]) -> Self {
        Self {
            sync,
            account,
            entries: Vec::new(),
            records: Vec::new(),
            sent: Vec::new(),
            size: 0,
        }
    }

    fn public(&self, kind: Kind, id: &[u8; 16]) -> [u8; 16] {
        self.sync.public_id(kind as u8, id)
    }

    /// Adds a record. Returns whether there was room.
    pub(crate) fn add(
        &mut self,
        local: &Local,
        base: u64,
        previous: Option<Previous>,
        contents: &Contents,
    ) -> Result<bool> {
        let mut entry = Entry {
            id: self.public(local.kind, &local.id),
            project: self.public(Kind::Project, local.project.as_bytes()),
            rev: base + 1,
            flags: Flags {
                is_deleted: contents.is_deleted,
                is_history: local.kind == Kind::Version,
                is_purged: false,
            },
            hash: [0; 32],
        };
        let plain = pad(local, previous, contents)?;
        let payload = self
            .sync
            .records()
            .seal(&record_aad(self.account, &entry), &plain)?;
        if self.records.len() == MAX_ENTRIES || self.size + payload.len() > MAX_BATCH {
            return Ok(false);
        }
        entry.hash = sha256(&[&payload]);
        self.size += payload.len();
        self.push(entry, base, Some(payload));
        self.sent.push(State {
            kind: local.kind,
            id: local.id,
            project: local.project,
            server_rev: entry.rev,
            synced_rev: local.rev,
        });
        Ok(true)
    }

    /// Removes the contents of a record from the server. Returns whether there was room.
    fn remove(&mut self, state: &State) -> bool {
        if self.records.len() == MAX_ENTRIES {
            return false;
        }
        let entry = Entry {
            id: self.public(state.kind, &state.id),
            project: self.public(Kind::Project, state.project.as_bytes()),
            rev: state.server_rev + 1,
            flags: Flags {
                is_deleted: false,
                is_history: state.kind == Kind::Version,
                is_purged: true,
            },
            hash: [0; 32],
        };
        self.push(entry, state.server_rev, None);
        self.sent.push(State {
            server_rev: entry.rev,
            synced_rev: 0,
            ..*state
        });
        true
    }

    fn push(&mut self, entry: Entry, base: u64, payload: Option<Vec<u8>>) {
        self.records.push(OutRecord {
            id: entry.id,
            project: entry.project,
            base,
            is_deleted: entry.flags.is_deleted,
            is_history: entry.flags.is_history,
            payload,
        });
        self.entries.push(entry);
    }
}

fn record_aad(account: &[u8; 16], entry: &Entry) -> Aad {
    Aad::new(RECORD, &entry.id, entry.rev)
        .bytes(account)
        .bytes(&entry.project)
        .bytes(&[entry.flags.bits()])
}

/// Every record of the vault, parents first.
pub(crate) fn all(conn: &Connection) -> Result<Vec<Local>> {
    let mut found = Vec::new();
    for (kind, sql) in [
        (
            Kind::Project,
            "SELECT id, id, rev FROM project ORDER BY rowid",
        ),
        (
            Kind::EnvFile,
            "SELECT id, project_id, rev FROM env_file ORDER BY rowid",
        ),
        (
            Kind::Variable,
            "SELECT v.id, f.project_id, v.rev FROM variable v
             JOIN env_file f ON f.id = v.env_file_id ORDER BY v.rowid",
        ),
        (
            Kind::Version,
            "SELECT h.id, f.project_id, 1 FROM variable_version h
             JOIN variable v ON v.id = h.variable_id
             JOIN env_file f ON f.id = v.env_file_id ORDER BY h.rowid",
        ),
    ] {
        let mut statement = conn.prepare(sql)?;
        let rows = statement.query_map([], |row| {
            Ok(Local {
                kind,
                id: row.get(0)?,
                project: row.get(1)?,
                rev: row.get(2)?,
            })
        })?;
        for row in rows {
            found.push(row?);
        }
    }
    Ok(found)
}

/// The records that the server does not have as they are here, parents first.
fn changed(conn: &Connection, states: &States) -> Result<Vec<Local>> {
    let mut found = all(conn)?;
    found.retain(|local| match states.get(&(local.kind, local.id)) {
        // Previous values never change, and the server does not take back one that it forgot.
        Some(_) if local.kind == Kind::Version => false,
        Some(state) => state.synced_rev != local.rev,
        None => true,
    });
    // A project that was created and deleted without ever being sent concerns nobody else.
    let mut statement = conn.prepare("SELECT id FROM project WHERE deleted <> 0")?;
    let deleted = statement.query_map([], |row| row.get::<_, ProjectId>(0))?;
    let unknown: HashSet<ProjectId> = deleted
        .filter(|id| {
            let is_known = |id: &ProjectId| states.contains_key(&(Kind::Project, *id.as_bytes()));
            !id.as_ref().is_ok_and(is_known)
        })
        .collect::<rusqlite::Result<_>>()?;
    found.retain(|local| !unknown.contains(&local.project));
    Ok(found)
}

pub(crate) fn contents(
    conn: &Connection,
    keys: &Keys,
    kind: Kind,
    id: [u8; 16],
) -> Result<Option<(u32, Contents)>> {
    match kind {
        Kind::Project => project::contents(conn, keys, ProjectId::from_bytes(id)),
        Kind::EnvFile => env_file::contents(conn, keys, EnvFileId::from_bytes(id)),
        Kind::Variable => variable::contents(conn, keys, VariableId::from_bytes(id)),
        Kind::Version => {
            let contents = variable::version_contents(conn, keys, VersionId::from_bytes(id))?;
            Ok(contents.map(|contents| (1, contents)))
        }
    }
}

/// What the user calls a record.
fn name(conn: &Connection, keys: &Keys, kind: Kind, contents: &Contents) -> Result<String> {
    let table = RECORD;
    let malformed = |_| Error::Integrity { table };
    Ok(match kind {
        Kind::Project => project::decode(contents).map_err(malformed)?.name,
        Kind::EnvFile => env_file::decode(contents).map_err(malformed)?.path,
        Kind::Variable => variable::decode(contents).map_err(malformed)?.key,
        Kind::Version => {
            let id = VariableId::from_bytes(contents.parent.ok_or(Error::Integrity { table })?);
            variable::load(conn, keys, id)?.0.data.key
        }
    })
}

/// Everything in the plaintext of a record except its body and its padding.
const FIXED: usize = 1 + (5 + 1) + (5 + 16) * 3 + (5 + 8) + 5 + 5;

/// What the key and the revision of before add to it.
pub(crate) const PREVIOUS: usize = 5 + 16 + 8;

pub(crate) fn fits(contents: &Contents) -> bool {
    fits_with(contents, 0)
}

pub(crate) fn fits_with(contents: &Contents, more: usize) -> bool {
    const OVERHEAD: usize = 40;
    (FIXED + more + contents.body.len()).next_multiple_of(BLOCK) + OVERHEAD <= MAX_RECORD
}

fn pad(
    local: &Local,
    previous: Option<Previous>,
    contents: &Contents,
) -> Result<Zeroizing<Vec<u8>>> {
    let previous = previous.map(|it| [it.key.as_slice(), &it.rev.to_le_bytes()].concat());
    let size = FIXED + previous.as_ref().map_or(0, |_| PREVIOUS) + contents.body.len();
    let padding = vec![0; size.next_multiple_of(BLOCK) - size];
    // The only kind without a parent, which would otherwise be shorter than the rest.
    let parent = contents.parent.unwrap_or(local.id);
    codec::encode([
        Some([local.kind as u8].as_slice()),
        Some(&local.id),
        Some(local.project.as_bytes()),
        Some(&parent),
        Some(&contents.updated_at.to_le_bytes()),
        Some(&contents.body),
        Some(&padding),
        previous.as_deref(),
    ])
    .map_err(|_| kryv_crypto::Error::Encrypt.into())
}

// Receiving.

impl Vault {
    /// Starts receiving what comes after the last link that this device has.
    pub fn begin_receiving(&self) -> Result<Incoming> {
        let (conn, keys) = self.read();
        let account = require_account(conn, keys)?;
        Ok(Incoming {
            sync: keys.vault.sync_keys()?,
            account: account.id,
            start: account.head,
            first: account.seq,
            seq: account.seq,
            head: account.head,
            heads: HashSet::new(),
            entries: HashMap::new(),
            records: HashMap::new(),
            last_change: account.last_change,
        })
    }

    /// Checks a page, without storing anything. Returns whether another one follows.
    pub fn receive(&self, incoming: &mut Incoming, page: Page) -> Result<bool> {
        if page.seq < incoming.first {
            return Err(Distrust::Rollback.into());
        }
        if page.links.is_empty() && page.more {
            // It would never end.
            return Err(Distrust::Missing.into());
        }
        for raw in page.links {
            let head = sha256(&[&raw.link, &raw.code]);
            let link = Some(&raw.link)
                .filter(|link| incoming.sync.is_link(link, &raw.code))
                .and_then(|link| Link::from_bytes(link))
                .ok_or(Distrust::Forged)?;
            if link.account != incoming.account {
                return Err(Distrust::Forged.into());
            }
            // Its own number and the one of the previous link are authentic, so this is what
            // notices that one is missing, repeated or in another place.
            if raw.seq != link.seq || link.seq != incoming.seq + 1 || link.previous != incoming.head
            {
                return Err(Distrust::Fork.into());
            }
            for entry in link.entries {
                let last = incoming.entries.insert(entry.id, entry);
                if last.is_some_and(|last| last.rev >= entry.rev || last.project != entry.project) {
                    return Err(Distrust::Forged.into());
                }
                incoming.records.remove(&entry.id);
            }
            incoming.seq = link.seq;
            incoming.head = head;
            incoming.heads.insert(head);
            incoming.last_change = Some((link.at, link.device));
        }
        for record in page.records {
            // The hash is what ties it to its last change, and not to a previous one.
            let is_last = incoming.entries.get(&record.id).is_some_and(|entry| {
                entry.rev == record.rev
                    && !entry.flags.is_purged
                    && entry.hash == sha256(&[&record.payload])
            });
            if !is_last {
                return Err(Distrust::Forged.into());
            }
            incoming.records.insert(record.id, record.payload);
        }
        if !page.more && (page.seq != incoming.seq || page.head != incoming.head) {
            return Err(Distrust::Fork.into());
        }
        Ok(page.more)
    }

    /// Stores everything that was received, or nothing.
    pub fn finish_receiving(&mut self, incoming: Incoming) -> Result<Received> {
        let (tx, keys) = self.write()?;
        let account = require_account(&tx, keys)?;
        if account.head != incoming.start || account.id != incoming.account {
            return Err(Error::ChangedMeanwhile);
        }
        let received = store(&tx, keys, account, incoming, Seen::default())?;
        tx.commit()?;
        Ok(received)
    }

    /// Returns the variables that wait for the user to choose, oldest first.
    pub fn sync_conflicts(&self) -> Result<Vec<SyncConflict>> {
        let (conn, keys) = self.read();
        let mut statement = conn.prepare(
            "SELECT variable_id, payload, found_at FROM sync_conflict ORDER BY found_at, rowid",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, VariableId>(0)?,
                row.get::<_, Vec<u8>>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;
        let mut conflicts = Vec::new();
        for row in rows {
            let (id, payload, found_at) = row?;
            let (theirs, deletion) = variable::load(conn, keys, id)?;
            // Whoever deleted it has already chosen.
            if deletion.is_none() {
                conflicts.push(SyncConflict {
                    theirs,
                    mine: open_conflict(keys, id, found_at, &payload)?,
                    found_at,
                });
            }
        }
        Ok(conflicts)
    }

    /// Ends a conflict with the value of this device or with the one of the other. The one that is
    /// not chosen stays in the history.
    pub fn resolve_sync_conflict(&mut self, id: VariableId, keep_mine: bool) -> Result<()> {
        self.atomically(|vault| {
            let conflict = vault
                .sync_conflicts()?
                .into_iter()
                .find(|conflict| conflict.theirs.id == id)
                .ok_or(Error::NotFound)?;
            if keep_mine {
                let rev = conflict.theirs.rev;
                vault.variables().update(id, rev, conflict.mine)?;
            }
            let (tx, _) = vault.write()?;
            tx.execute("DELETE FROM sync_conflict WHERE variable_id = ?1", [id])?;
            tx.commit()
        })
    }
}

/// Joins what was received with what this vault has, and saves the account.
pub(crate) fn store(
    tx: &Connection,
    keys: &Keys,
    mut account: Account,
    incoming: Incoming,
    seen: Seen,
) -> Result<Received> {
    let sync = &incoming.sync;
    let mut remotes = Vec::with_capacity(incoming.records.len());
    let mut purged = HashSet::new();
    for entry in incoming.entries.values() {
        match incoming.records.get(&entry.id) {
            Some(payload) => remotes.push(open(sync, &incoming.account, entry, payload)?),
            None if entry.flags.is_purged => {
                purged.insert(entry.id);
            }
            // The plan decides how long the server keeps them.
            None if entry.flags.is_history => {}
            None => return Err(Distrust::Missing.into()),
        }
    }
    // Parents first, and then in an order that is the same in every device.
    remotes.sort_by_key(|remote| (remote.kind, remote.contents.updated_at, remote.id));

    let mut merge = Merge {
        tx,
        keys,
        states: load_states(tx, keys)?,
        seen,
        excluded: account.excluded.iter().copied().collect(),
        files: HashSet::new(),
        projects: HashSet::new(),
        replaced: Vec::new(),
        received: Received::default(),
    };
    for (head, sent) in load_sending(tx, keys)? {
        if incoming.heads.contains(&head) {
            for state in sent {
                merge.set_state(state)?;
            }
        }
    }
    if !incoming.heads.is_empty() {
        // The others were on top of the previous link, so they cannot arrive any more.
        tx.execute("DELETE FROM sync_sending", [])?;
    }
    merge.recognize(sync, &incoming)?;
    if !purged.is_empty() {
        merge.purge(sync, &incoming.entries, &purged)?;
    }
    for remote in remotes {
        merge.apply(remote)?;
    }
    for replaced in std::mem::take(&mut merge.replaced) {
        variable::keep_replaced(tx, keys, &replaced)?;
    }
    merge.join_files()?;
    merge.join_variables()?;
    merge.revive_parents()?;

    let received = merge.received;
    let excluded = merge.excluded;
    account.excluded.retain(|id| excluded.contains(id));
    for id in excluded {
        if !account.excluded.contains(&id) {
            account.excluded.push(id);
        }
    }
    account.seq = incoming.seq;
    account.head = incoming.head;
    account.last_change = incoming.last_change;
    save_account(tx, keys, &account)?;
    Ok(received)
}

/// Encrypts again what does not depend on the server.
pub(crate) fn rekey(tx: &Connection, old: &Keys, next: &Keys) -> Result<()> {
    let columns = "variable_id, found_at";
    repo::reseal(tx, old, next, CONFLICT_TABLE, columns, |row| {
        Ok(conflict_aad(row.get(0)?, row.get(1)?))
    })
}

/// Decrypts a record and checks that it is what its link says.
fn open(sync: &SyncKeys, account: &[u8; 16], entry: &Entry, payload: &[u8]) -> Result<Remote> {
    let plain = sync
        .records()
        .open(&record_aad(account, entry), payload)
        .map_err(|_| Distrust::Forged)?;
    let remote = read_record(&plain, entry).map_err(|_| Distrust::Forged)?;
    let is_right = sync.public_id(remote.kind as u8, &remote.id) == entry.id
        && sync.public_id(Kind::Project as u8, remote.project.as_bytes()) == entry.project
        && (remote.kind == Kind::Version) == entry.flags.is_history;
    if !is_right {
        return Err(Distrust::Forged.into());
    }
    Ok(remote)
}

fn read_record(plain: &[u8], entry: &Entry) -> Result<Remote, Malformed> {
    let [
        kind,
        id,
        project,
        parent,
        updated_at,
        body,
        padding,
        previous,
    ] = codec::decode(plain)?;
    let kind = Kind::from_byte(codec::byte(kind)?).ok_or(Malformed)?;
    let id = array(id)?;
    let project = array(project)?;
    let parent = array(parent)?;
    let is_padded = plain.len().is_multiple_of(BLOCK)
        && padding.ok_or(Malformed)?.iter().all(|byte| *byte == 0);
    let has_parent = match kind {
        Kind::Project => parent == id && project == id,
        Kind::EnvFile => parent == project,
        Kind::Variable | Kind::Version => true,
    };
    if !is_padded || !has_parent {
        return Err(Malformed);
    }
    let body = body.ok_or(Malformed)?;
    Ok(Remote {
        kind,
        id,
        project: ProjectId::from_bytes(project),
        server_rev: entry.rev,
        previous: previous
            .map(|bytes| {
                let (key, rev) = bytes.split_at_checked(16).ok_or(Malformed)?;
                Ok(Previous {
                    key: array(Some(key))?,
                    rev: u64::from_le_bytes(array(Some(rev))?),
                })
            })
            .transpose()?,
        contents: Contents {
            parent: (kind != Kind::Project).then_some(parent),
            updated_at: i64::from_le_bytes(array(updated_at)?),
            is_deleted: entry.flags.is_deleted,
            body: Zeroizing::new(body.to_vec()),
        },
    })
}

/// Joins what other devices did with what this one did.
struct Merge<'a> {
    tx: &'a Connection,
    keys: &'a Keys,
    states: States,
    seen: Seen,
    excluded: HashSet<ProjectId>,
    /// Env files whose variables changed.
    files: HashSet<EnvFileId>,
    /// Projects whose env files changed.
    projects: HashSet<ProjectId>,
    /// Values of this device that another one replaced.
    replaced: Vec<variable::Replaced>,
    received: Received,
}

impl Merge<'_> {
    fn set_state(&mut self, state: State) -> Result<()> {
        save_state(self.tx, self.keys, &state)?;
        self.states.insert((state.kind, state.id), state);
        Ok(())
    }

    fn put(&mut self, remote: &Remote, rev: u32) -> Result<()> {
        let (tx, keys, id, contents) = (self.tx, self.keys, remote.id, &remote.contents);
        match remote.kind {
            Kind::Project => project::put(tx, keys, ProjectId::from_bytes(id), rev, contents)?,
            Kind::EnvFile => {
                env_file::put(tx, keys, EnvFileId::from_bytes(id), rev, contents)?;
                self.projects.insert(remote.project);
            }
            Kind::Variable => {
                variable::put(tx, keys, VariableId::from_bytes(id), rev, contents)?;
                self.files
                    .extend(contents.parent.map(EnvFileId::from_bytes));
            }
            Kind::Version => variable::put_version(tx, keys, VersionId::from_bytes(id), contents)?,
        }
        self.received.changed += 1;
        Ok(())
    }

    /// Whether the parent of a record is here and in the project that the record says.
    fn has_parent(&self, remote: &Remote) -> Result<bool> {
        let sql = match remote.kind {
            Kind::Project => return Ok(true),
            Kind::EnvFile => "SELECT id FROM project WHERE id = ?1",
            Kind::Variable => "SELECT project_id FROM env_file WHERE id = ?1",
            Kind::Version => {
                "SELECT f.project_id FROM variable v JOIN env_file f ON f.id = v.env_file_id
                 WHERE v.id = ?1"
            }
        };
        let parent = remote.contents.parent.unwrap_or_default();
        let project: Option<ProjectId> = self
            .tx
            .query_row(sql, [parent], |row| row.get(0))
            .optional()?;
        Ok(project == Some(remote.project))
    }

    /// The server has records without contents, because it forgot them or because somebody stopped
    /// synchronizing them. If this vault has them and does not know that, as after restoring a
    /// backup, it would try to add them again and the server would never accept it.
    fn recognize(&mut self, sync: &SyncKeys, incoming: &Incoming) -> Result<()> {
        let mut empty: HashMap<[u8; 16], &Entry> = incoming
            .entries
            .iter()
            .filter(|(id, _)| !incoming.records.contains_key(*id))
            .map(|(id, entry)| (*id, entry))
            .collect();
        for state in self.states.values() {
            if empty.is_empty() {
                return Ok(());
            }
            empty.remove(&sync.public_id(state.kind as u8, &state.id));
        }
        if empty.is_empty() {
            return Ok(());
        }
        for local in all(self.tx)? {
            let Some(entry) = empty.get(&sync.public_id(local.kind as u8, &local.id)) else {
                continue;
            };
            self.set_state(State {
                kind: local.kind,
                id: local.id,
                project: local.project,
                // The ones that were removed are looked at next.
                server_rev: if entry.flags.is_purged { 0 } else { entry.rev },
                synced_rev: 0,
            })?;
        }
        Ok(())
    }

    /// Another device stopped synchronizing something. It stays here, and is not sent again.
    fn purge(
        &mut self,
        sync: &SyncKeys,
        entries: &HashMap<[u8; 16], Entry>,
        purged: &HashSet<[u8; 16]>,
    ) -> Result<()> {
        let states: Vec<State> = self.states.values().copied().collect();
        for state in states {
            let id = sync.public_id(state.kind as u8, &state.id);
            // This device can have been the one that did it.
            if !purged.contains(&id) || state.server_rev >= entries[&id].rev {
                continue;
            }
            if state.kind == Kind::Project {
                self.excluded.insert(state.project);
            }
            self.set_state(State {
                server_rev: entries[&id].rev,
                synced_rev: 0,
                ..state
            })?;
        }
        Ok(())
    }

    fn apply(&mut self, remote: Remote) -> Result<()> {
        let state = self.states.get(&(remote.kind, remote.id)).copied();
        if state.is_some_and(|state| state.server_rev >= remote.server_rev) {
            // This device sent it, and has changed it since then or not.
            return Ok(());
        }
        let mut next = State {
            kind: remote.kind,
            id: remote.id,
            project: remote.project,
            server_rev: remote.server_rev,
            synced_rev: 1,
        };
        if self.excluded.contains(&remote.project) {
            let is_leaving = self
                .states
                .values()
                .any(|state| state.project == remote.project && state.synced_rev > 0);
            if is_leaving || remote.kind != Kind::Project {
                // It will be removed from the server together with the rest.
                return self.set_state(next);
            }
            // Another device started synchronizing it again.
            self.excluded.remove(&remote.project);
        }
        if !self.has_parent(&remote)? {
            return Err(Distrust::Missing.into());
        }
        let local = contents(self.tx, self.keys, remote.kind, remote.id)?;
        let Some((rev, local)) = local else {
            self.put(&remote, 1)?;
            return self.set_state(next);
        };
        if local.parent != remote.contents.parent {
            return Err(Distrust::Forged.into());
        }
        let is_changed = state.is_none_or(|state| state.synced_rev != rev);
        let is_same =
            local.is_deleted == remote.contents.is_deleted && *local.body == *remote.contents.body;
        if let Some(origin) = self.seen.origin(&remote)
            && origin.synced_rev != rev
        {
            // Only the key changed there, so the change of this device goes on top.
            next.synced_rev = origin.synced_rev;
            return self.set_state(next);
        }
        next.synced_rev = rev;
        if is_same || remote.kind == Kind::Version {
            return self.set_state(next);
        }
        match (local.is_deleted, remote.contents.is_deleted) {
            // Changing is a stronger intention than deleting, which is easy to repeat.
            (false, true) if is_changed => {
                next.synced_rev = state.map_or(0, |state| state.synced_rev);
                return self.set_state(next);
            }
            (false, false) if is_changed => self.combine(&remote, rev, &local)?,
            _ => {
                if remote.kind == Kind::Variable {
                    let id = VariableId::from_bytes(remote.id);
                    let replaced = variable::before_replacing(self.tx, self.keys, id)?;
                    self.replaced.extend(replaced);
                }
                self.put(&remote, rev + 1)?;
            }
        }
        // Unless combining them made something that the server does not have.
        let (current, stored) = contents(self.tx, self.keys, remote.kind, remote.id)?
            .ok_or(Error::Integrity { table: RECORD })?;
        next.synced_rev = if *stored.body == *remote.contents.body {
            current
        } else {
            rev
        };
        self.set_state(next)
    }

    /// Both devices changed the same thing. The one that reached the server stays, and the other
    /// one is not lost.
    fn combine(&mut self, remote: &Remote, rev: u32, local: &Contents) -> Result<()> {
        let table = RECORD;
        let forged = |_| Distrust::Forged;
        let malformed = |_| Error::Integrity { table };
        match remote.kind {
            Kind::Project => {
                let id = ProjectId::from_bytes(remote.id);
                let theirs = project::decode(&remote.contents).map_err(forged)?;
                let mine = project::decode(local).map_err(malformed)?;
                self.put(remote, rev + 1)?;
                let mut data = theirs.clone();
                if let Some(notes) = join_notes(&theirs, &mine) {
                    data.notes = Some(notes);
                }
                // Between writing the values to a file and not doing it, the safe one.
                if mine.delivery == Delivery::Run {
                    data.delivery = Delivery::Run;
                }
                let is_replaced = mine.name != data.name
                    || mine.delivery != data.delivery
                    || (&mine.remote, &mine.root_commit) != (&data.remote, &data.root_commit);
                self.received.replaced += usize::from(is_replaced);
                if data != theirs {
                    project::replace(self.tx, self.keys, id, data)?;
                }
            }
            Kind::Variable => {
                let id = VariableId::from_bytes(remote.id);
                let theirs = variable::decode(&remote.contents).map_err(forged)?;
                let mine = variable::decode(local).map_err(malformed)?;
                self.put(remote, rev + 1)?;
                self.keep_both(id, &theirs, &mine)?;
            }
            Kind::EnvFile => {
                let theirs = env_file::decode(&remote.contents).map_err(forged)?;
                let mine = env_file::decode(local).map_err(malformed)?;
                // The layout is written again from the file the next time that it is stored.
                let is_replaced =
                    (&mine.path, &mine.environment) != (&theirs.path, &theirs.environment);
                self.received.replaced += usize::from(is_replaced);
                self.put(remote, rev + 1)?;
            }
            Kind::Version => self.put(remote, rev + 1)?,
        }
        Ok(())
    }

    /// Leaves for the user what this device had.
    fn keep_both(
        &mut self,
        id: VariableId,
        theirs: &VariableData,
        mine: &VariableData,
    ) -> Result<()> {
        if theirs.value.expose_secret() != mine.value.expose_secret() {
            variable::archive_value(self.tx, self.keys, id, &mine.value)?;
        }
        let found_at = now_ms();
        let payload = self.keys.seal(
            &conflict_aad(id, found_at),
            [
                Some(mine.key.as_bytes()),
                Some(mine.value.expose_secret().as_bytes()),
                mine.description.as_deref().map(str::as_bytes),
                Some(&[mine.is_secret.into()]),
            ],
        )?;
        self.tx.execute(
            "INSERT INTO sync_conflict (variable_id, payload, found_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (variable_id) DO UPDATE SET
                 payload = excluded.payload,
                 found_at = excluded.found_at",
            params![id, payload, found_at],
        )?;
        self.received.conflicts += 1;
        Ok(())
    }

    fn is_sent(&self, kind: Kind, id: &[u8; 16], rev: u32) -> bool {
        let state = self.states.get(&(kind, *id));
        state.is_some_and(|state| state.synced_rev == rev)
    }

    /// Two devices added the same file to a project. Their variables go to one of them.
    fn join_files(&mut self) -> Result<()> {
        for project in std::mem::take(&mut self.projects) {
            let mut files = env_file::list(self.tx, self.keys, project)?;
            // The one that the server has first, and then in an order that every device agrees on.
            files.sort_by_key(|file| {
                (
                    !self.is_sent(Kind::EnvFile, file.id.as_bytes(), file.rev),
                    file.id,
                )
            });
            let mut kept: Vec<EnvFile> = Vec::new();
            for file in files {
                let path = file.data.path.to_lowercase();
                let same = kept.iter().find(|it| it.data.path.to_lowercase() == path);
                let Some(same) = same else {
                    kept.push(file);
                    continue;
                };
                for moved in variable::live(self.tx, self.keys, file.id)? {
                    variable::insert(self.tx, self.keys, same.id, moved.data)?;
                }
                self.files.insert(same.id);
                env_file::delete(self.tx, self.keys, file, crate::id::DeletionId::generate()?)?;
            }
        }
        Ok(())
    }

    /// Two devices added the same variable to a file, or gave it the same name.
    fn join_variables(&mut self) -> Result<()> {
        for file in std::mem::take(&mut self.files) {
            let mut variables = variable::live(self.tx, self.keys, file)?;
            variables.sort_by_key(|it| {
                (
                    !self.is_sent(Kind::Variable, it.id.as_bytes(), it.rev),
                    it.id,
                )
            });
            let mut kept: HashMap<String, Variable> = HashMap::new();
            for variable in variables {
                let Some(same) = kept.get(&variable.data.key) else {
                    kept.insert(variable.data.key.clone(), variable);
                    continue;
                };
                let (theirs, mine) = (&same.data, &variable.data);
                if theirs.value.expose_secret() != mine.value.expose_secret() {
                    let (id, theirs, mine) = (same.id, theirs.clone(), mine.clone());
                    self.keep_both(id, &theirs, &mine)?;
                }
                variable::delete_one(self.tx, self.keys, variable)?;
            }
        }
        Ok(())
    }

    /// Something that changed cannot be inside something that was deleted, so that comes back with
    /// everything that was deleted along with it.
    fn revive_parents(&mut self) -> Result<()> {
        let projects = self.ids(
            "SELECT DISTINCT p.id FROM project p JOIN env_file f ON f.project_id = p.id
             LEFT JOIN variable v ON v.env_file_id = f.id
             WHERE p.deleted <> 0 AND (f.deleted = 0 OR v.deleted = 0)",
        )?;
        for id in projects {
            let id = ProjectId::from_bytes(id);
            let (_, names) = project::revive(self.tx, self.keys, id, true)?;
            self.report_not_restored(id, names)?;
        }
        let files = self.ids(
            "SELECT DISTINCT f.id FROM env_file f JOIN variable v ON v.env_file_id = f.id
             WHERE f.deleted <> 0 AND v.deleted = 0",
        )?;
        for id in files {
            let (project, names) = env_file::revive(self.tx, self.keys, EnvFileId::from_bytes(id))?;
            self.report_not_restored(project, names)?;
        }
        Ok(())
    }

    fn report_not_restored(&mut self, project: ProjectId, names: Vec<String>) -> Result<()> {
        if names.is_empty() {
            return Ok(());
        }
        let project = project::load(self.tx, self.keys, project)?.data.name;
        let names = names.iter().map(|name| format!("{name} of {project}"));
        self.received.not_restored.extend(names);
        Ok(())
    }

    fn ids(&self, sql: &str) -> Result<Vec<[u8; 16]>> {
        let mut statement = self.tx.prepare(sql)?;
        let ids = statement.query_map([], |row| row.get(0))?;
        Ok(ids.collect::<rusqlite::Result<_>>()?)
    }
}

/// The notes of both, if this device had written something that the other one does not have.
fn join_notes(theirs: &ProjectData, mine: &ProjectData) -> Option<String> {
    let mine = mine.notes.as_deref().filter(|notes| !notes.is_empty())?;
    match theirs.notes.as_deref().filter(|notes| !notes.is_empty()) {
        None => Some(mine.to_owned()),
        Some(theirs) if theirs.contains(mine) => None,
        Some(theirs) => Some(format!("{theirs}\n\n{mine}")),
    }
}

fn conflict_aad(id: VariableId, found_at: i64) -> Aad {
    Aad::new(CONFLICT_TABLE, id.as_bytes(), 1).int(found_at)
}

fn open_conflict(
    keys: &Keys,
    id: VariableId,
    found_at: i64,
    payload: &[u8],
) -> Result<VariableData> {
    let aad = conflict_aad(id, found_at);
    keys.open(
        CONFLICT_TABLE,
        &aad,
        payload,
        |[key, value, description, is_secret]| {
            Ok(VariableData {
                key: codec::text(key)?.to_owned(),
                value: SecretString::from(codec::text(value)?),
                description: codec::optional_text(description)?,
                is_secret: codec::byte(is_secret)? != 0,
            })
        },
    )
}

/// Decrypts everything about synchronization.
pub(crate) fn verify(conn: &Connection, keys: &Keys) -> Result<()> {
    load_account(conn, keys)?;
    load_states(conn, keys)?;
    load_sending(conn, keys)?;
    let mut conflicts = conn.prepare("SELECT variable_id, found_at, payload FROM sync_conflict")?;
    let mut rows = conflicts.query([])?;
    while let Some(row) = rows.next()? {
        let payload: Vec<u8> = row.get(2)?;
        open_conflict(keys, row.get(0)?, row.get(1)?, &payload)?;
    }
    Ok(())
}

/// Feeds arbitrary bytes to the parsers of what a server returns. Only exists in fuzzing builds.
#[cfg(fuzzing)]
pub fn fuzz_link(bytes: &[u8]) {
    if let Some(link) = Link::from_bytes(bytes) {
        assert_eq!(link.to_bytes(), bytes);
    }
    let entry = Entry {
        id: [1; 16],
        project: [1; 16],
        rev: 1,
        flags: Flags::default(),
        hash: [0; 32],
    };
    if let Ok(remote) = read_record(bytes, &entry) {
        let _ = match remote.kind {
            Kind::Project => project::decode(&remote.contents).map(drop),
            Kind::EnvFile => env_file::decode(&remote.contents).map(drop),
            Kind::Variable => variable::decode(&remote.contents).map(drop),
            Kind::Version => Ok(()),
        };
    }
}
