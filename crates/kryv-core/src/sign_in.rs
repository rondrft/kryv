//! Signing in to an account, and what to do with the vault then: send it for the first time,
//! continue where it was, or bring it to a computer that does not have it.

use std::fs::File;
use std::path::PathBuf;

use kryv_crypto::{DeviceKey, RecoveryKey, SecretKey, ServerKeys};
use kryv_sync::{AccountInfo, Cancel, Login, Provider, Server, SignedIn, StoredKeys};
use kryv_vault::{Account, Distrust, LockedVault, PendingKeys, Session, Vault};
use secrecy::SecretString;

use crate::account::{Put, limits, new_secret_key, read_keys, unix_ms};
use crate::home::{remove_vault, replace_vault};
use crate::{Error, Kryv, Result, Workspace, check_password};

/// A sign-in that waits for the user in the browser.
#[derive(Debug)]
pub struct SignIn {
    login: Login,
    server: Server,
    /// The account that it has to be, when it is only to prove who the user is.
    expected: Option<[u8; 16]>,
}

/// An account that the user can use, and that this computer does not use yet.
#[derive(Debug)]
pub struct Access {
    server: Server,
    signed_in: Option<SignedIn>,
    info: AccountInfo,
    keys: Option<StoredCopy>,
    is_new_device: bool,
    /// Whether another device left its place to this one. It still has the vault key.
    has_removed: bool,
}

/// The vault key as the server has it.
#[derive(Debug)]
struct StoredCopy {
    version: u64,
    generation: u64,
    keys: ServerKeys,
}

impl StoredCopy {
    fn read(stored: &StoredKeys) -> Result<Self> {
        Ok(Self {
            version: stored.version,
            generation: stored.generation,
            keys: read_keys(stored)?,
        })
    }
}

/// What to do after signing in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextStep {
    /// This vault already belongs to the account: [`Kryv::reconnect`].
    Reconnect,
    /// The account has nothing, so this vault becomes the one of the account: [`Kryv::turn_on`].
    TurnOn,
    /// The account has the vault that is here, or another one: [`Kryv::join`].
    Join {
        /// Whether the password is not enough.
        needs_secret_key: bool,
        /// Whether the vault that is here would be put aside, because it is another one.
        replaces: bool,
    },
}

/// What opens the copy of the server.
#[derive(Debug)]
pub enum AccountProof {
    /// The usual way.
    Password {
        /// The master password of the account.
        password: SecretString,
        /// The Secret Key, if the account uses one.
        secret_key: Option<SecretKey>,
        /// The user says that the account has none. Otherwise a server could say it, give a vault of
        /// its own that opens with a password that it guessed, and read whatever is added to it.
        is_without_secret_key: bool,
    },
    /// When the user lost the password or the Secret Key. The account gets new ones.
    Recovery {
        /// The recovery key, from when the vault was created.
        recovery: RecoveryKey,
        /// The password from now on.
        new_password: SecretString,
    },
}

/// The vault of an account, ready to take its place in this computer. Forgetting it leaves everything
/// as it was.
#[derive(Debug)]
pub struct Arrival {
    /// The new vault, unless the one that is here is the same.
    incoming: Option<PathBuf>,
    password: SecretString,
    secret_key: Option<SecretString>,
    _lock: File,
}

impl Arrival {
    /// Whether another vault takes the place of the one that is here, or of none.
    pub fn is_new(&self) -> bool {
        self.incoming.is_some()
    }

    /// Whether the account got a new Secret Key, which only this has.
    pub fn has_new_key(&self) -> bool {
        self.secret_key.is_some()
    }
}

impl Drop for Arrival {
    fn drop(&mut self) {
        if let Some(incoming) = &self.incoming {
            remove_vault(incoming);
        }
    }
}

/// The result of joining an account.
#[derive(Debug)]
pub struct Joined {
    /// Where the vault that was here is now, if it was another one.
    pub previous: Option<PathBuf>,
    /// The new Secret Key, if the user came with the recovery key. It is not shown again.
    pub secret_key: Option<SecretString>,
}

impl SignIn {
    /// Returns the page that the user has to open in this computer.
    pub fn url(&self) -> &str {
        self.login.url()
    }

    /// Opens that page in the browser of the user.
    pub fn open_browser(&self) -> Result<()> {
        Ok(kryv_platform::open_in_browser(self.url())?)
    }

    /// Waits for the user.
    pub fn wait(&mut self, cancel: &Cancel) -> Result<()> {
        Ok(self.login.wait(cancel)?)
    }

    /// Finishes signing in. If the plan has no room, `replace` is the device to remove.
    pub fn finish(&self, replace: Option<&[u8; 16]>) -> Result<Access> {
        let signed_in = self.login.finish(replace)?;
        let is_new_device = self.expected.is_none();
        let info = signed_in.client.account().inspect_err(|_| {
            if is_new_device {
                let _ = signed_in.client.sign_out();
            }
        })?;
        let mut access = Access {
            server: self.server.clone(),
            info,
            signed_in: Some(signed_in),
            keys: None,
            is_new_device,
            has_removed: replace.is_some(),
        };
        let account = access.signed_in()?.account;
        if access.info.id != account {
            return Err(kryv_sync::Error::BadAnswer.into());
        }
        if self.expected.is_some_and(|expected| expected != account) {
            // The key was the one of this computer, but the server gave it to somebody else.
            access.is_new_device = true;
            return Err(Error::OtherAccount);
        }
        let stored = access.signed_in()?.client.keys()?;
        access.keys = stored.as_ref().map(StoredCopy::read).transpose()?;
        Ok(access)
    }
}

impl Access {
    /// Name of the user in the provider.
    pub fn login(&self) -> &str {
        &self.info.login
    }

    /// Address of the server.
    pub fn server(&self) -> &str {
        self.server.as_str()
    }

    fn signed_in(&self) -> Result<&SignedIn> {
        self.signed_in.as_ref().ok_or(Error::NotSignedIn)
    }

    /// What to store, once there is nothing left that can fail on the server.
    fn session(&mut self, kryv: &Kryv) -> Result<Session> {
        let signed_in = self.signed_in()?;
        let tokens = signed_in.client.tokens();
        Ok(Session {
            device: signed_in.device,
            protected_key: kryv.protect_key(signed_in.client.key())?,
            access: tokens.access.clone(),
            access_until: tokens.access_until,
            refresh: tokens.refresh.clone(),
        })
    }

    fn account(
        &mut self,
        kryv: &Kryv,
        secret_key: Option<SecretString>,
        keys_version: u64,
    ) -> Result<Account> {
        Ok(Account {
            server: self.server.as_str().to_owned(),
            id: self.info.id,
            login: self.info.login.clone(),
            session: Some(self.session(kryv)?),
            secret_key,
            keys_version,
            is_key_unsaved: false,
            is_password_elsewhere: false,
            generation: self.keys.as_ref().map_or(1, |copy| copy.generation),
            is_key_changed: false,
            is_rotation_due: self.has_removed,
            pending_keys: None,
            seq: 0,
            head: [0; 32],
            last_sync: None,
            last_change: None,
            excluded: Vec::new(),
            limits: Some(limits(&self.info)),
        })
    }

    /// This computer keeps its place in the account.
    fn keep(&mut self) {
        self.signed_in = None;
    }
}

/// A sign-in that leads to nothing must not take the place of a device.
impl Drop for Access {
    fn drop(&mut self) {
        if let Some(signed_in) = self.signed_in.take().filter(|_| self.is_new_device) {
            let _ = signed_in.client.sign_out();
        }
    }
}

impl Kryv {
    /// Starts signing in to the account of a server. `device` is the name that the user will see for
    /// this computer.
    pub fn sign_in(&self, server: &str, provider: Provider, device: &str) -> Result<SignIn> {
        let server: Server = server.parse()?;
        let key = DeviceKey::generate()?;
        let transport = self.transport.clone();
        Ok(SignIn {
            login: Login::start(server.clone(), transport, provider, device, key)?,
            server,
            expected: None,
        })
    }

    /// Starts signing in again to the account that this vault already uses, which some operations
    /// need. It ends with [`reconnect`](Self::reconnect).
    pub fn sign_in_again(
        &self,
        workspace: &Workspace,
        provider: Provider,
        device: &str,
    ) -> Result<SignIn> {
        let account = workspace.vault.sync_account()?.ok_or(Error::NotSignedIn)?;
        let session = account.session.as_ref().ok_or(Error::NotSignedIn)?;
        let server: Server = account.server.parse()?;
        let key = self.device_key(session)?;
        let transport = self.transport.clone();
        Ok(SignIn {
            login: Login::start(server.clone(), transport, provider, device, key)?,
            server,
            expected: Some(account.id),
        })
    }

    /// Returns what to do with an account that was just opened. If there is a vault, it has to be
    /// unlocked.
    pub fn next_step(&self, access: &Access) -> Result<NextStep> {
        let vault = match self.exists()? {
            true => Some(self.peek()?.0.vault),
            false => None,
        };
        let account = vault.as_ref().map(Vault::sync_account).transpose()?;
        let known = account.flatten().filter(|account| {
            account.id == access.info.id && account.server == access.server.as_str()
        });
        let is_known = known.is_some();
        // This computer turned it on and its keys have not arrived yet.
        let is_waiting = known.is_some_and(|account| {
            account.seq == 0 && account.keys_version == 0 && account.pending_keys.is_some()
        });
        let Some(StoredCopy { keys, .. }) = &access.keys else {
            return match vault {
                Some(_) if is_waiting => Ok(NextStep::Reconnect),
                // It had the vault. Starting again would forget what this computer has seen, which is
                // what notices a server that goes back.
                Some(_) if is_known => Err(kryv_vault::Error::from(Distrust::Rollback).into()),
                Some(_) => Ok(NextStep::TurnOn),
                None => Err(Error::EmptyAccount),
            };
        };
        if is_known {
            return Ok(NextStep::Reconnect);
        }
        let is_same = match &vault {
            Some(vault) => vault.is_probably_in(keys)?,
            None => true,
        };
        Ok(NextStep::Join {
            needs_secret_key: keys.needs_secret_key(),
            replaces: !is_same,
        })
    }

    /// Continues with the account that this vault already had.
    pub fn reconnect(&self, workspace: &mut Workspace, mut access: Access) -> Result<()> {
        let _lock = self.lock_account()?;
        let account = workspace.vault.sync_account()?.ok_or(Error::NotSignedIn)?;
        if account.id != access.info.id || account.server != access.server.as_str() {
            return Err(Error::OtherAccount);
        }
        let session = access.session(self)?;
        let limits = limits(&access.info);
        let login = access.info.login.clone();
        let has_removed = access.has_removed;
        workspace.vault.update_sync_account(|account| {
            account.is_rotation_due |= has_removed;
            account.session = Some(session);
            account.limits = Some(limits);
            account.login = login;
        })?;
        access.keep();
        Ok(())
    }

    /// Makes this vault the one of an account that has none. Returns the Secret Key, if it uses one:
    /// show it, because without it the vault does not open in another computer. If it fails, the
    /// same access can be used to try again.
    pub fn turn_on(
        &self,
        workspace: &mut Workspace,
        access: &mut Access,
        password: &SecretString,
        uses_secret_key: bool,
    ) -> Result<Option<SecretString>> {
        self.check_password_of_vault(password)?;
        let secret_key = new_secret_key(password, uses_secret_key)?;
        let _lock = self.lock_account()?;
        let keys = workspace
            .vault
            .server_keys(password, secret_key.as_ref(), &access.info.id)?;
        let text = secret_key.map(|key| key.to_display());
        // Before sending it. If this ends halfway, the vault still knows the key.
        let mut account = access.account(self, text.clone(), 0)?;
        let pending = PendingKeys {
            contents: keys.to_bytes(),
            secret_key: text.clone(),
            replaced: Vec::new(),
        };
        account.is_key_unsaved = text.is_some();
        account.pending_keys = Some(pending.clone());
        let previous = workspace.vault.set_sync_account(&account)?;
        let client = &access.signed_in()?.client;
        let put = match client.put_keys(0, 1, &pending.contents) {
            Ok(version) => Ok(Put::Done(version)),
            Err(error) => Put::after(
                error.into(),
                client.keys().map_err(Error::from),
                0,
                &pending,
            ),
        };
        match put {
            Ok(Put::Done(version)) => {
                workspace.vault.update_sync_account(|account| {
                    account.keys_version = version;
                    account.pending_keys = None;
                })?;
            }
            // The next synchronization sends it.
            Ok(Put::Unknown(_) | Put::Earlier(_)) => {}
            Err(error) => {
                workspace.vault.restore_sync(previous)?;
                return Err(error);
            }
        }
        access.keep();
        Ok(text)
    }

    /// Brings the vault of the account to this computer, and leaves it unlocked. If there is another
    /// vault here, it needs `replace`, and keeps that one aside. The projects arrive with the first
    /// synchronization. If it fails, the same access can be used to try again.
    pub fn join(&self, access: &mut Access, proof: &AccountProof, replace: bool) -> Result<Joined> {
        let arrival = self.prepare_join(access, proof, replace)?;
        self.finish_join(access, arrival)
    }

    /// The part of [`join`](Self::join) that takes time, which does not touch the vault that is here
    /// if it is another one.
    pub fn prepare_join(
        &self,
        access: &mut Access,
        proof: &AccountProof,
        replace: bool,
    ) -> Result<Arrival> {
        let id = access.info.id;
        let copy = access.keys.as_ref().ok_or(Error::EmptyAccount)?;
        let (version, keys) = (copy.version, &copy.keys);
        if let AccountProof::Password {
            is_without_secret_key: false,
            ..
        } = proof
            && !keys.needs_secret_key()
        {
            return Err(Error::UnexpectedlyNoSecretKey);
        }
        let key = match proof {
            AccountProof::Password {
                password,
                secret_key,
                ..
            } => keys.open(password, secret_key.as_ref(), &id),
            AccountProof::Recovery {
                recovery,
                new_password,
            } => {
                check_password(new_password)?;
                keys.open_with_recovery(recovery)
            }
        };
        let key = match key {
            Err(kryv_crypto::Error::Decrypt) => return Err(Error::WrongAccountSecret),
            key => key?,
        };
        let password = match proof {
            AccountProof::Password { password, .. } => password,
            AccountProof::Recovery { new_password, .. } => new_password,
        };

        let exists = self.exists()?;
        let current = match exists {
            true => Some(self.peek()?.0).filter(|workspace| workspace.vault.has_key(&key)),
            false => None,
        };
        if exists && current.is_none() && !replace {
            return Err(Error::VaultExists);
        }
        let incoming = self.home().join(format!("incoming-{}.db", unix_ms()));
        let is_current = current.is_some();
        let mut vault = match current {
            Some(workspace) => workspace.vault,
            None => {
                kryv_platform::create_private_folder(self.home())?;
                LockedVault::create_with_key(&incoming, password, key, keys.by_recovery())?
            }
        };
        let lock = match self.lock_account() {
            Ok(lock) => lock,
            Err(error) => {
                drop(vault);
                if !is_current {
                    remove_vault(&incoming);
                }
                return Err(error);
            }
        };
        let joined = self.fill(access, &mut vault, proof, version);
        let secret_key = match joined {
            Ok(secret_key) => secret_key,
            Err(error) => {
                drop(vault);
                if !is_current {
                    remove_vault(&incoming);
                }
                return Err(error);
            }
        };
        drop(vault);
        Ok(Arrival {
            incoming: (!is_current).then_some(incoming),
            password: password.clone(),
            secret_key,
            _lock: lock,
        })
    }

    /// Puts the vault of the account in its place. Nothing else may have the other one open.
    pub fn finish_join(&self, access: &mut Access, mut arrival: Arrival) -> Result<Joined> {
        let secret_key = arrival.secret_key.take();
        let Some(incoming) = arrival.incoming.clone() else {
            access.keep();
            return Ok(Joined {
                previous: None,
                secret_key,
            });
        };
        let previous = self
            .exists()?
            .then(|| self.home().join(format!("replaced-{}.db", unix_ms())));
        if previous.is_some() {
            self.lock()?;
            // Opening and closing it folds the write-ahead log into the file.
            drop(self.open_locked());
        }
        replace_vault(&self.vault_path(), &incoming, previous.as_deref())?;
        arrival.incoming = None;
        access.keep();
        self.unlock(crate::Credential::Password(&arrival.password))?;
        Ok(Joined {
            previous,
            secret_key,
        })
    }

    /// Links a vault to the account. With the recovery key, first gives the account a password and a
    /// Secret Key that the user has.
    fn fill(
        &self,
        access: &mut Access,
        vault: &mut Vault,
        proof: &AccountProof,
        version: u64,
    ) -> Result<Option<SecretString>> {
        let (secret_key, version, is_new, pending) = match proof {
            AccountProof::Password { secret_key, .. } => (
                secret_key.as_ref().map(SecretKey::to_display),
                version,
                false,
                None,
            ),
            AccountProof::Recovery { new_password, .. } => {
                let secret_key = SecretKey::generate()?;
                let id = access.info.id;
                let keys = vault.server_keys(new_password, Some(&secret_key), &id)?;
                let generation = access.keys.as_ref().map_or(1, |copy| copy.generation);
                let client = &access.signed_in()?.client;
                let pending = PendingKeys {
                    contents: keys.to_bytes(),
                    secret_key: Some(secret_key.to_display()),
                    replaced: Vec::new(),
                };
                let put = match client.put_keys(version, generation, &pending.contents) {
                    Ok(version) => Ok(Put::Done(version)),
                    Err(error) => {
                        let stored = client.keys().map_err(Error::from);
                        Put::after(error.into(), stored, version, &pending)
                    }
                };
                let (version, pending) = match put {
                    Ok(Put::Done(version)) => (version, None),
                    // The account may already need the new key. The next synchronization sends it.
                    Ok(Put::Unknown(_)) => (version, Some(pending)),
                    Ok(Put::Earlier(_)) => return Err(kryv_sync::Error::Conflict.into()),
                    Err(error) => {
                        // To try again on top of what there is now.
                        if let Ok(Some(stored)) = client.keys() {
                            access.keys = Some(StoredCopy::read(&stored)?);
                        }
                        return Err(error);
                    }
                };
                access.keys = Some(StoredCopy {
                    version,
                    generation,
                    keys,
                });
                (Some(secret_key.to_display()), version, true, pending)
            }
        };
        let mut account = access.account(self, secret_key.clone(), version)?;
        account.pending_keys = pending;
        account.is_key_unsaved = is_new;
        vault.set_sync_account(&account)?;
        Ok(secret_key.filter(|_| is_new))
    }
}
