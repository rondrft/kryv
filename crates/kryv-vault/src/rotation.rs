//! Changing the vault key, so that whoever has the previous one cannot read what comes next.
//!
//! Everything is encrypted again, here and in the server, with a key that has nothing to do with the
//! previous one. There is no moment without a key that opens everything:
//!
//! 1. The new key is created and kept here, encrypted with the current one. Nothing else changes until
//!    the user has the new Secret Key and the new recovery key.
//! 2. The server receives everything under the new key, apart from what there is, and changes one for the
//!    other at once.
//! 3. Each vault receives that, checks it, and encrypts its own file again in one transaction.
//!
//! If it stops between two of them, it continues with the same key.

use std::collections::{HashMap, HashSet, VecDeque};

use kryv_crypto::{
    Aad, KdfParams, RecoveryKey, SecretKey, ServerKeys, SyncKeys, VaultKey, WrappedKey,
};
use rusqlite::{Connection, OptionalExtension, params};
use secrecy::{ExposeSecret, SecretString};

use crate::codec::{self, Malformed};
use crate::link::Link;
use crate::repo::audit::{AuditAction, AuditObject};
use crate::repo::{self, Contents, audit};
use crate::seal::{Keys, now_ms};
use crate::sync::{
    self, Batch, Group, Incoming, Kind, Local, PREVIOUS, PendingKeys, Previous, Received, STATE,
    Seen, State, States, fits_with, read_state, write_state,
};
use crate::vault::{Header, OldKey, UNLOCK_TARGET, read_header, reject_empty};
use crate::{Distrust, Error, ProjectId, Result, Vault};

const TABLE: &str = "sync_rotation";

/// What the user has to keep before the vault key changes.
#[derive(Debug, Clone)]
pub struct NewSecrets {
    /// The new Secret Key.
    pub secret_key: SecretString,
    /// The new recovery key. The previous one stops opening the vault.
    pub recovery_key: SecretString,
    /// Whether the user said that both are saved.
    pub is_saved: bool,
    /// Whether the server was asked to change, so it may have done it already.
    pub is_sent: bool,
}

/// A change that has not ended.
struct Pending {
    key: VaultKey,
    header: Header,
    /// The copy for the server.
    contents: Vec<u8>,
    secrets: NewSecrets,
    /// What the server has after the change, from what this device sent.
    sent: Sent,
}

/// The end of the chain that was sent, and what the server has after it.
#[derive(Default)]
struct Sent {
    head: [u8; 32],
    states: Vec<State>,
}

/// Everything that goes to the server under the new key.
pub struct Upload {
    sync: SyncKeys,
    /// The one of the key that ends.
    name: [u8; 16],
    account: [u8; 16],
    device: [u8; 16],
    replaced: [u8; 32],
    seq: u64,
    head: [u8; 32],
    remaining: VecDeque<Local>,
    states: States,
    /// Records that do not fit, with what is inside them.
    absent: HashSet<[u8; 16]>,
    sent: Vec<State>,
}

impl std::fmt::Debug for Upload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Upload").finish_non_exhaustive()
    }
}

/// What the server needs to change one key for the other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Swap {
    /// End of the chain that the new one takes the place of.
    pub replaced: [u8; 32],
    /// End of the new one.
    pub head: [u8; 32],
    /// The new vault key, wrapped.
    pub contents: Vec<u8>,
}

/// A vault key that the server already uses, on its way to take the place of the one of this vault.
pub struct Adoption {
    key: VaultKey,
    header: Header,
    secret_key: Option<SecretString>,
    /// For the server, if the user came without the secrets of the account and has others from now on.
    pending: Option<PendingKeys>,
    /// Only if this device made the change.
    sent: Option<Sent>,
    /// What the server has under that key. It has to be received whole.
    pub incoming: Incoming,
}

impl std::fmt::Debug for Adoption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Adoption").finish_non_exhaustive()
    }
}

impl Vault {
    /// Returns the change of the vault key that has not ended, if there is one.
    pub fn rotation(&self) -> Result<Option<NewSecrets>> {
        let (conn, keys) = self.read();
        Ok(load(conn, keys)?.map(|pending| pending.secrets))
    }

    /// Creates the next vault key, with its Secret Key and its recovery key, and changes nothing else. If
    /// there was one already, returns that one. The password is the one of this vault.
    pub fn prepare_rotation(&mut self, password: &SecretString) -> Result<NewSecrets> {
        match self.rotation()? {
            Some(secrets) => {
                self.header_of(password)?;
                Ok(secrets)
            }
            None => {
                self.prepare_rotation_with_params(password, &KdfParams::calibrate(UNLOCK_TARGET)?)
            }
        }
    }

    /// Like [`prepare_rotation`](Self::prepare_rotation), with explicit password cost parameters.
    pub fn prepare_rotation_with_params(
        &mut self,
        password: &SecretString,
        params: &KdfParams,
    ) -> Result<NewSecrets> {
        reject_empty(password)?;
        let current = self.header_of(password)?;
        let id = self.sync_account()?.ok_or(Error::NotSynchronized)?.id;
        let key = VaultKey::generate()?;
        let recovery = RecoveryKey::generate()?;
        // The previous one is in every device, also in the one that is being left out.
        let secret_key = SecretKey::generate()?;
        let by_recovery = key.wrap_with_recovery(&recovery)?;
        let for_server = ServerKeys::wrap(
            &key,
            password,
            Some(&secret_key),
            params.with_new_salt()?,
            by_recovery.clone(),
            &id,
        )?;
        let pending = Pending {
            header: header(&key, password, params, &by_recovery)?,
            contents: for_server.to_bytes(),
            secrets: NewSecrets {
                secret_key: secret_key.to_display(),
                recovery_key: recovery.to_display(),
                is_saved: false,
                is_sent: false,
            },
            sent: Sent::default(),
            key,
        };
        let (tx, keys) = self.write()?;
        // All of it opens with this password, so it has to be the one of the vault still.
        if read_header(&tx)?.0.wrapped_vk != current.wrapped_vk {
            return Err(Error::ChangedMeanwhile);
        }
        // Another program can have been faster.
        let secrets = match load(&tx, keys)? {
            Some(other) => other.secrets,
            None => {
                save(&tx, keys, &pending)?;
                pending.secrets
            }
        };
        tx.commit()?;
        Ok(secrets)
    }

    /// The header of this vault, if the password is the one that opens it.
    fn header_of(&self, password: &SecretString) -> Result<Header> {
        let (header, _) = read_header(self.read().0)?;
        let params = KdfParams::from_bytes(&header.kdf_params)?;
        let wrapped = WrappedKey::from_bytes(&header.wrapped_vk)?;
        match VaultKey::unwrap_with_password(&wrapped, password, &params) {
            Ok(_) => Ok(header),
            Err(kryv_crypto::Error::Decrypt) => Err(Error::InvalidCredentials),
            Err(error) => Err(error.into()),
        }
    }

    /// The user has the new Secret Key and the new recovery key, so the change can go on.
    pub fn confirm_rotation(&mut self) -> Result<()> {
        self.change_rotation(|pending| {
            pending.secrets.is_saved = true;
            Ok(())
        })
    }

    /// Forgets the next key. It is too late once the server was asked to use it.
    pub fn cancel_rotation(&mut self) -> Result<()> {
        let (tx, keys) = self.write()?;
        if load(&tx, keys)?.is_some_and(|pending| pending.secrets.is_sent) {
            return Err(Error::RotationPending);
        }
        tx.execute("DELETE FROM sync_rotation", [])?;
        tx.commit()
    }

    /// The server has a key that is not the next one of this vault, so this change can never end. The one of
    /// the server has to be received.
    pub fn lose_rotation(&mut self) -> Result<()> {
        let (tx, keys) = self.write()?;
        let mut account = sync::require_account(&tx, keys)?;
        account.is_key_changed = true;
        sync::save_account(&tx, keys, &account)?;
        tx.execute("DELETE FROM sync_rotation", [])?;
        tx.commit()
    }

    /// The attempt that was sent cannot arrive any more, because the server started another one.
    pub fn reopen_rotation(&mut self) -> Result<()> {
        self.change_rotation(|pending| {
            pending.secrets.is_sent = false;
            pending.sent = Sent::default();
            Ok(())
        })
    }

    fn change_rotation(&mut self, change: impl FnOnce(&mut Pending) -> Result<()>) -> Result<()> {
        let (tx, keys) = self.write()?;
        let mut pending = load(&tx, keys)?.ok_or(Error::NotFound)?;
        change(&mut pending)?;
        save(&tx, keys, &pending)?;
        tx.commit()
    }

    /// Whether the copy that a server has is the one of the change that this vault started.
    pub fn is_next_key(&self, contents: &[u8]) -> Result<bool> {
        let (conn, keys) = self.read();
        Ok(load(conn, keys)?.is_some_and(|pending| pending.contents == contents))
    }

    /// Starts encrypting again, for the server, everything that it has of this vault. What it does not have
    /// yet is sent as usual when the change ends.
    pub fn begin_upload(&self) -> Result<Upload> {
        let (conn, keys) = self.read();
        let pending = load(conn, keys)?.ok_or(Error::NotFound)?;
        if !pending.secrets.is_saved {
            return Err(Error::RotationPending);
        }
        let account = sync::require_account(conn, keys)?;
        let session = account.session.as_ref().ok_or(Error::NotSynchronized)?;
        let states = sync::load_states(conn, keys)?;
        let mut remaining = VecDeque::from(sync::all(conn)?);
        remaining.retain(|local| {
            let state = states.get(&(local.kind, local.id));
            state.is_some_and(|state| state.synced_rev > 0)
                && !account.excluded.contains(&local.project)
        });
        Ok(Upload {
            sync: pending.key.sync_keys()?,
            name: keys.vault.sync_keys()?.name(),
            account: account.id,
            device: session.device,
            replaced: account.head,
            seq: 0,
            head: [0; 32],
            remaining,
            states,
            absent: HashSet::new(),
            sent: Vec::new(),
        })
    }

    /// Returns the next group, or nothing if there is no more.
    pub fn next_upload(&self, upload: &mut Upload) -> Result<Option<Batch>> {
        let (conn, keys) = self.read();
        let mut group = Group::new(&upload.sync, &upload.account);
        while let Some(local) = upload.remaining.front() {
            let found = sync::contents(conn, keys, local.kind, local.id)?;
            let Some((rev, contents)) = found else {
                upload.remaining.pop_front();
                continue;
            };
            let is_orphan = |contents: &Contents| {
                let parent = contents.parent;
                parent.is_some_and(|id| upload.absent.contains(&id))
            };
            if is_orphan(&contents) || !sync::fits(&contents) {
                upload.absent.insert(local.id);
                upload.remaining.pop_front();
                continue;
            }
            // For a device that has a change of its own to know that nobody else changed it.
            let state = upload.states.get(&(local.kind, local.id));
            let previous = state
                .filter(|it| it.synced_rev == rev && fits_with(&contents, PREVIOUS))
                .map(|it| Previous {
                    key: upload.name,
                    rev: it.server_rev,
                });
            if !group.add(&Local { rev, ..*local }, 0, previous, &contents)? {
                break;
            }
            upload.remaining.pop_front();
        }
        if group.records.is_empty() {
            return Ok(None);
        }
        let seq = upload.seq + 1;
        let at = now_ms();
        let link = Link {
            account: upload.account,
            seq,
            previous: upload.head,
            device: upload.device,
            at,
            entries: group.entries,
        }
        .to_bytes();
        Ok(Some(Batch {
            previous: upload.head,
            code: upload.sync.link_code(&link),
            link,
            records: group.records,
            seq,
            change: (at, upload.device),
            sent: group.sent,
        }))
    }

    /// Ends what this vault sends, and returns what the server needs to change. From here on, it can have
    /// changed at any time.
    pub fn finish_upload(&mut self, upload: Upload) -> Result<Swap> {
        let mut contents = Vec::new();
        let (head, replaced) = (upload.head, upload.replaced);
        self.change_rotation(|pending| {
            pending.secrets.is_sent = true;
            pending.sent = Sent {
                head,
                states: upload.sent,
            };
            contents.clone_from(&pending.contents);
            Ok(())
        })?;
        Ok(Swap {
            replaced,
            head,
            contents,
        })
    }

    /// Starts receiving everything under the key of the change that this vault started.
    pub fn adopt_own(&self) -> Result<Adoption> {
        let (conn, keys) = self.read();
        let pending = load(conn, keys)?.ok_or(Error::NotFound)?;
        Ok(Adoption {
            incoming: Incoming::from_nothing(&pending.key, self.account_id()?)?,
            header: pending.header,
            secret_key: Some(pending.secrets.secret_key),
            pending: None,
            sent: pending.secrets.is_sent.then_some(pending.sent),
            key: pending.key,
        })
    }

    /// Starts receiving everything under a key that another device put in the server. From then on, this
    /// vault opens with the password of the account.
    pub fn adopt(
        &self,
        stored: &ServerKeys,
        password: &SecretString,
        secret_key: Option<&SecretKey>,
    ) -> Result<Adoption> {
        let params = KdfParams::calibrate(UNLOCK_TARGET)?;
        self.adopt_with_params(stored, password, secret_key, &params)
    }

    /// Like [`adopt`](Self::adopt), with explicit password cost parameters.
    pub fn adopt_with_params(
        &self,
        stored: &ServerKeys,
        password: &SecretString,
        secret_key: Option<&SecretKey>,
        params: &KdfParams,
    ) -> Result<Adoption> {
        let account = self.account_id()?;
        let key = stored.open(password, secret_key, &account)?;
        if self.has_key(&key) {
            // It says that the key changed, and gives the same one.
            return Err(Distrust::Rollback.into());
        }
        Ok(Adoption {
            incoming: Incoming::from_nothing(&key, account)?,
            header: header(&key, password, params, stored.by_recovery())?,
            secret_key: secret_key.map(SecretKey::to_display),
            pending: None,
            sent: None,
            key,
        })
    }

    /// Like [`adopt`](Self::adopt), for a user who only has the recovery key. The account gets this password
    /// and another Secret Key, which reach the server as any other change of password.
    pub fn adopt_with_recovery(
        &self,
        stored: &ServerKeys,
        recovery: &RecoveryKey,
        password: &SecretString,
    ) -> Result<Adoption> {
        reject_empty(password)?;
        let params = KdfParams::calibrate(UNLOCK_TARGET)?;
        let account = self.account_id()?;
        let key = stored.open_with_recovery(recovery)?;
        if self.has_key(&key) {
            return Err(Distrust::Rollback.into());
        }
        let secret_key = SecretKey::generate()?;
        let by_recovery = stored.by_recovery();
        let contents = ServerKeys::wrap(
            &key,
            password,
            Some(&secret_key),
            params.with_new_salt()?,
            by_recovery.clone(),
            &account,
        )?;
        Ok(Adoption {
            incoming: Incoming::from_nothing(&key, account)?,
            header: header(&key, password, &params, by_recovery)?,
            secret_key: Some(secret_key.to_display()),
            pending: Some(PendingKeys {
                contents: contents.to_bytes(),
                secret_key: Some(secret_key.to_display()),
                replaced: Vec::new(),
            }),
            sent: None,
            key,
        })
    }

    fn account_id(&self) -> Result<[u8; 16]> {
        Ok(self.sync_account()?.ok_or(Error::NotSynchronized)?.id)
    }

    /// Changes the key of this vault, and joins what it had with what was received. All of it happens or
    /// none does. `generation` and `keys_version` are how the server counts this key.
    pub fn finish_adoption(
        &mut self,
        adoption: Adoption,
        generation: u64,
        keys_version: u64,
    ) -> Result<(Received, OldKey)> {
        let next = Keys::new(adoption.key)?;
        let incoming = adoption.incoming;
        let (tx, old) = self.write()?;
        let mut account = sync::require_account(&tx, old)?;
        if account.generation >= generation || account.id != incoming.account {
            return Err(Error::ChangedMeanwhile);
        }
        if let Some(sent) = &adoption.sent
            && sent.head != [0; 32]
            && !incoming.heads.contains(&sent.head)
        {
            return Err(Distrust::Rollback.into());
        }
        let is_own = adoption.sent.is_some();
        let states = sync::load_states(&tx, old)?;
        let seen = Seen::load(&tx, old)?;
        let (states, gone) = carry_over(states, adoption.sent, &incoming);
        if !is_own {
            // Whoever changed the key had everything that the server had, so what is missing is what
            // somebody stopped synchronizing. Sending it again would be against that.
            account.excluded.extend(gone);
        }
        for table in ["sync_state", "sync_sending", TABLE] {
            tx.execute(&format!("DELETE FROM {table}"), [])?;
        }
        repo::rekey(&tx, old, &next)?;
        sync::rekey(&tx, old, &next)?;
        for state in &states {
            sync::save_state(&tx, &next, state)?;
        }
        tx.execute(
            "UPDATE vault_header SET kdf_params = ?1, wrapped_vk = ?2, recovery_wrapped_vk = ?3,
                 key_generation = key_generation + 1 WHERE id = 1",
            params![
                adoption.header.kdf_params,
                adoption.header.wrapped_vk,
                adoption.header.recovery_wrapped_vk
            ],
        )?;
        account.generation = generation;
        account.keys_version = keys_version;
        account.secret_key = adoption.secret_key;
        account.is_key_unsaved = adoption.pending.is_some();
        account.pending_keys = adoption.pending;
        account.is_password_elsewhere = false;
        account.is_key_changed = false;
        // Somebody else can have changed it before this vault left a device out.
        account.is_rotation_due &= !is_own;
        let received = sync::store(&tx, &next, account, incoming, seen)?;
        audit::record(&tx, &next, AuditAction::KeyChanged, AuditObject::Vault)?;
        // The previous key is about to disappear, so this is the last moment to notice a mistake.
        repo::verify(&tx, &next)?;

        tx.commit()?;
        self.replace_keys(next);
        Ok((received, self.erase_log()))
    }
}

impl Upload {
    /// Remembers that the server has a group.
    pub fn accept(&mut self, batch: Batch) {
        self.seq = batch.seq;
        self.head = batch.head();
        self.sent.extend(batch.sent);
    }

    /// The server has no room for a group. Leaves out the previous values, which stay in this vault, and
    /// returns whether there was any.
    pub fn leave_out_history(&mut self, batch: Batch) -> bool {
        let count = |list: &mut dyn Iterator<Item = Kind>| {
            list.filter(|kind| *kind == Kind::Version).count()
        };
        let left_out = count(&mut batch.sent.iter().map(|it| it.kind))
            + count(&mut self.remaining.iter().map(|it| it.kind));
        for state in batch.sent.iter().rev() {
            self.remaining.push_front(Local {
                kind: state.kind,
                id: state.id,
                project: state.project,
                rev: state.synced_rev,
            });
        }
        self.remaining.retain(|local| local.kind != Kind::Version);
        left_out > 0
    }
}

/// What is known about each record now that the server has everything again from revision one, and the
/// projects that it does not have any more.
fn carry_over(
    states: States,
    sent: Option<Sent>,
    incoming: &Incoming,
) -> (Vec<State>, HashSet<ProjectId>) {
    // Exactly what the server got, so whatever is different here is a later change.
    let sent: HashMap<_, _> = sent
        .into_iter()
        .flat_map(|sent| sent.states)
        .map(|state| ((state.kind, state.id), state))
        .collect();
    let is_there = |kind: Kind, id: &[u8; 16]| {
        let id = incoming.sync.public_id(kind as u8, id);
        incoming.entries.contains_key(&id)
    };
    let mut next = Vec::with_capacity(states.len());
    let mut gone = HashSet::new();
    for (at, state) in states {
        if !is_there(Kind::Project, state.project.as_bytes()) {
            if state.synced_rev > 0 {
                gone.insert(state.project);
            }
            continue;
        }
        if let Some(sent) = sent.get(&at) {
            next.push(*sent);
        } else if is_there(state.kind, &state.id) {
            next.push(State {
                server_rev: 0,
                ..state
            });
        } else if state.kind == Kind::Version {
            // The server had no room for it or had forgotten it, and will not get it again.
            next.push(State {
                server_rev: 0,
                synced_rev: 0,
                ..state
            });
        }
        // Anything else that the other device did not have is sent again.
    }
    (next, gone)
}

fn header(
    key: &VaultKey,
    password: &SecretString,
    params: &KdfParams,
    by_recovery: &WrappedKey,
) -> Result<Header> {
    Ok(Header {
        kdf_params: params.to_bytes(),
        wrapped_vk: key.wrap_with_password(password, params)?.to_bytes(),
        recovery_wrapped_vk: by_recovery.to_bytes(),
    })
}

fn aad() -> Aad {
    Aad::new(TABLE, &[1], 1)
}

fn save(tx: &Connection, keys: &Keys, pending: &Pending) -> Result<()> {
    let NewSecrets {
        secret_key,
        recovery_key,
        is_saved,
        is_sent,
    } = &pending.secrets;
    let mut sent = Vec::with_capacity(32 + pending.sent.states.len() * STATE);
    sent.extend_from_slice(&pending.sent.head);
    for state in &pending.sent.states {
        write_state(&mut sent, state);
    }
    let payload = keys.seal(
        &aad(),
        [
            Some(keys.vault.wrap_next(&pending.key)?.to_bytes().as_slice()),
            Some(&pending.header.kdf_params),
            Some(&pending.header.wrapped_vk),
            Some(&pending.header.recovery_wrapped_vk),
            Some(&pending.contents),
            Some(secret_key.expose_secret().as_bytes()),
            Some(recovery_key.expose_secret().as_bytes()),
            Some(&[(*is_saved).into()]),
            Some(&[(*is_sent).into()]),
            Some(&sent),
        ],
    )?;
    save_sealed(tx, &payload)
}

pub(crate) fn save_sealed(tx: &Connection, payload: &[u8]) -> Result<()> {
    tx.execute(
        "INSERT INTO sync_rotation (id, payload) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET payload = excluded.payload",
        [payload],
    )?;
    Ok(())
}

pub(crate) fn load_sealed(conn: &Connection) -> Result<Option<Vec<u8>>> {
    let sql = "SELECT payload FROM sync_rotation WHERE id = 1";
    Ok(conn.query_row(sql, [], |row| row.get(0)).optional()?)
}

fn load(conn: &Connection, keys: &Keys) -> Result<Option<Pending>> {
    let Some(payload) = load_sealed(conn)? else {
        return Ok(None);
    };
    let pending = keys.open(TABLE, &aad(), &payload, |fields| {
        let [
            key,
            kdf_params,
            by_password,
            by_recovery,
            contents,
            secret_key,
            recovery_key,
            is_saved,
            is_sent,
            sent,
        ] = fields;
        let bytes = |field: Option<&[u8]>| Ok(field.ok_or(Malformed)?.to_vec());
        let flag = |field| match codec::byte(field)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Malformed),
        };
        let (head, states) = sent
            .ok_or(Malformed)?
            .split_first_chunk()
            .ok_or(Malformed)?;
        let (states, []) = states.as_chunks::<STATE>() else {
            return Err(Malformed);
        };
        let wrapped = WrappedKey::from_bytes(key.ok_or(Malformed)?).map_err(|_| Malformed)?;
        Ok(Pending {
            key: keys.vault.unwrap_next(&wrapped).map_err(|_| Malformed)?,
            header: Header {
                kdf_params: bytes(kdf_params)?,
                wrapped_vk: bytes(by_password)?,
                recovery_wrapped_vk: bytes(by_recovery)?,
            },
            contents: bytes(contents)?,
            secrets: NewSecrets {
                secret_key: SecretString::from(codec::text(secret_key)?),
                recovery_key: SecretString::from(codec::text(recovery_key)?),
                is_saved: flag(is_saved)?,
                is_sent: flag(is_sent)?,
            },
            sent: Sent {
                head: *head,
                states: states.iter().map(read_state).collect::<Result<_, _>>()?,
            },
        })
    })?;
    Ok(Some(pending))
}

/// Decrypts what there is about a change.
pub(crate) fn verify(conn: &Connection, keys: &Keys) -> Result<()> {
    load(conn, keys).map(drop)
}

/// The password or the Secret Key are about to change, and a change of the vault key has the current ones.
/// If the user never kept its secrets it can be forgotten, and otherwise it has to end first.
pub(crate) fn make_way(tx: &Connection, keys: &Keys) -> Result<()> {
    // Without a session it may never end. The user has its secrets, so if it did, this vault can receive it.
    let can_end = sync::load_account(tx, keys)?.is_some_and(|account| account.session.is_some());
    if can_end && load(tx, keys)?.is_some_and(|pending| pending.secrets.is_saved) {
        return Err(Error::RotationPending);
    }
    tx.execute("DELETE FROM sync_rotation", [])?;
    Ok(())
}
