//! Changing the vault key of an account, which is what leaves out for good a device that was removed: it
//! keeps what it had, and cannot read anything that comes later.

use std::time::Duration;

use kryv_crypto::{RecoveryKey, SecretKey, ServerKeys};
use kryv_sync::Client;
use kryv_vault::{Adoption, NewSecrets, Swap};
use secrecy::{ExposeSecret, SecretString};

use crate::account::{
    MAX_ATTEMPTS, Online, SyncReport, page_for_vault, push_for_server, read_keys,
};
use crate::home::check_password;
use crate::{Error, Kryv, Result, Workspace};

/// How many times in a row a large vault waits for the server, and for how many seconds at most. Usually it is
/// one second.
const MOST_WAITS: usize = 5;
const LONGEST_WAIT: u64 = 15;

/// Where a change of the vault key is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyChange {
    /// There are new secrets, and the user has not said that they are saved.
    Prepared,
    /// They are saved, and the server does not have the new key yet.
    Saved,
    /// The server was asked to use it, and this computer does not know the answer.
    Sent,
}

impl KeyChange {
    pub(crate) fn of(secrets: &NewSecrets) -> Self {
        match (secrets.is_sent, secrets.is_saved) {
            (true, _) => Self::Sent,
            (false, true) => Self::Saved,
            (false, false) => Self::Prepared,
        }
    }
}

impl Kryv {
    /// Creates a new vault key with its Secret Key and its recovery key, which the user has to save before
    /// anything changes. If they were created already, returns the same ones. The password has to be the
    /// one of this vault.
    ///
    /// Fails if another computer changed the key, which has to be received first. If it changed the password or the
    /// Secret Key, fails only once, because the user has to know that the one of this computer takes its place.
    pub fn prepare_new_key(
        &self,
        workspace: &mut Workspace,
        password: &SecretString,
    ) -> Result<NewSecrets> {
        let account = workspace.vault.sync_account()?.ok_or(Error::NotSignedIn)?;
        if account.session.is_none() {
            return Err(Error::NotSignedIn);
        }
        if account.is_key_changed {
            return Err(kryv_sync::Error::Rotated.into());
        }
        self.look_for_new_key(workspace)?;
        Ok(workspace.vault.prepare_rotation(password)?)
    }

    /// Asks the server whether another computer changed the key, the password or the Secret Key, and fails with
    /// [`Rotated`](kryv_sync::Error::Rotated) or with [`PasswordElsewhere`](Error::PasswordElsewhere). The second
    /// one only the first time.
    pub fn look_for_new_key(&self, workspace: &mut Workspace) -> Result<()> {
        // The server may already have the one of this computer.
        if workspace.vault.rotation()?.is_some_and(|it| it.is_sent) {
            return Ok(());
        }
        let mut online = self.online(workspace)?;
        let is_known = online.account.is_password_elsewhere;
        // Its version changes when what this computer had not sent arrives.
        online.send_keys(&mut SyncReport::default())?;
        online.check_password(is_known).map(drop)
    }

    /// The user has the new secrets, so the change can go on.
    pub fn new_key_saved(&self, workspace: &mut Workspace) -> Result<()> {
        Ok(workspace.vault.confirm_rotation()?)
    }

    /// Forgets the new secrets, and everything stays as it was. It is too late once the server was asked.
    pub fn cancel_new_key(&self, workspace: &mut Workspace) -> Result<()> {
        Ok(workspace.vault.cancel_rotation()?)
    }

    /// Encrypts everything again, in the server and here. Needs a recent sign-in. If it fails, calling it
    /// again continues, and so does the next synchronization if the server had already changed.
    pub fn finish_new_key(&self, workspace: &mut Workspace) -> Result<SyncReport> {
        let result = self.online(workspace)?.change_key();
        self.keep_session(workspace)?;
        result
    }

    /// Receives the vault key that another device put in the account. From then on, this vault opens with
    /// the password of the account.
    pub fn accept_new_key(
        &self,
        workspace: &mut Workspace,
        password: &SecretString,
        secret_key: Option<&SecretKey>,
        is_without_secret_key: bool,
    ) -> Result<SyncReport> {
        let mut online = self.online(workspace)?;
        let result = online.accept_key(password, secret_key, is_without_secret_key);
        drop(online);
        self.keep_session(workspace)?;
        result
    }

    /// Like [`accept_new_key`](Self::accept_new_key), for a user who has the new recovery key and not the new
    /// Secret Key. The account gets this password and another Secret Key, which is returned to show it.
    pub fn accept_new_key_with_recovery(
        &self,
        workspace: &mut Workspace,
        recovery: &RecoveryKey,
        new_password: &SecretString,
    ) -> Result<(SyncReport, Option<SecretString>)> {
        check_password(new_password)?;
        let mut online = self.online(workspace)?;
        let result = online.accept_key_with_recovery(recovery, new_password);
        drop(online);
        self.keep_session(workspace)?;
        result
    }

    /// A session opens only the key that it was made for.
    pub(crate) fn keep_session(&self, workspace: &Workspace) -> Result<()> {
        // Unless the user locked it in the meantime.
        if !self.has_session()? {
            return Ok(());
        }
        match self.peek() {
            Err(Error::Locked) => self.start_session(&workspace.vault),
            _ => Ok(()),
        }
    }
}

impl Online<'_> {
    fn change_key(&mut self) -> Result<SyncReport> {
        let mut report = SyncReport::default();
        let secrets = self.workspace.vault.rotation()?;
        if !secrets.is_some_and(|secrets| secrets.is_saved) {
            return Err(kryv_vault::Error::RotationPending.into());
        }
        let is_known = self.account.is_password_elsewhere;
        for _ in 0..MAX_ATTEMPTS {
            if self.settle_key(&mut report)? {
                return Ok(report);
            }
            if self.workspace.vault.rotation()?.is_none() {
                return Err(kryv_sync::Error::Rotated.into());
            }
            // The new contents have to include whatever the others have sent.
            report.add(self.exchange()?);
            let generation = self.account.generation;
            // Or the password that somebody chose in another computer would silently stop working.
            let base = self.check_password(is_known)?;
            let id = match self.call(|client| client.start_rotation(generation)) {
                Ok(id) => id,
                Err(Error::Sync(kryv_sync::Error::Rotated)) if self.is_key_sent()? => continue,
                Err(error) => return Err(error),
            };
            // Only now is it certain that an earlier attempt will not arrive.
            self.workspace.vault.reopen_rotation()?;
            let Some(swap) = self.upload(&id, generation + 1, &mut report)? else {
                continue;
            };
            let commit = |client: &Client| {
                client.commit_rotation(&kryv_sync::Commit {
                    rotation: id,
                    replaced: swap.replaced,
                    head: swap.head,
                    keys: kryv_sync::NewKeys {
                        base,
                        contents: swap.contents.clone(),
                    },
                })
            };
            match self.call(commit) {
                Ok(done) if done.generation == generation + 1 => {
                    let adoption = self.workspace.vault.adopt_own()?;
                    self.adopt(adoption, done.generation, done.version, &mut report)?;
                    return Ok(report);
                }
                Ok(_) => return Err(kryv_sync::Error::BadAnswer.into()),
                Err(Error::Sync(kryv_sync::Error::Conflict | kryv_sync::Error::NotFound)) => {}
                // It may have arrived, and then there is nothing left to send.
                Err(error) => match self.settle_key(&mut report) {
                    Ok(true) => return Ok(report),
                    _ => return Err(error),
                },
            }
        }
        Err(kryv_sync::Error::Conflict.into())
    }

    /// Returns the version of the keys of the account. Fails if they are not the ones that this computer knows,
    /// unless the user already knew it.
    fn check_password(&mut self, is_known: bool) -> Result<u64> {
        let stored = self.call(Client::keys)?;
        let Some(stored) = stored else { return Ok(0) };
        if stored.generation > self.account.generation {
            self.account = self
                .workspace
                .vault
                .update_sync_account(|account| account.is_key_changed = true)?;
            return Err(kryv_sync::Error::Rotated.into());
        }
        if stored.generation < self.account.generation {
            return Err(kryv_vault::Error::from(kryv_vault::Distrust::Rollback).into());
        }
        let is_elsewhere =
            self.account.is_password_elsewhere || stored.version != self.account.keys_version;
        if is_elsewhere && !is_known {
            self.account = self
                .workspace
                .vault
                .update_sync_account(|account| account.is_password_elsewhere = true)?;
            return Err(Error::PasswordElsewhere);
        }
        Ok(stored.version)
    }

    /// Sends everything under the new key. Returns nothing if another attempt took its place.
    fn upload(
        &mut self,
        id: &[u8; 16],
        generation: u64,
        report: &mut SyncReport,
    ) -> Result<Option<Swap>> {
        let mut upload = self.workspace.vault.begin_upload()?;
        while let Some(batch) = self.workspace.vault.next_upload(&mut upload)? {
            let push = push_for_server(&batch, generation);
            match self.push_patiently(id, &push) {
                Ok(head) if (head.seq, head.head) == (batch.seq(), batch.head()) => {
                    upload.accept(batch);
                }
                Ok(_) => return Err(kryv_vault::Error::from(kryv_vault::Distrust::Fork).into()),
                Err(Error::Sync(kryv_sync::Error::NotFound | kryv_sync::Error::Conflict)) => {
                    return Ok(None);
                }
                Err(Error::Sync(kryv_sync::Error::Full)) if upload.leave_out_history(batch) => {
                    report.is_full = true;
                }
                Err(error) => return Err(error),
            }
        }
        Ok(Some(self.workspace.vault.finish_upload(upload)?))
    }

    /// A large vault is more than what the server accepts at once, and starting again would never end.
    fn push_patiently(&mut self, id: &[u8; 16], push: &kryv_sync::Push) -> Result<kryv_sync::Head> {
        for _ in 0..MOST_WAITS {
            match self.call(|client| client.push_rotation(id, push)) {
                Err(Error::Sync(kryv_sync::Error::SlowDown(seconds)))
                    if seconds <= LONGEST_WAIT =>
                {
                    std::thread::sleep(Duration::from_secs(seconds));
                }
                result => return result,
            }
        }
        self.call(|client| client.push_rotation(id, push))
    }

    fn is_key_sent(&self) -> Result<bool> {
        let secrets = self.workspace.vault.rotation()?;
        Ok(secrets.is_some_and(|secrets| secrets.is_sent))
    }

    /// If the server already uses the key that this computer sent, so does this computer from now on. If it uses
    /// another one, the change of this computer is over.
    pub(crate) fn settle_key(&mut self, report: &mut SyncReport) -> Result<bool> {
        if !self.is_key_sent()? {
            return Ok(false);
        }
        let Some(stored) = self.call(Client::keys)? else {
            return Ok(false);
        };
        let vault = &self.workspace.vault;
        if stored.generation <= self.account.generation {
            return Ok(false);
        }
        if !vault.is_next_key(&stored.contents)? {
            // Another device was first, or changed the copy of the server after receiving this key.
            self.workspace.vault.lose_rotation()?;
            return Ok(false);
        }
        let adoption = vault.adopt_own()?;
        self.adopt(adoption, stored.generation, stored.version, report)?;
        Ok(true)
    }

    fn accept_key(
        &mut self,
        password: &SecretString,
        secret_key: Option<&SecretKey>,
        is_without_secret_key: bool,
    ) -> Result<SyncReport> {
        let mut report = SyncReport::default();
        if self.settle_key(&mut report)? {
            return Ok(report);
        }
        let (stored, keys) = self.next_keys()?;
        if !keys.needs_secret_key() && !is_without_secret_key {
            return Err(Error::UnexpectedlyNoSecretKey);
        }
        // A new vault key always comes with a new Secret Key. The computer that was removed knows the previous
        // one and the password, so it could offer a key of its own with them.
        let typed = secret_key.map(SecretKey::to_display);
        let previous = [
            self.account.secret_key.as_ref(),
            self.account.next_secret_key(),
        ];
        if typed.is_some_and(|typed| {
            let is_same = |key: &SecretString| key.expose_secret() == typed.expose_secret();
            previous.into_iter().flatten().any(is_same)
        }) {
            return Err(Error::PreviousSecretKey);
        }
        let adoption = match self.workspace.vault.adopt(&keys, password, secret_key) {
            Err(kryv_vault::Error::Crypto(kryv_crypto::Error::Decrypt)) => {
                return Err(Error::WrongAccountSecret);
            }
            adoption => adoption?,
        };
        self.adopt(adoption, stored.generation, stored.version, &mut report)?;
        Ok(report)
    }

    fn accept_key_with_recovery(
        &mut self,
        recovery: &RecoveryKey,
        new_password: &SecretString,
    ) -> Result<(SyncReport, Option<SecretString>)> {
        let mut report = SyncReport::default();
        if self.settle_key(&mut report)? {
            return Ok((report, None));
        }
        let (stored, keys) = self.next_keys()?;
        let vault = &self.workspace.vault;
        let adoption = match vault.adopt_with_recovery(&keys, recovery, new_password) {
            Err(kryv_vault::Error::Crypto(kryv_crypto::Error::Decrypt)) => {
                return Err(Error::WrongAccountSecret);
            }
            adoption => adoption?,
        };
        self.adopt(adoption, stored.generation, stored.version, &mut report)?;
        let secret_key = self.account.secret_key.clone();
        // The user has to see the Secret Key in any case, and the next synchronization sends it.
        let _ = self.send_keys(&mut report);
        Ok((report, secret_key))
    }

    /// The keys of the account, if they are of a later vault key than the one of this computer.
    fn next_keys(&mut self) -> Result<(kryv_sync::StoredKeys, ServerKeys)> {
        let stored = self.call(Client::keys)?.ok_or(Error::EmptyAccount)?;
        if stored.generation < self.account.generation {
            return Err(kryv_vault::Error::from(kryv_vault::Distrust::Rollback).into());
        }
        if stored.generation == self.account.generation {
            // Or it would keep asking for a key that does not exist, and this computer could not make one.
            self.workspace
                .vault
                .update_sync_account(|account| account.is_key_changed = false)?;
            return Err(Error::KeyNotChanged);
        }
        let keys = read_keys(&stored)?;
        Ok((stored, keys))
    }

    fn adopt(
        &mut self,
        mut adoption: Adoption,
        generation: u64,
        version: u64,
        report: &mut SyncReport,
    ) -> Result<()> {
        loop {
            let after = adoption.incoming.seq();
            let page = self.call(|client| client.pull(generation, after))?;
            let page = page_for_vault(page);
            if !self.workspace.vault.receive(&mut adoption.incoming, page)? {
                break;
            }
        }
        let vault = &mut self.workspace.vault;
        // What is left in the log goes away when the last program closes the vault.
        let (received, _) = vault.finish_adoption(adoption, generation, version)?;
        report.receive(received);
        self.account = vault.sync_account()?.ok_or(Error::NotSignedIn)?;
        Ok(())
    }
}
