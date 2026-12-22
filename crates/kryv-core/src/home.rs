use std::env;
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kryv_crypto::{RecoveryKey, SessionKey};
use kryv_vault::{DeviceId, LockedVault, OldKey, UnlockError, Vault};
use secrecy::{ExposeSecret, SecretString};
use zeroize::Zeroizing;

use crate::{Error, Result, Workspace};

/// How long the vault stays unlocked without being used.
const SESSION: Duration = Duration::from_secs(15 * 60);

/// Shortest master password accepted, in characters.
const MIN_PASSWORD: usize = 12;

const VAULT: &str = "vault.db";
const SESSION_FILE: &str = "session";
const DEVICE_FILE: &str = "device";

/// Where the key of an unlocked session is kept, apart from the session itself.
pub trait SecretStore: Send + Sync {
    /// Stores a secret, replacing any other under the same name.
    fn store(&self, name: &str, secret: &[u8]) -> io::Result<()>;
    /// Returns a stored secret.
    fn load(&self, name: &str) -> io::Result<Option<Zeroizing<Vec<u8>>>>;
    /// Forgets a secret, if it exists.
    fn delete(&self, name: &str) -> io::Result<()>;
}

/// Windows Credential Manager, limited to the current logon session.
#[derive(Debug, Clone, Copy)]
pub struct SystemStore;

impl SecretStore for SystemStore {
    fn store(&self, name: &str, secret: &[u8]) -> io::Result<()> {
        kryv_platform::store_secret(name, secret)
    }

    fn load(&self, name: &str) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
        kryv_platform::load_secret(name)
    }

    fn delete(&self, name: &str) -> io::Result<()> {
        kryv_platform::delete_secret(name)
    }
}

/// What the user presents to unlock a vault.
#[derive(Debug, Clone, Copy)]
pub enum Credential<'a> {
    /// The master password.
    Password(&'a SecretString),
    /// The recovery key.
    Recovery(&'a RecoveryKey),
}

impl Credential<'_> {
    fn unlock(self, vault: LockedVault) -> Result<Vault> {
        let result = match self {
            Self::Password(password) => vault.unlock(password),
            Self::Recovery(key) => vault.unlock_with_recovery(key),
        };
        result.map_err(|UnlockError { error, .. }| error.into())
    }
}

/// Result of restoring a backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    /// Number of projects in the restored vault.
    pub projects: usize,
    /// Where the previous vault was moved to, if there was one.
    pub previous: Option<PathBuf>,
}

/// The Kryv data folder of the current user.
pub struct Kryv {
    home: PathBuf,
    store: Box<dyn SecretStore>,
    session: Duration,
}

impl Kryv {
    /// Uses `home` as the data folder.
    pub fn new(home: PathBuf, store: Box<dyn SecretStore>) -> Self {
        Self {
            home,
            store,
            session: SESSION,
        }
    }

    /// Makes sessions shorter than the default 15 minutes. They cannot be longer.
    pub fn with_session_length(mut self, length: Duration) -> Self {
        self.session = length.min(SESSION);
        self
    }

    /// Returns how long the vault stays unlocked without being used.
    pub fn session_length(&self) -> Duration {
        self.session
    }

    /// Returns the default data folder, which `KRYV_HOME` overrides.
    pub fn default_home() -> Option<PathBuf> {
        if let Some(home) = env::var_os("KRYV_HOME") {
            return Some(PathBuf::from(home)).filter(|home| home.is_absolute());
        }
        // Local rather than roaming: a vault copied between machines behind Kryv's back would
        // silently roll back.
        let (variable, folder) = if cfg!(windows) {
            ("LOCALAPPDATA", "Kryv")
        } else {
            ("HOME", ".local/share/kryv")
        };
        env::var_os(variable).map(|base| PathBuf::from(base).join(folder))
    }

    /// Whether there is a vault on this computer.
    pub fn exists(&self) -> Result<bool> {
        Ok(self.vault_path().try_exists()?)
    }

    /// Creates the vault, which stays locked. The recovery key is not stored: show it once.
    pub fn init(&self, password: &SecretString) -> Result<RecoveryKey> {
        if self.exists()? {
            return Err(Error::VaultExists);
        }
        check_password(password)?;
        fs::create_dir_all(&self.home)?;
        let (_, recovery) = LockedVault::create(&self.vault_path(), password)?;
        Ok(recovery)
    }

    /// Unlocks the vault for this and later runs, until it is locked or goes unused for 15
    /// minutes.
    pub fn unlock(&self, credential: Credential<'_>) -> Result<()> {
        let vault = credential.unlock(self.open_locked()?)?;
        self.start_session(&vault)
    }

    /// Replaces the master password. Always asks for a credential, even if the vault is
    /// unlocked, so that an unattended computer is not enough to take the vault over. The
    /// recovery key stays valid, and an unlocked vault stays unlocked.
    pub fn change_password(&self, current: Credential<'_>, new: &SecretString) -> Result<OldKey> {
        check_password(new)?;
        let was_unlocked = self.peek().is_ok();
        let mut vault = current.unlock(self.open_locked()?)?;
        let old_key = vault.change_password(new)?;
        // The change ended the old session, which is tied to the wrapped key.
        if was_unlocked {
            self.start_session(&vault)?;
        } else {
            self.lock()?;
        }
        Ok(old_key)
    }

    fn start_session(&self, vault: &Vault) -> Result<()> {
        let key = SessionKey::generate()?;
        let sealed = vault.seal_session(&key, self.session)?;
        // Key first: a session without its key is useless, and the opposite order could leave
        // the new session next to the key of an old one.
        self.store.store(&self.secret_name()?, key.expose())?;
        self.write_session(&sealed)
    }

    /// Locks the vault by erasing both halves of the session.
    pub fn lock(&self) -> Result<()> {
        if !self.home.try_exists()? {
            return Ok(());
        }
        let session = remove_if_exists(&self.home.join(SESSION_FILE));
        let key = self.secret_name().and_then(|name| {
            self.store.delete(&name)?;
            Ok(())
        });
        session?;
        key
    }

    /// Opens the unlocked vault and renews the session. Never asks for a password: if the vault
    /// is locked, this fails.
    pub fn open(&self) -> Result<Workspace> {
        let (workspace, key, _) = self.resume()?;
        self.write_session(&workspace.vault.seal_session(&key, self.session)?)?;
        Ok(workspace)
    }

    /// Opens the unlocked vault without renewing the session, for work that the user did not ask
    /// for. Also returns how long the session still lasts.
    pub fn peek(&self) -> Result<(Workspace, Duration)> {
        let (workspace, _, remaining) = self.resume()?;
        Ok((workspace, remaining))
    }

    fn resume(&self) -> Result<(Workspace, SessionKey, Duration)> {
        let vault = self.open_locked()?;
        let sealed = match fs::read(self.home.join(SESSION_FILE)) {
            Ok(sealed) => sealed,
            Err(error) if error.kind() == ErrorKind::NotFound => return Err(Error::Locked),
            Err(error) => return Err(error.into()),
        };
        let Some(key) = self.store.load(&self.secret_name()?)? else {
            self.lock()?;
            return Err(Error::Locked);
        };
        let opened = SessionKey::from_bytes(&key)
            .map_err(Error::from)
            .and_then(|key| match vault.unlock_with_session(&sealed, &key) {
                Ok((vault, remaining)) => Ok((vault, key, remaining)),
                Err(UnlockError { error, .. }) => Err(error.into()),
            });
        match opened {
            Ok((vault, key, remaining)) => {
                Ok((Workspace::new(vault, self.device()?), key, remaining))
            }
            Err(error) => {
                self.lock()?;
                Err(match error {
                    Error::Vault(kryv_vault::Error::SessionExpired) => Error::SessionExpired,
                    // Tampered with, or made before the password changed or the vault was
                    // replaced.
                    Error::Vault(kryv_vault::Error::InvalidCredentials) | Error::Crypto(_) => {
                        Error::Locked
                    }
                    error => error,
                })
            }
        }
    }

    /// Restores a backup, which stays locked. Everything in it is decrypted and checked first.
    /// With `replace`, the current vault is kept aside under another name.
    pub fn import(
        &self,
        backup: &Path,
        credential: Credential<'_>,
        replace: bool,
    ) -> Result<ImportReport> {
        let exists = self.exists()?;
        if exists && !replace {
            return Err(Error::VaultExists);
        }
        fs::create_dir_all(&self.home)?;
        let incoming = self.home.join(format!("incoming-{}.db", now_ms()));
        let checked = copy_new(backup, &incoming)
            .map_err(Error::from)
            .and_then(|()| check_backup(&incoming, credential));
        let projects = match checked {
            Ok(projects) => projects,
            Err(error) => {
                remove_vault(&incoming);
                return Err(error);
            }
        };
        let previous = exists.then(|| self.home.join(format!("replaced-{}.db", now_ms())));
        let moved = self.replace_vault(&incoming, previous.as_deref());
        if moved.is_err() {
            remove_vault(&incoming);
        }
        moved?;
        Ok(ImportReport { projects, previous })
    }

    fn replace_vault(&self, incoming: &Path, previous: Option<&Path>) -> Result<()> {
        let path = self.vault_path();
        if let Some(previous) = previous {
            self.lock()?;
            // Opening and closing it folds the write-ahead log into the file. A damaged vault
            // cannot be opened, but replacing it is precisely what the user wants.
            drop(LockedVault::open(&path));
            fs::rename(&path, previous)?;
            for suffix in ["-wal", "-shm"] {
                let from = with_suffix(&path, suffix);
                if from.exists() {
                    fs::rename(from, with_suffix(previous, suffix))?;
                }
            }
        }
        if let Err(error) = fs::rename(incoming, &path) {
            if let Some(previous) = previous {
                fs::rename(previous, &path)?;
            }
            return Err(error.into());
        }
        Ok(())
    }

    fn open_locked(&self) -> Result<LockedVault> {
        if !self.exists()? {
            return Err(Error::NoVault);
        }
        Ok(LockedVault::open(&self.vault_path())?)
    }

    fn vault_path(&self) -> PathBuf {
        self.home.join(VAULT)
    }

    fn write_session(&self, sealed: &[u8]) -> Result<()> {
        let path = self.home.join(SESSION_FILE);
        let random = u64::from_le_bytes(kryv_crypto::random_bytes()?);
        let temporary = self.home.join(format!("{SESSION_FILE}-{random:016x}"));
        let written = kryv_platform::create_private(&temporary)
            .and_then(|mut file| file.write_all(sealed))
            .and_then(|()| fs::rename(&temporary, path));
        if written.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        Ok(written?)
    }

    /// Includes the device id so that two data folders do not share a session.
    fn secret_name(&self) -> Result<String> {
        Ok(format!("Kryv/session/{}", self.device()?))
    }

    fn device(&self) -> Result<DeviceId> {
        let path = self.home.join(DEVICE_FILE);
        match fs::read_to_string(&path) {
            Ok(text) => {
                let id = text.trim().parse();
                Ok(id.map_err(|error| io::Error::new(ErrorKind::InvalidData, error))?)
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                let id = DeviceId::generate()?;
                fs::write(path, id.to_string())?;
                Ok(id)
            }
            Err(error) => Err(error.into()),
        }
    }
}

/// How hard a password is to guess.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Strength {
    /// From 0, trivial, to 4, very strong.
    pub score: u8,
    /// Whether it reaches the minimum length.
    pub is_long: bool,
    /// Whether it can be used as the master password.
    pub is_enough: bool,
    /// How to improve it.
    pub hint: Option<String>,
}

/// Estimates how hard a password is to guess from a stolen vault.
pub fn password_strength(password: &SecretString) -> Strength {
    let password = password.expose_secret();
    let estimate = zxcvbn::zxcvbn(password, &["kryv"]);
    let score = u8::from(estimate.score());
    let is_long = password.chars().count() >= MIN_PASSWORD;
    if !is_long {
        return Strength {
            // However unpredictable it is, a short password must not look good.
            score: score.min(1),
            is_long,
            is_enough: false,
            hint: Some(format!("Use at least {MIN_PASSWORD} characters.")),
        };
    }
    let feedback = estimate.feedback();
    let hint = feedback.and_then(|feedback| {
        let suggestion = feedback.suggestions().first().map(ToString::to_string);
        feedback.warning().map(|w| w.to_string()).or(suggestion)
    });
    Strength {
        score,
        is_long,
        is_enough: score >= 3,
        hint,
    }
}

/// Rejects passwords that are too short or too easy to guess.
pub fn check_password(password: &SecretString) -> Result<()> {
    let strength = password_strength(password);
    if strength.is_enough {
        Ok(())
    } else {
        Err(Error::WeakPassword(strength.hint))
    }
}

fn check_backup(path: &Path, credential: Credential<'_>) -> Result<usize> {
    let mut vault = credential.unlock(LockedVault::open(path)?)?;
    vault.verify()?;
    // Whoever made the file must not choose which folders are watched here.
    vault.forget_local_data()?;
    Ok(vault.projects().list()?.len())
}

fn copy_new(from: &Path, to: &Path) -> io::Result<()> {
    let mut source = fs::File::open(from)?;
    let mut target = kryv_platform::create_private(to)?;
    io::copy(&mut source, &mut target)?;
    target.sync_all()
}

/// Best effort: only used to clean up after an error that is already being reported.
fn remove_vault(path: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        let _ = fs::remove_file(with_suffix(path, suffix));
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

fn remove_if_exists(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}
