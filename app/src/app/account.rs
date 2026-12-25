//! What the interface can do with the account of a server. Until the user signs in, nothing here
//! touches the network. Requests can take long, so none of them runs while `inner` is locked.

use std::env;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use kryv_core::{
    Access, AccountProof, Cancel, Error, Kryv, NewSecrets, NextStep, Provider, SecretKey, SignIn,
    SyncError, SyncReport, VaultError, save_recovery_kit,
};
use secrecy::{ExposeSecret, SecretString};

use super::{App, Event, Inner, parse_recovery};
use crate::error::{Failure, Result};
use crate::input::{JoinProof, Method};
use crate::output::{
    AccountView, ConflictView, DeviceView, JoinedView, NextView, WaysInView, device_id,
    parse_device_id,
};

/// How often the vault asks the server for changes.
const SYNC_EVERY: Duration = Duration::from_secs(5 * 60);
/// How soon a change is sent, so that several in a row travel together.
const SYNC_SOON: Duration = Duration::from_secs(5);
/// Longest address of a server accepted, in bytes.
const MAX_SERVER: usize = 512;
/// Longest name of a passkey accepted, in bytes. The server accepts 64 characters.
const MAX_NAME: usize = 256;

/// What the user is doing with the account.
#[derive(Default)]
pub(super) struct AccountState {
    /// Changes when the user cancels or the vault is locked. Whatever was started before does not
    /// leave anything here.
    turn: u64,
    /// Ends the wait for the browser.
    waiting: Option<Cancel>,
    /// Signed in, but the plan has no room for this computer.
    full: Option<SignIn>,
    /// Signed in, and waiting for the user to say what to do.
    access: Option<Access>,
    /// The Secret Key that is on the screen, to write the recovery kit.
    new_key: Option<NewKey>,
    /// What the last synchronization said.
    report: Option<SyncReport>,
    /// Why the last synchronization failed.
    problem: Option<String>,
}

struct NewKey {
    server: String,
    login: String,
    key: SecretString,
}

impl AccountState {
    /// Forgets everything. What it returns can use the network when it is dropped, to give back the
    /// place that this computer took in the account.
    #[must_use]
    pub(super) fn reset(&mut self) -> Self {
        if let Some(waiting) = &self.waiting {
            waiting.cancel();
        }
        let turn = self.turn + 1;
        std::mem::replace(
            self,
            Self {
                turn,
                ..Self::default()
            },
        )
    }
}

impl App {
    /// Describes the account of the vault, without using the network.
    pub fn account(&self) -> Result<Option<AccountView>> {
        let inner = self.inner();
        let status = self.peek(&inner)?.account_status()?;
        let AccountState {
            report, problem, ..
        } = &inner.account;
        Ok(status.map(|status| AccountView::new(status, report.as_ref(), problem.clone())))
    }

    /// Opens the browser for the user to sign in, and waits. `again` is only to prove who the user
    /// is, in the account that the vault already has.
    pub fn sign_in(&self, server: &str, method: Method, again: bool) -> Result<NextView> {
        if server.len() > MAX_SERVER {
            return Err(Failure::invalid("server"));
        }
        let provider = match method {
            Method::Github => Provider::GitHub,
            Method::Passkey => Provider::Passkey,
            Method::RecoveryCode => Provider::Recovery,
        };
        let cancel = Cancel::default();
        let (kryv, workspace, turn) = {
            let mut inner = self.inner();
            // Fails before opening the browser if the vault is locked.
            let workspace = match inner.kryv.exists()? {
                true => Some(self.open(&inner)?),
                false => None,
            };
            self.abandon(&mut inner);
            inner.account.waiting = Some(cancel.clone());
            (Arc::clone(&inner.kryv), workspace, inner.account.turn)
        };
        let name = computer_name();
        let mut sign_in = match workspace.filter(|_| again) {
            Some(workspace) => kryv.sign_in_again(&workspace, provider, &name)?,
            None => kryv.sign_in(server, provider, &name)?,
        };
        (self.browse)(sign_in.url()).map_err(Error::from)?;
        sign_in.wait(&cancel)?;
        self.finish(&kryv, sign_in, None, turn)
    }

    /// Stops waiting for the browser, or forgets an account that the user signed in to but does not
    /// want to use.
    pub fn cancel_sign_in(&self) {
        self.abandon(&mut self.inner());
    }

    /// Takes a device out of the account to make room for this one.
    pub fn replace_device(&self, device: &str) -> Result<NextView> {
        let device = parse_device_id(device)?;
        let (kryv, sign_in, turn) = {
            let mut inner = self.inner();
            let sign_in = inner.account.full.take().ok_or_else(Failure::stale)?;
            (Arc::clone(&inner.kryv), sign_in, inner.account.turn)
        };
        self.finish(&kryv, sign_in, Some(&device), turn)
    }

    /// Changes the state of the account, unless the user cancelled or locked the vault since `turn`.
    fn keep(&self, turn: u64, change: impl FnOnce(&mut AccountState)) -> Result<()> {
        // What `change` holds uses the network when it is dropped, and by then nothing is locked.
        let mut inner = self.inner();
        if inner.account.turn != turn {
            drop(inner);
            return Err(Error::Sync(SyncError::Cancelled).into());
        }
        change(&mut inner.account);
        Ok(())
    }

    fn finish(
        &self,
        kryv: &Kryv,
        sign_in: SignIn,
        replace: Option<&[u8; 16]>,
        turn: u64,
    ) -> Result<NextView> {
        let access = match sign_in.finish(replace) {
            Err(Error::Sync(SyncError::TooManyDevices { most, devices })) => {
                self.keep(turn, |account| account.full = Some(sign_in))?;
                return Ok(NextView::full(most, devices));
            }
            access => access?,
        };
        let step = kryv.next_step(&access)?;
        let (server, login) = (access.server().to_owned(), access.login().to_owned());
        match step {
            NextStep::Reconnect => {
                self.keep(turn, |_| ())?;
                let mut workspace = self.open(&self.inner())?;
                kryv.reconnect(&mut workspace, access)?;
                self.sync_soon();
                Ok(NextView::Connected)
            }
            NextStep::TurnOn => {
                self.keep(turn, |account| account.access = Some(access))?;
                Ok(NextView::TurnOn { server, login })
            }
            NextStep::Join {
                needs_secret_key,
                replaces,
            } => {
                self.keep(turn, |account| account.access = Some(access))?;
                Ok(NextView::Join {
                    server,
                    login,
                    needs_secret_key,
                    replaces,
                })
            }
        }
    }

    /// Makes this vault the one of the account. Returns the Secret Key, which cannot be shown again.
    pub fn turn_on_sync(
        &self,
        password: &SecretString,
        uses_secret_key: bool,
    ) -> Result<Option<SecretString>> {
        let (kryv, mut workspace, mut access, turn) = {
            let mut inner = self.inner();
            let workspace = self.open(&inner)?;
            let access = inner.account.access.take().ok_or_else(Failure::stale)?;
            (
                Arc::clone(&inner.kryv),
                workspace,
                access,
                inner.account.turn,
            )
        };
        let turned_on = kryv.turn_on(&mut workspace, &mut access, password, uses_secret_key);
        match turned_on {
            Ok(key) => {
                // It is already the key of the account, so the user has to see it in any case.
                let _ = self.keep(turn, |account| account.keep_key(&access, key.as_ref()));
                self.sync_soon();
                Ok(key)
            }
            Err(error) => {
                // A wrong password does not mean going through the browser again.
                let _ = self.keep(turn, |account| account.access = Some(access));
                Err(error.into())
            }
        }
    }

    /// Brings the vault of the account here. It replaces the one that is here only if `replace`.
    pub fn join_account(&self, proof: JoinProof, replace: bool) -> Result<JoinedView> {
        let proof = match proof {
            JoinProof::Password {
                password,
                secret_key,
                is_without_secret_key,
            } => AccountProof::Password {
                password: password.0,
                // A typo is a wrong key like any other.
                secret_key: secret_key
                    .map(|text| SecretKey::parse(text.0.expose_secret()))
                    .transpose()
                    .map_err(|_| Error::WrongAccountSecret)?,
                is_without_secret_key,
            },
            JoinProof::Recovery {
                recovery,
                new_password,
            } => AccountProof::Recovery {
                recovery: parse_recovery(&recovery.0).map_err(|_| Error::WrongAccountSecret)?,
                new_password: new_password.0,
            },
        };
        let (kryv, mut access, turn) = {
            let mut inner = self.inner();
            let access = inner.account.access.take().ok_or_else(Failure::stale)?;
            (Arc::clone(&inner.kryv), access, inner.account.turn)
        };
        // Meanwhile, the user can lock the vault that is here.
        let arrival = match kryv.prepare_join(&mut access, &proof, replace) {
            Ok(arrival) => arrival,
            Err(error) => {
                let _ = self.keep(turn, |account| account.access = Some(access));
                return Err(error.into());
            }
        };
        let mut inner = self.inner();
        let is_cancelled = inner.account.turn != turn;
        // Once the account changed there is no way back, and the user needs the new key.
        if is_cancelled && arrival.is_new() && !arrival.has_new_key() {
            drop(inner);
            return Err(Error::Sync(SyncError::Cancelled).into());
        }
        // Nothing else may have the vault open while another one takes its place.
        inner.watcher = None;
        let joined = match kryv.finish_join(&mut access, arrival) {
            Ok(joined) => joined,
            Err(error) => {
                if !is_cancelled {
                    inner.account.access = Some(access);
                }
                if inner.kryv.peek().is_ok() {
                    self.watch(&mut inner)?;
                }
                return Err(error.into());
            }
        };
        self.forget(&mut inner);
        if is_cancelled {
            kryv.lock()?;
            return Ok(JoinedView::new(joined));
        }
        inner.account.keep_key(&access, joined.secret_key.as_ref());
        self.auto_lock.start(inner.kryv.session_length());
        self.sync_soon();
        self.watch(&mut inner)?;
        Ok(JoinedView::new(joined))
    }

    /// Saves what the user needs in another computer, while the Secret Key is on the screen.
    pub fn save_kit(&self, target: &Path) -> Result<()> {
        let inner = self.inner();
        self.peek(&inner)?;
        let new_key = inner.account.new_key.as_ref();
        let NewKey { server, login, key } = new_key.ok_or_else(Failure::stale)?;
        save_recovery_kit(target, server, login, key)?;
        Ok(())
    }

    /// The user says that the Secret Key is safe.
    pub fn forget_new_key(&self) {
        let mut inner = self.inner();
        // If the vault was locked meanwhile, the account keeps asking about it.
        if let Some(new) = inner.account.new_key.take()
            && let Ok(mut workspace) = self.open(&inner)
        {
            let _ = workspace.secret_key_saved(&new.key);
        }
    }

    /// Replaces the Secret Key of the account, or stops using one.
    pub fn change_secret_key(
        &self,
        password: &SecretString,
        is_used: bool,
    ) -> Result<Option<SecretString>> {
        let turn = self.inner().account.turn;
        let (kryv, mut workspace) = self.connection()?;
        let status = workspace.account_status()?.ok_or(Error::NotSignedIn)?;
        let key = kryv.change_secret_key(&mut workspace, password, is_used)?;
        let new_key = key.clone().map(|key| NewKey {
            server: status.server,
            login: status.login,
            key,
        });
        // The user has to see the new key in any case.
        let _ = self.keep(turn, |account| {
            account.new_key = new_key;
        });
        Ok(key)
    }

    /// Creates a new vault key. Returns the Secret Key and the recovery key that come with it, and changes
    /// nothing until the user says that they are safe.
    pub fn prepare_new_key(&self, password: &SecretString) -> Result<NewSecrets> {
        let turn = self.inner().account.turn;
        let (kryv, mut workspace) = self.connection()?;
        let status = workspace.account_status()?.ok_or(Error::NotSignedIn)?;
        let secrets = kryv.prepare_new_key(&mut workspace, password)?;
        let key = secrets.secret_key.clone();
        self.keep(turn, |account| {
            account.new_key = Some(NewKey {
                server: status.server,
                login: status.login,
                key,
            });
        })?;
        Ok(secrets)
    }

    /// The user says that the new Secret Key and the new recovery key are safe.
    pub fn confirm_new_key(&self) -> Result<()> {
        let (kryv, mut workspace) = self.connection()?;
        kryv.new_key_saved(&mut workspace)?;
        self.inner().account.new_key = None;
        Ok(())
    }

    /// Forgets the new vault key, unless the server was already asked to use it.
    pub fn cancel_new_key(&self) -> Result<()> {
        let (kryv, mut workspace) = self.connection()?;
        self.inner().account.new_key = None;
        Ok(kryv.cancel_new_key(&mut workspace)?)
    }

    /// Encrypts everything again with the new vault key, in the server and here.
    pub fn finish_new_key(&self) -> Result<()> {
        let (kryv, mut workspace) = self.connection()?;
        let result = kryv.finish_new_key(&mut workspace);
        drop(workspace);
        self.key_changed(result)
    }

    /// Receives the vault key that another computer put in the account.
    pub fn accept_new_key(
        &self,
        password: &SecretString,
        secret_key: Option<&SecretString>,
    ) -> Result<()> {
        // A typo is a wrong key like any other.
        let secret_key = secret_key
            .map(|text| SecretKey::parse(text.expose_secret()))
            .transpose()
            .map_err(|_| Error::WrongAccountSecret)?;
        let (kryv, mut workspace) = self.connection()?;
        let result = kryv.accept_new_key(
            &mut workspace,
            password,
            secret_key.as_ref(),
            secret_key.is_none(),
        );
        drop(workspace);
        self.key_changed(result)
    }

    /// A failure here is for the user who asked, and not a problem of the synchronization.
    fn key_changed(&self, result: kryv_core::Result<SyncReport>) -> Result<()> {
        if result.is_ok() {
            self.synchronized(&result);
            self.sync_soon();
        }
        result?;
        Ok(())
    }

    /// Exchanges changes with the server now.
    pub fn synchronize(&self) -> Result<()> {
        let (kryv, mut workspace) = self.connection()?;
        let result = kryv.sync(&mut workspace);
        drop(workspace);
        self.synchronized(&result);
        self.auto_sync.start(SYNC_EVERY);
        result?;
        Ok(())
    }

    /// Synchronizes without the user asking, which does not renew the session. Returns when to do it
    /// again.
    pub(super) fn synchronize_quietly(&self) -> Option<Duration> {
        let kryv = Arc::clone(&self.inner().kryv);
        let (mut workspace, _) = kryv.peek().ok()?;
        let result = kryv.sync(&mut workspace);
        drop(workspace);
        let next = match &result {
            // Without an account there is nothing to do, and nothing to say.
            Err(Error::NotSignedIn | Error::Locked | Error::SessionExpired) => return None,
            Err(Error::Sync(SyncError::Revoked | SyncError::SessionEnded)) => None,
            Err(Error::Sync(SyncError::SlowDown(seconds))) => {
                Some(SYNC_EVERY.max(Duration::from_secs(*seconds)))
            }
            _ => Some(SYNC_EVERY),
        };
        self.synchronized(&result);
        next
    }

    fn synchronized(&self, result: &kryv_core::Result<SyncReport>) {
        let mut inner = self.inner();
        match result {
            Ok(report) => {
                let mut report = report.clone();
                let previous = inner.account.report.as_ref();
                report.replaced += previous.map_or(0, |previous| previous.replaced);
                let earlier = previous.map(|previous| previous.not_restored.clone());
                report.not_restored.extend(earlier.unwrap_or_default());
                inner.account.report = Some(report);
                inner.account.problem = None;
            }
            // The second one means that the vault key changed while this was synchronizing.
            Err(Error::Locked | Error::Vault(VaultError::KeyChanged)) => return,
            Err(error) => inner.account.problem = Some(Failure::text(error)),
        }
        drop(inner);
        (self.notify)(Event::Synchronized);
    }

    /// Sends a change in a moment, if there is an account.
    pub(super) fn sync_soon(&self) {
        self.auto_sync.start(SYNC_SOON);
    }

    /// Asks the server for the computers of the account.
    pub fn devices(&self) -> Result<Vec<DeviceView>> {
        let (kryv, mut workspace) = self.connection()?;
        let devices = kryv.devices(&mut workspace)?.into_iter();
        Ok(devices
            .map(|device| DeviceView {
                id: device_id(&device.id),
                name: device.name,
                seen: device.seen,
                is_current: device.is_current,
            })
            .collect())
    }

    /// Takes another computer out of the account.
    pub fn revoke_device(&self, device: &str) -> Result<()> {
        let device = parse_device_id(device)?;
        let (kryv, mut workspace) = self.connection()?;
        Ok(kryv.revoke_device(&mut workspace, &device)?)
    }

    /// Asks the server how the user can sign in.
    pub fn ways_in(&self) -> Result<WaysInView> {
        let (kryv, mut workspace) = self.connection()?;
        Ok(kryv.ways_in(&mut workspace)?.into())
    }

    /// Opens the page where the browser creates a passkey.
    pub fn add_passkey(&self, name: &str) -> Result<()> {
        if name.trim().is_empty() || name.len() > MAX_NAME {
            return Err(Failure::invalid("name"));
        }
        let (kryv, mut workspace) = self.connection()?;
        let page = kryv.add_passkey(&mut workspace, name.trim())?;
        Ok((self.browse)(&page).map_err(Error::from)?)
    }

    /// Removes a passkey.
    pub fn remove_passkey(&self, passkey: &str) -> Result<()> {
        let passkey = parse_device_id(passkey)?;
        let (kryv, mut workspace) = self.connection()?;
        Ok(kryv.remove_passkey(&mut workspace, &passkey)?)
    }

    /// Creates recovery codes, which cannot be shown again.
    pub fn create_recovery_codes(&self) -> Result<Vec<SecretString>> {
        let (kryv, mut workspace) = self.connection()?;
        Ok(kryv.create_recovery_codes(&mut workspace)?)
    }

    /// Stops signing in with GitHub.
    pub fn disconnect_github(&self) -> Result<()> {
        let (kryv, mut workspace) = self.connection()?;
        Ok(kryv.disconnect_github(&mut workspace)?)
    }

    /// Takes this computer out of the account. Returns whether the server knows.
    pub fn sign_out(&self) -> Result<bool> {
        let (kryv, mut workspace) = self.connection()?;
        let is_known = kryv.sign_out(&mut workspace)?;
        self.auto_sync.stop();
        self.inner().account.problem = None;
        Ok(is_known)
    }

    /// Deletes the account with everything that the server has.
    pub fn delete_account(&self) -> Result<()> {
        let (kryv, mut workspace) = self.connection()?;
        kryv.delete_account(&mut workspace)?;
        self.auto_sync.stop();
        self.abandon(&mut self.inner());
        Ok(())
    }

    /// Chooses whether a project is synchronized.
    pub fn set_synchronized(&self, project: &str, is_synced: bool) -> Result<()> {
        let id = project.parse()?;
        self.open(&self.inner())?
            .set_project_synced(id, is_synced)?;
        self.sync_soon();
        Ok(())
    }

    /// Lists the variables that changed here and in another computer, without their values.
    pub fn conflicts(&self) -> Result<Vec<ConflictView>> {
        let conflicts = self.peek(&self.inner())?.conflicts()?;
        Ok(conflicts.into_iter().map(Into::into).collect())
    }

    /// Returns one of the two values of a conflict for the user to see.
    pub fn reveal_conflict(&self, variable: &str, is_mine: bool) -> Result<SecretString> {
        let id = variable.parse()?;
        let conflicts = self.open(&self.inner())?.conflicts()?;
        let conflict = conflicts.into_iter().find(|conflict| conflict.id == id);
        let conflict = conflict.ok_or_else(Failure::stale)?;
        let data = if is_mine {
            conflict.mine
        } else {
            conflict.theirs
        };
        Ok(data.value)
    }

    /// Chooses the value of a variable. The other one stays in its history.
    pub fn resolve_conflict(&self, variable: &str, keep_mine: bool) -> Result<()> {
        let id = variable.parse()?;
        self.open(&self.inner())?.resolve_conflict(id, keep_mine)?;
        self.sync_soon();
        Ok(())
    }

    /// The vault, for a request that the user asked for.
    fn connection(&self) -> Result<(Arc<Kryv>, kryv_core::Workspace)> {
        let inner = self.inner();
        let workspace = self.open(&inner)?;
        Ok((Arc::clone(&inner.kryv), workspace))
    }

    /// Forgets a sign-in that leads to nothing, without waiting for the server.
    pub(super) fn abandon(&self, inner: &mut Inner) {
        let old = inner.account.reset();
        if old.access.is_some() {
            std::thread::spawn(move || drop(old));
        }
    }
}

impl AccountState {
    fn keep_key(&mut self, access: &Access, key: Option<&SecretString>) {
        self.new_key = key.map(|key| NewKey {
            server: access.server().to_owned(),
            login: access.login().to_owned(),
            key: key.clone(),
        });
    }
}

fn computer_name() -> String {
    let variable = if cfg!(windows) {
        "COMPUTERNAME"
    } else {
        "HOSTNAME"
    };
    env::var(variable).unwrap_or_default()
}
