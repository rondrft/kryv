//! Changing the vault key of an account, which is what leaves out for good a device that was removed: it
//! keeps what it had, and cannot read anything that comes later.

use std::time::Duration;

use kryv_crypto::SecretKey;
use kryv_sync::Client;
use kryv_vault::{Adoption, NewSecrets, Swap};
use secrecy::SecretString;

use crate::account::{
    MAX_ATTEMPTS, Online, SyncReport, page_for_vault, push_for_server, read_keys,
};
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
        Ok(workspace.vault.prepare_rotation(password)?)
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
            let base = self.call(Client::keys)?.map_or(0, |keys| keys.version);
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
        let stored = self.call(Client::keys)?.ok_or(Error::EmptyAccount)?;
        if stored.generation <= self.account.generation {
            return Err(Error::KeyNotChanged);
        }
        let keys = read_keys(&stored)?;
        if !keys.needs_secret_key() && !is_without_secret_key {
            return Err(Error::UnexpectedlyNoSecretKey);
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
