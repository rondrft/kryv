//! Keeping the vault in an account of a server. None of this runs, nor touches the network, until
//! the user signs in.

use std::collections::HashSet;
use std::fs::{File, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kryv_crypto::{DeviceKey, SecretKey, ServerKeys};
use kryv_sync::{AccountInfo, Client, Passkey, Server, StoredKeys, Tokens, Transport};
use kryv_vault::{
    Account, Batch, PendingKeys, ProjectId, Received, Session, SyncConflict, VariableData,
    VariableId,
};
use secrecy::{ExposeSecret, SecretString};

use crate::home::{SESSION_FILE, now_ms};
use crate::{
    Credential, Entitlements, Error, KeyChange, Kryv, Limit, Plan, Result, Workspace,
    password_strength,
};

/// How the user can sign in to the account.
#[derive(Debug, Clone)]
pub struct WaysIn {
    /// Whether GitHub does.
    pub has_github: bool,
    /// Recovery codes that were not used yet.
    pub recovery_codes: u32,
    /// Passkeys.
    pub passkeys: Vec<Passkey>,
}

/// Keeps the key of a device from being used for anything else that Windows protects.
const DEVICE_KEY: &str = "kryv/device-key";
const LOCK_FILE: &str = "sync.lock";

/// How long to wait for another program that is synchronizing.
const LOCK_PATIENCE: Duration = Duration::from_secs(30);
/// Access tokens are renewed when they are about to end, in milliseconds.
const RENEW_BEFORE: i64 = 30_000;
/// Other devices can keep sending changes, but not forever.
pub(crate) const MAX_ATTEMPTS: usize = 5;
/// Passwords that hold on their own, without a Secret Key.
pub(crate) const STRONG_ALONE: u8 = 4;

/// How a project is with respect to the server.
pub use kryv_vault::ProjectSync;

/// The account of the vault, as this computer knows it. Reading it does not use the network.
#[derive(Debug, Clone)]
pub struct AccountStatus {
    /// Address of the server.
    pub server: String,
    /// Name of the user in the provider.
    pub login: String,
    /// Whether this computer can synchronize now.
    pub is_signed_in: bool,
    /// Whether the copy of the server needs a Secret Key.
    pub has_secret_key: bool,
    /// Whether the user has not said yet that the Secret Key is saved.
    pub is_key_unsaved: bool,
    /// Whether a new password has not reached the server yet.
    pub is_password_pending: bool,
    /// Whether another computer changed the password of the account first, so the one of here may not
    /// be the one of the account.
    pub is_password_elsewhere: bool,
    /// Whether another computer changed the vault key, so this one needs the password and the new Secret Key
    /// to go on synchronizing.
    pub is_key_changed: bool,
    /// Whether a computer was removed and could still read what the server has and will have.
    pub is_rotation_due: bool,
    /// A change of the vault key that started here and has not ended.
    pub key_change: Option<KeyChange>,
    /// When the last synchronization ended, in Unix milliseconds.
    pub last_sync: Option<i64>,
    /// When something last changed in any device, and whether it was this one.
    pub last_change: Option<(i64, bool)>,
    /// What the plan includes.
    pub entitlements: Entitlements,
    /// Every project and how it is.
    pub projects: Vec<(ProjectId, String, ProjectSync)>,
    /// Changes that have not been sent.
    pub pending: usize,
    /// Projects, and what they have that is too large to send.
    pub too_large: Vec<(String, String)>,
    /// Variables that wait for the user to choose a value.
    pub conflicts: usize,
}

/// A device of the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountDevice {
    /// Its id.
    pub id: [u8; 16],
    /// The name that it gave.
    pub name: String,
    /// When it signed in, in Unix milliseconds.
    pub created: i64,
    /// When it was last active, in Unix milliseconds.
    pub seen: i64,
    /// Whether it is this computer.
    pub is_current: bool,
}

/// What a synchronization did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// Changes of other devices that are now here.
    pub received: usize,
    /// Changes that the server now has.
    pub sent: usize,
    /// Variables that both this device and another one had changed.
    pub conflicts: usize,
    /// Names, paths or settings of this computer that another one had changed too, and replaced.
    pub replaced: usize,
    /// Variables that stay deleted, although a change of another computer brought back what they were
    /// in, because their last value is not known for sure. With the name of their project.
    pub not_restored: Vec<String>,
    /// Projects that stay only here because the plan has no room for them.
    pub left_out: Vec<String>,
    /// The account has no space left, so not everything was sent.
    pub is_full: bool,
    /// Another computer changed the password of the account before this one could.
    pub is_password_elsewhere: bool,
}

impl SyncReport {
    pub(crate) fn receive(&mut self, received: Received) {
        self.received += received.changed;
        self.conflicts += received.conflicts;
        self.replaced += received.replaced;
        self.not_restored.extend(received.not_restored);
    }

    pub(crate) fn add(&mut self, other: Self) {
        self.received += other.received;
        self.sent += other.sent;
        self.conflicts += other.conflicts;
        self.replaced += other.replaced;
        self.not_restored.extend(other.not_restored);
        self.left_out = other.left_out;
        self.is_full |= other.is_full;
        self.is_password_elsewhere |= other.is_password_elsewhere;
    }
}

/// A variable that this computer and another one changed at the same time.
#[derive(Debug, Clone)]
pub struct Conflict {
    /// The variable.
    pub id: VariableId,
    /// Name of its project.
    pub project: String,
    /// Path of its file in the project.
    pub file: String,
    /// When it was found, in Unix milliseconds.
    pub found_at: i64,
    /// What this computer had.
    pub mine: VariableData,
    /// What the other one had, which is what is in use.
    pub theirs: VariableData,
}

/// What happened to a copy of the vault key that was sent.
pub(crate) enum Put {
    /// The server has it, as this version.
    Done(u64),
    /// The server has one that this one replaced, as this version, so it can be sent again.
    Earlier(u64),
    /// The server does not say, so it can have it now, later or never.
    Unknown(Error),
}

impl Put {
    /// Looks at what the server has after an error, because the answer can be what failed. Whoever
    /// writes down the Secret Key that is on the screen has to be able to trust it.
    pub(crate) fn after(
        error: Error,
        stored: Result<Option<StoredKeys>>,
        base: u64,
        keys: &PendingKeys,
    ) -> Result<Self> {
        let is_unsure = matches!(
            error,
            Error::Sync(
                kryv_sync::Error::Unreachable(_)
                    | kryv_sync::Error::ServerFailed
                    | kryv_sync::Error::BadAnswer
            )
        );
        // After a lost answer, the server refuses the same copy because it already has it.
        let is_conflict = matches!(error, Error::Sync(kryv_sync::Error::Conflict));
        match stored {
            Ok(Some(stored)) if stored.contents == keys.contents => Ok(Self::Done(stored.version)),
            Ok(Some(stored))
                if keys
                    .replaced
                    .contains(&kryv_crypto::sha256(&[&stored.contents])) =>
            {
                Ok(Self::Earlier(stored.version))
            }
            Err(_) if is_unsure => Ok(Self::Unknown(error)),
            Err(question) if is_conflict => Ok(Self::Unknown(question)),
            // Nothing has replaced what there was. What was sent can still be on its way, and a refusal
            // without other keys explains nothing.
            Ok(stored)
                if (is_unsure || is_conflict)
                    && stored.as_ref().is_none_or(|stored| stored.version <= base) =>
            {
                Ok(Self::Unknown(error))
            }
            _ => Err(error),
        }
    }
}

/// The connection of this computer to its account, for one operation. No other program of this
/// computer uses the account in the meantime.
pub(crate) struct Online<'a> {
    pub(crate) workspace: &'a mut Workspace,
    pub(crate) client: Client,
    pub(crate) account: Account,
    session: PathBuf,
    _lock: File,
}

impl Kryv {
    /// Replaces how requests travel. Only tests need it.
    pub fn with_transport(mut self, transport: Arc<dyn Transport>) -> Self {
        self.transport = transport;
        self
    }

    pub(crate) fn protect_key(&self, key: &DeviceKey) -> Result<Vec<u8>> {
        Ok(self.store.protect(DEVICE_KEY, key.expose())?)
    }

    /// Fails if the data folder was copied from another computer or another user.
    pub(crate) fn device_key(&self, session: &Session) -> Result<DeviceKey> {
        let key = self
            .store
            .unprotect(DEVICE_KEY, &session.protected_key)
            .map_err(|_| Error::OtherComputer)?;
        Ok(DeviceKey::from_bytes(&key)?)
    }

    /// Waits for its turn to use the account.
    pub(crate) fn lock_account(&self) -> Result<File> {
        let path = self.home().join(LOCK_FILE);
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)?;
        let end = Instant::now() + LOCK_PATIENCE;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(TryLockError::WouldBlock) if Instant::now() < end => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(TryLockError::WouldBlock) => return Err(Error::SyncBusy),
                Err(TryLockError::Error(error)) => return Err(error.into()),
            }
        }
    }

    pub(crate) fn online<'a>(&self, workspace: &'a mut Workspace) -> Result<Online<'a>> {
        // Before reading the tokens, which another program may be renewing.
        let lock = self.lock_account()?;
        if workspace.vault.is_outdated() {
            // It was waiting while the other program changed the key.
            return Err(kryv_vault::Error::KeyChanged.into());
        }
        let account = workspace.vault.sync_account()?.ok_or(Error::NotSignedIn)?;
        let session = account.session.as_ref().ok_or(Error::NotSignedIn)?;
        let server: Server = account.server.parse()?;
        let key = self.device_key(session)?;
        let tokens = Tokens {
            access: session.access.clone(),
            access_until: session.access_until,
            refresh: session.refresh.clone(),
        };
        Ok(Online {
            client: Client::new(server, self.transport.clone(), key, tokens),
            workspace,
            account,
            session: self.home().join(SESSION_FILE),
            _lock: lock,
        })
    }

    /// Exchanges changes with the server. Whatever fails, the vault keeps working and the next time
    /// continues from there.
    pub fn sync(&self, workspace: &mut Workspace) -> Result<SyncReport> {
        let had_key = workspace.vault.rotation()?.is_some_and(|it| it.is_sent);
        let result = self.online(workspace)?.sync();
        if had_key {
            self.keep_session(workspace)?;
        }
        result
    }

    /// Asks the server for the plan and what is in use.
    pub fn account_info(&self, workspace: &mut Workspace) -> Result<AccountInfo> {
        self.online(workspace)?.info()
    }

    /// Asks the server for the devices of the account.
    pub fn devices(&self, workspace: &mut Workspace) -> Result<Vec<AccountDevice>> {
        let mut online = self.online(workspace)?;
        let current = online.account.session.as_ref().map(|it| it.device);
        let devices = online.call(Client::devices)?;
        Ok(devices
            .into_iter()
            .map(|it| AccountDevice {
                is_current: Some(it.id) == current,
                id: it.id,
                name: it.name,
                created: it.created,
                seen: it.seen,
            })
            .collect())
    }

    /// Takes another device out of the account, at once. Needs a recent sign-in. The device still has the
    /// vault key, until [`prepare_new_key`](Self::prepare_new_key) and what follows change it.
    pub fn revoke_device(&self, workspace: &mut Workspace, id: &[u8; 16]) -> Result<()> {
        let mut online = self.online(workspace)?;
        // A change that had already ended does not protect from this device, which could have received it. If this
        // fails, leaving the device out is still what matters.
        let _ = online.settle_key(&mut SyncReport::default());
        // Before asking, because this program can end before it knows the answer.
        let was_due = online.account.is_rotation_due;
        let vault = &mut online.workspace.vault;
        vault.update_sync_account(|account| account.is_rotation_due = true)?;
        let result = online.call(|client| client.revoke(id));
        // It can have worked, now or in an earlier attempt, and only the answer was lost.
        let is_gone = match &result {
            Ok(()) => Some(true),
            Err(Error::Sync(
                kryv_sync::Error::NotFound
                | kryv_sync::Error::Unreachable(_)
                | kryv_sync::Error::BadAnswer
                | kryv_sync::Error::ServerFailed,
            )) => {
                let devices = online.call(Client::devices);
                devices
                    .ok()
                    .map(|devices| devices.iter().all(|it| it.id != *id))
            }
            Err(_) => Some(false),
        };
        drop(online);
        self.keep_session(workspace)?;
        if is_gone == Some(false) && !was_due {
            let vault = &mut workspace.vault;
            vault.update_sync_account(|account| account.is_rotation_due = false)?;
        }
        match is_gone {
            Some(true) => Ok(()),
            _ => result,
        }
    }

    /// Asks the server how the user can sign in.
    pub fn ways_in(&self, workspace: &mut Workspace) -> Result<WaysIn> {
        let mut online = self.online(workspace)?;
        let info = online.info()?;
        Ok(WaysIn {
            has_github: info.providers.iter().any(|name| name == "github"),
            recovery_codes: info.recovery_codes,
            passkeys: online.call(Client::passkeys)?,
        })
    }

    /// Returns the page where the browser creates a passkey. Needs a recent sign-in.
    pub fn add_passkey(&self, workspace: &mut Workspace, name: &str) -> Result<String> {
        self.online(workspace)?
            .call(|client| client.add_passkey(name))
    }

    /// Removes a passkey. Needs a recent sign-in.
    pub fn remove_passkey(&self, workspace: &mut Workspace, id: &[u8; 16]) -> Result<()> {
        self.online(workspace)?
            .call(|client| client.remove_passkey(id))
    }

    /// Creates recovery codes, which replace the previous ones and are not shown again. They only
    /// sign in: they do not open the vault. Needs a recent sign-in.
    pub fn create_recovery_codes(&self, workspace: &mut Workspace) -> Result<Vec<SecretString>> {
        self.online(workspace)?.call(Client::create_recovery_codes)
    }

    /// Stops signing in with GitHub. Needs a recent sign-in.
    pub fn disconnect_github(&self, workspace: &mut Workspace) -> Result<()> {
        self.online(workspace)?.call(Client::disconnect_github)
    }

    /// Takes this computer out of the account. The projects stay here. Returns whether the server
    /// knows; if not, this computer keeps its place until it is removed from another one.
    pub fn sign_out(&self, workspace: &mut Workspace) -> Result<bool> {
        let account = workspace.vault.sync_account()?.ok_or(Error::NotSignedIn)?;
        if account.session.is_none() {
            return Err(Error::NotSignedIn);
        }
        let told = self
            .online(workspace)
            .and_then(|mut online| online.call(Client::sign_out));
        workspace
            .vault
            .update_sync_account(|account| account.session = None)?;
        Ok(matches!(
            told,
            Ok(()) | Err(Error::Sync(kryv_sync::Error::Revoked))
        ))
    }

    /// Deletes the account and everything that the server has. The projects stay here. Needs a
    /// recent sign-in.
    pub fn delete_account(&self, workspace: &mut Workspace) -> Result<()> {
        self.online(workspace)?.call(Client::delete_account)?;
        Ok(workspace.vault.forget_sync()?)
    }

    /// Replaces the Secret Key, or stops using one. The password has to be the one of this vault,
    /// and becomes the one of the account too.
    pub fn change_secret_key(
        &self,
        workspace: &mut Workspace,
        password: &SecretString,
        is_used: bool,
    ) -> Result<Option<SecretString>> {
        // The next vault key already has its own Secret Key.
        if workspace.vault.rotation()?.is_some_and(|it| it.is_saved) {
            return Err(kryv_vault::Error::RotationPending.into());
        }
        workspace.vault.cancel_rotation()?;
        let mut online = self.online(workspace)?;
        // After reading the account, to notice another program that changes the password.
        self.check_password_of_vault(password)?;
        let secret_key = new_secret_key(password, is_used)?;
        let id = online.account.id;
        let keys = online
            .workspace
            .vault
            .server_keys(password, secret_key.as_ref(), &id)?;
        // Whatever another computer did before, this is what the user wants now.
        let base = online.call(Client::keys)?.map_or(0, |keys| keys.version);
        let text = secret_key.map(|key| key.to_display());
        let pending = PendingKeys {
            contents: keys.to_bytes(),
            secret_key: text.clone(),
            replaced: Vec::new(),
        };
        let before = online.account.clone();
        let is_new = pending.secret_key.is_some();
        // Before sending it. If this ends halfway, the vault knows which key it was.
        let was_pending = before
            .pending_keys
            .as_ref()
            .map(|it| it.contents.as_slice());
        if !online.replace_pending(was_pending, base, Some(pending.clone()), is_new)? {
            return Err(Error::ChangedMeanwhile);
        }
        match online.put_keys(base, &pending) {
            Ok(Put::Done(version)) => online.keys_arrived(version, &pending)?,
            // It is sent again the next time, so the user needs this key and not the previous one.
            Ok(Put::Unknown(_) | Put::Earlier(_)) => {}
            Err(error) => {
                online.replace_pending(
                    Some(&pending.contents),
                    before.keys_version,
                    before.pending_keys,
                    before.is_key_unsaved,
                )?;
                return Err(error);
            }
        }
        Ok(text)
    }

    /// Proves that the user knows the password, even if the vault is unlocked.
    pub(crate) fn check_password_of_vault(&self, password: &SecretString) -> Result<()> {
        Credential::Password(password)
            .unlock(self.open_locked()?)
            .map(drop)
    }
}

/// Generates a Secret Key, unless the user prefers to rely on the password alone.
pub(crate) fn new_secret_key(password: &SecretString, is_used: bool) -> Result<Option<SecretKey>> {
    if is_used {
        return Ok(Some(SecretKey::generate()?));
    }
    // Whoever has the copy of the server can try passwords without anybody noticing.
    let strength = password_strength(password);
    if strength.score < STRONG_ALONE {
        return Err(Error::NeedsSecretKey);
    }
    Ok(None)
}

impl Online<'_> {
    /// Makes a request, with new tokens if the others have ended.
    pub(crate) fn call<T>(
        &mut self,
        request: impl Fn(&Client) -> kryv_sync::Result<T>,
    ) -> Result<T> {
        // Locking the vault also ends what is using it.
        if !self.session.exists() {
            return Err(Error::Locked);
        }
        let is_ending = self.client.tokens().access_until < unix_ms() + RENEW_BEFORE;
        if is_ending {
            self.renew()?;
        }
        let result = match request(&self.client) {
            Err(kryv_sync::Error::SessionEnded) if !is_ending => {
                self.renew()?;
                request(&self.client)
            }
            result => result,
        };
        result.map_err(|error| self.failed(error))
    }

    fn renew(&mut self) -> Result<()> {
        let tokens = self.client.renew().map_err(|error| self.failed(error))?;
        // Before using them, because that ends the old ones.
        self.workspace.vault.update_sync_account(|account| {
            if let Some(session) = &mut account.session {
                session.access = tokens.access.clone();
                session.access_until = tokens.access_until;
                session.refresh = tokens.refresh.clone();
            }
        })?;
        Ok(())
    }

    /// Forgets a session that the server does not accept, so that nothing keeps trying.
    fn failed(&mut self, error: kryv_sync::Error) -> Error {
        let is_over = matches!(
            error,
            kryv_sync::Error::Revoked | kryv_sync::Error::SessionEnded
        );
        if is_over {
            let vault = &mut self.workspace.vault;
            if let Err(error) = vault.update_sync_account(|account| account.session = None) {
                return error.into();
            }
        }
        if matches!(error, kryv_sync::Error::Rotated) {
            let vault = &mut self.workspace.vault;
            if let Err(error) = vault.update_sync_account(|account| account.is_key_changed = true) {
                return error.into();
            }
        }
        error.into()
    }

    fn info(&mut self) -> Result<AccountInfo> {
        let info = self.call(Client::account)?;
        let limits = limits(&info);
        self.account = self.workspace.vault.update_sync_account(|account| {
            account.login = info.login.clone();
            account.limits = Some(limits);
        })?;
        Ok(info)
    }

    pub(crate) fn sync(&mut self) -> Result<SyncReport> {
        let mut report = SyncReport::default();
        self.settle_key(&mut report)?;
        report.add(self.exchange()?);
        Ok(report)
    }

    /// Receives what the others did and sends what this vault did, with the key that it has.
    pub(crate) fn exchange(&mut self) -> Result<SyncReport> {
        match self.exchange_all() {
            Err(Error::Sync(kryv_sync::Error::Rotated)) => {
                self.check_generation()?;
                Err(kryv_sync::Error::Rotated.into())
            }
            result => result,
        }
    }

    /// The server uses another key. It has to be a later one: an old backup of the server, or a server that
    /// lies, is not another computer that changed it.
    fn check_generation(&mut self) -> Result<()> {
        let stored = self.call(Client::keys)?;
        if stored.is_none_or(|stored| stored.generation >= self.account.generation) {
            return Ok(());
        }
        self.account = self
            .workspace
            .vault
            .update_sync_account(|account| account.is_key_changed = false)?;
        Err(kryv_vault::Error::from(kryv_vault::Distrust::Rollback).into())
    }

    fn exchange_all(&mut self) -> Result<SyncReport> {
        let mut report = SyncReport::default();
        let info = self.info()?;
        self.send_keys(&mut report)?;
        for _ in 0..MAX_ATTEMPTS {
            if !self.receive(&mut report)? {
                continue;
            }
            if self.send(&mut report, info.limits.projects)? {
                self.workspace.vault.update_sync_account(|account| {
                    account.last_sync = Some(unix_ms());
                    // The server accepts this key, whatever it said before.
                    account.is_key_changed = false;
                })?;
                return Ok(report);
            }
        }
        Err(kryv_sync::Error::Conflict.into())
    }

    fn put_keys(&mut self, base: u64, keys: &PendingKeys) -> Result<Put> {
        let generation = self.account.generation;
        match self.call(|client| client.put_keys(base, generation, &keys.contents)) {
            Ok(version) => Ok(Put::Done(version)),
            Err(error) => Put::after(error, self.call(Client::keys), base, keys),
        }
    }

    /// Returns false, and changes nothing, if the copy that waits is not `current`: another program
    /// has changed the password in the meantime, and that has to reach the server.
    fn replace_pending(
        &mut self,
        current: Option<&[u8]>,
        version: u64,
        pending: Option<PendingKeys>,
        is_key_unsaved: bool,
    ) -> Result<bool> {
        let mut is_same = false;
        self.account = self.workspace.vault.update_sync_account(|account| {
            let now = account.pending_keys.as_ref();
            is_same = now.map(|it| it.contents.as_slice()) == current;
            if is_same {
                account.keys_version = version;
                account.pending_keys = pending;
                account.is_key_unsaved = is_key_unsaved;
            }
        })?;
        Ok(is_same)
    }

    /// The server has the copy that was waiting, so its Secret Key is the one of the account.
    fn keys_arrived(&mut self, version: u64, sent: &PendingKeys) -> Result<()> {
        self.account = self.workspace.vault.update_sync_account(|account| {
            account.keys_version = version;
            account.secret_key = sent.secret_key.clone();
            account.is_password_elsewhere = false;
            // Unless the password changed again while this was being sent.
            let pending = account.pending_keys.as_ref();
            if pending.is_some_and(|pending| pending.contents == sent.contents) {
                account.pending_keys = None;
            }
        })?;
        Ok(())
    }

    /// Sends the vault key under a new password or a new Secret Key.
    pub(crate) fn send_keys(&mut self, report: &mut SyncReport) -> Result<()> {
        let Some(keys) = self.account.pending_keys.clone() else {
            return Ok(());
        };
        let mut base = self.account.keys_version;
        let mut put = self.put_keys(base, &keys);
        if let Ok(Put::Earlier(version)) = put {
            base = version;
            self.account = self.workspace.vault.update_sync_account(|account| {
                account.keys_version = version;
                account.secret_key = keys.secret_key.clone();
            })?;
            put = self.put_keys(base, &keys);
        }
        match put {
            Ok(Put::Done(version)) => self.keys_arrived(version, &keys),
            Ok(Put::Unknown(error)) => Err(error),
            // The server says one thing and then another.
            Ok(Put::Earlier(_)) => Err(kryv_sync::Error::Conflict.into()),
            // Another computer turned it on with its own vault while this one waited.
            // The version comes from the server, so by itself it does not show that nothing was sent.
            Err(Error::Sync(kryv_sync::Error::Conflict)) if base == 0 && self.account.seq == 0 => {
                self.workspace.vault.forget_sync()?;
                Err(kryv_sync::Error::Conflict.into())
            }
            // The other computer may also have changed the Secret Key, which this one does not know,
            // so replacing its copy could leave the user without a way to open it.
            Err(Error::Sync(kryv_sync::Error::Conflict)) => {
                report.is_password_elsewhere = true;
                self.account = self.workspace.vault.update_sync_account(|account| {
                    // Another program may have changed the password in the meantime.
                    let now = account.pending_keys.as_ref();
                    if now.is_some_and(|now| now.contents == keys.contents) {
                        account.pending_keys = None;
                        account.is_key_unsaved = false;
                        // The user can miss the report, and has to do something about it.
                        account.is_password_elsewhere = true;
                    }
                })?;
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    /// Returns false if the vault changed in the meantime, so that it has to start again.
    fn receive(&mut self, report: &mut SyncReport) -> Result<bool> {
        let mut incoming = self.workspace.vault.begin_receiving()?;
        loop {
            let after = incoming.seq();
            let generation = self.account.generation;
            let page = self.call(|client| client.pull(generation, after))?;
            let page = page_for_vault(page);
            if !self.workspace.vault.receive(&mut incoming, page)? {
                break;
            }
        }
        match self.workspace.vault.finish_receiving(incoming) {
            Ok(received) => {
                report.receive(received);
                Ok(true)
            }
            Err(kryv_vault::Error::ChangedMeanwhile) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    /// Returns false if another device sent something first.
    fn send(&mut self, report: &mut SyncReport, most_projects: u32) -> Result<bool> {
        let overview = self.workspace.vault.sync_overview()?;
        let is_kept =
            |state: &ProjectSync| matches!(state, ProjectSync::Synced | ProjectSync::Pending);
        let kept = overview.projects.iter().filter(|(_, state)| is_kept(state));
        let mut room = (most_projects as usize).saturating_sub(kept.count());
        let new = overview
            .projects
            .iter()
            .filter(|(_, state)| *state == ProjectSync::New)
            .map(|(id, _)| *id);
        let new: Vec<ProjectId> = new.collect();
        let mut skip: HashSet<ProjectId> = HashSet::new();
        for id in &new {
            if room == 0 {
                skip.insert(*id);
            }
            room = room.saturating_sub(1);
        }
        loop {
            let Some(batch) = self.workspace.vault.next_batch(&skip)? else {
                break;
            };
            let count = batch.records.len();
            let push = push_for_server(&batch, self.account.generation);
            self.workspace.vault.begin_sending(&batch)?;
            let head = match self.call(|client| client.push(&push)) {
                Ok(head) => head,
                Err(Error::Sync(kryv_sync::Error::Conflict)) => return Ok(false),
                // The server counts something else, such as projects that this vault cannot see.
                Err(Error::Sync(kryv_sync::Error::TooManyProjects(_)))
                    if skip.len() < new.len() =>
                {
                    skip.extend(&new);
                    continue;
                }
                Err(Error::Sync(kryv_sync::Error::Full | kryv_sync::Error::TooManyProjects(_))) => {
                    report.is_full = true;
                    break;
                }
                Err(error) => return Err(error),
            };
            if (head.seq, head.head) != (batch.seq(), batch.head()) {
                return Err(kryv_vault::Error::from(kryv_vault::Distrust::Fork).into());
            }
            self.workspace.vault.confirm_batch(batch)?;
            report.sent += count;
        }
        report.left_out = skip
            .iter()
            .map(|id| Ok(self.workspace.project(*id)?.data.name))
            .collect::<Result<_>>()?;
        report.left_out.sort();
        Ok(true)
    }
}

impl Workspace {
    /// Describes the account of the vault, without using the network. Returns nothing if it has
    /// never had one.
    pub fn account_status(&mut self) -> Result<Option<AccountStatus>> {
        let Some(account) = self.vault.sync_account()? else {
            return Ok(None);
        };
        let overview = self.vault.sync_overview()?;
        let mut projects = Vec::with_capacity(overview.projects.len());
        for (id, state) in overview.projects {
            projects.push((id, self.project(id)?.data.name, state));
        }
        let name = |id: ProjectId| {
            let project = projects.iter().find(|(other, ..)| *other == id);
            project.map(|(_, name, _)| name.clone()).unwrap_or_default()
        };
        let too_large = overview.too_large.into_iter();
        let too_large = too_large.map(|(id, what)| (name(id), what)).collect();
        let device = account.session.as_ref().map(|session| session.device);
        Ok(Some(AccountStatus {
            too_large,
            projects,
            pending: overview.pending,
            conflicts: self.vault.sync_conflicts()?.len(),
            is_signed_in: device.is_some(),
            has_secret_key: account.next_secret_key().is_some(),
            is_key_unsaved: account.is_key_unsaved,
            is_password_pending: account.pending_keys.is_some(),
            is_password_elsewhere: account.is_password_elsewhere,
            is_key_changed: account.is_key_changed,
            is_rotation_due: account.is_rotation_due,
            key_change: self.vault.rotation()?.as_ref().map(KeyChange::of),
            last_sync: account.last_sync,
            last_change: account.last_change.map(|(at, by)| (at, Some(by) == device)),
            entitlements: account.limits.map(entitlements).unwrap_or_default(),
            server: account.server,
            login: account.login,
        }))
    }

    /// The user says that this Secret Key is written down. Until then the status of the account warns,
    /// because the program can end before showing it.
    pub fn secret_key_saved(&mut self, key: &SecretString) -> Result<()> {
        self.vault.update_sync_account(|account| {
            let next = account.next_secret_key();
            if next.is_some_and(|next| next.expose_secret() == key.expose_secret()) {
                account.is_key_unsaved = false;
            }
        })?;
        Ok(())
    }

    /// Chooses whether a project is synchronized. The change reaches the server the next time.
    pub fn set_project_synced(&mut self, id: ProjectId, is_synced: bool) -> Result<()> {
        if self.vault.sync_account()?.is_none() {
            return Err(Error::NotSignedIn);
        }
        Ok(self.vault.set_project_synced(id, is_synced)?)
    }

    /// Returns the variables that wait for the user to choose a value, oldest first.
    pub fn conflicts(&mut self) -> Result<Vec<Conflict>> {
        let conflicts = self.vault.sync_conflicts()?.into_iter();
        conflicts.map(|conflict| self.describe(conflict)).collect()
    }

    fn describe(&mut self, conflict: SyncConflict) -> Result<Conflict> {
        let SyncConflict {
            theirs,
            mine,
            found_at,
        } = conflict;
        let file = self.vault.env_files().get(theirs.env_file_id)?;
        Ok(Conflict {
            id: theirs.id,
            project: self.project(file.project_id)?.data.name,
            file: file.data.path,
            found_at,
            mine,
            theirs: theirs.data,
        })
    }

    /// Keeps the value of this computer or the one of the other. The one that is not chosen stays in
    /// the history of the variable.
    pub fn resolve_conflict(&mut self, id: VariableId, keep_mine: bool) -> Result<()> {
        Ok(self.vault.resolve_sync_conflict(id, keep_mine)?)
    }
}

/// Writes what the user needs in another computer, to print it or keep it somewhere safe. The file
/// has the Secret Key, so it must not exist and only the user can read it.
pub fn save_recovery_kit(
    path: &Path,
    server: &str,
    login: &str,
    secret_key: &SecretString,
) -> Result<()> {
    check_recovery_kit(path)?;
    let text = recovery_kit(server, login, secret_key);
    let mut file = kryv_platform::create_private(path)?;
    file.write_all(text.expose_secret().as_bytes())?;
    Ok(file.sync_all()?)
}

/// Fails if the recovery kit cannot go in that file: because it exists, or because git would commit it.
/// It is asked before creating the Secret Key.
pub fn check_recovery_kit(path: &Path) -> Result<()> {
    if path.try_exists()? {
        return Err(io::Error::from(io::ErrorKind::AlreadyExists).into());
    }
    crate::sync::check_ignored(&std::path::absolute(path)?)
}

/// The text of the recovery kit. It has neither the password nor the recovery key, because a paper
/// with everything would be enough for whoever finds it.
pub fn recovery_kit(server: &str, login: &str, secret_key: &SecretString) -> SecretString {
    SecretString::from(format!(
        "KRYV RECOVERY KIT\r\n\
         \r\n\
         You need this to open your vault in another computer.\r\n\
         \r\n\
         Server:      {server}\r\n\
         Account:     {login}\r\n\
         Secret Key:  {}\r\n\
         \r\n\
         In the new computer:\r\n\
         1. Install Kryv and sign in with the same account (kryv login).\r\n\
         2. Write your master password, which is not here.\r\n\
         3. Write the Secret Key.\r\n\
         \r\n\
         Print this file, or keep it in another place, and then delete it from this\r\n\
         computer. Your recovery key, from when you created the vault, also opens it if\r\n\
         you lose the password or this Secret Key. Nobody else can help you, not even\r\n\
         whoever runs the server.\r\n",
        secret_key.expose_secret()
    ))
}

pub(crate) fn limits(info: &AccountInfo) -> kryv_vault::Limits {
    kryv_vault::Limits {
        plan: info.plan.clone(),
        projects: info.limits.projects,
        devices: info.limits.devices,
        history_days: info.limits.history_days,
    }
}

fn entitlements(limits: kryv_vault::Limits) -> Entitlements {
    Entitlements {
        plan: match limits.plan.as_str() {
            "free" => Plan::Free,
            _ => Plan::Paid,
        },
        projects: Limit::AtMost(limits.projects),
        devices: Limit::AtMost(limits.devices),
        history_days: Limit::AtMost(limits.history_days),
    }
}

pub(crate) fn page_for_vault(page: kryv_sync::Page) -> kryv_vault::Page {
    kryv_vault::Page {
        links: page
            .links
            .into_iter()
            .map(|it| kryv_vault::RawLink {
                seq: it.seq,
                link: it.link,
                code: it.code,
            })
            .collect(),
        records: page
            .records
            .into_iter()
            .map(|it| kryv_vault::RawRecord {
                id: it.id,
                rev: it.rev,
                payload: it.payload,
            })
            .collect(),
        seq: page.seq,
        head: page.head,
        more: page.more,
    }
}

pub(crate) fn push_for_server(batch: &Batch, generation: u64) -> kryv_sync::Push {
    kryv_sync::Push {
        generation,
        previous: batch.previous,
        link: batch.link.clone(),
        code: batch.code,
        records: batch
            .records
            .iter()
            .map(|it| kryv_sync::Change {
                id: it.id,
                project: it.project,
                base: it.base,
                deleted: it.is_deleted,
                history: it.is_history,
                payload: it.payload.clone(),
            })
            .collect(),
    }
}

/// Whether what the server keeps is of this vault, or of another one.
pub(crate) fn read_keys(stored: &kryv_sync::StoredKeys) -> Result<ServerKeys> {
    Ok(ServerKeys::from_bytes(&stored.contents)?)
}

pub(crate) fn unix_ms() -> i64 {
    i64::try_from(now_ms()).unwrap_or(i64::MAX)
}
