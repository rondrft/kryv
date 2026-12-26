use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::time::Duration;

use kryv_crypto::{KdfParams, RecoveryKey, SessionKey, SessionWindow, VaultKey, WrappedKey};
use rusqlite::config::DbConfig;
use rusqlite::{
    Connection, ErrorCode, OpenFlags, Savepoint, Transaction, TransactionBehavior, params,
};
use secrecy::{ExposeSecret, SecretString};

use crate::repo::audit::{self, Audit, AuditAction, AuditObject};
use crate::repo::env_file::EnvFiles;
use crate::repo::file_state::FileStates;
use crate::repo::location::Locations;
use crate::repo::project::Projects;
use crate::repo::scan_root::ScanRoots;
use crate::repo::variable::Variables;
use crate::schema::{self, APPLICATION_ID, FileKind};
use crate::seal::{Keys, now_ms};
use crate::{Error, Result, UnlockError};

const FORMAT_VERSION: i64 = 1;
pub(crate) const UNLOCK_TARGET: Duration = Duration::from_millis(500);

/// A vault whose contents cannot be read.
#[derive(Debug)]
pub struct LockedVault {
    conn: Connection,
}

/// An unlocked vault. Dropping or locking it erases the keys from memory.
#[derive(Debug)]
pub struct Vault {
    conn: Connection,
    keys: Keys,
    /// Which key of this vault it is, to notice that another program changed it.
    key_generation: i64,
    in_batch: bool,
}

/// What a change of password left in the files of the vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum OldKey {
    /// Nothing that the old password opens.
    Erased,
    /// The write-ahead log could not be emptied, usually because another program was reading the
    /// vault, and may hold the key wrapped under the old password. SQLite empties it when the last
    /// program closes the vault.
    InLog,
}

pub(crate) struct Header {
    pub(crate) kdf_params: Vec<u8>,
    pub(crate) wrapped_vk: Vec<u8>,
    pub(crate) recovery_wrapped_vk: Vec<u8>,
}

impl LockedVault {
    /// Creates a vault at `path`, which must not exist, calibrating the password cost for this
    /// machine. The recovery key is not stored anywhere: show it to the user once.
    pub fn create(path: &Path, password: &SecretString) -> Result<(Vault, RecoveryKey)> {
        Self::create_with_params(path, password, &KdfParams::calibrate(UNLOCK_TARGET)?)
    }

    /// Like [`create`](Self::create), with explicit password cost parameters.
    pub fn create_with_params(
        path: &Path,
        password: &SecretString,
        params: &KdfParams,
    ) -> Result<(Vault, RecoveryKey)> {
        reject_empty(password)?;
        let vault_key = VaultKey::generate()?;
        let recovery = RecoveryKey::generate()?;
        let header = Header {
            kdf_params: params.to_bytes(),
            wrapped_vk: vault_key.wrap_with_password(password, params)?.to_bytes(),
            recovery_wrapped_vk: vault_key.wrap_with_recovery(&recovery)?.to_bytes(),
        };
        let vault = create_file(path, &header, Keys::new(vault_key)?)?;
        Ok((vault, recovery))
    }

    /// Creates a vault at `path`, which must not exist, with the key of another one that is
    /// synchronized. Its recovery key stays the same.
    pub fn create_with_key(
        path: &Path,
        password: &SecretString,
        key: VaultKey,
        by_recovery: &WrappedKey,
    ) -> Result<Vault> {
        reject_empty(password)?;
        let params = KdfParams::calibrate(UNLOCK_TARGET)?;
        let header = Header {
            kdf_params: params.to_bytes(),
            wrapped_vk: key.wrap_with_password(password, &params)?.to_bytes(),
            recovery_wrapped_vk: by_recovery.to_bytes(),
        };
        create_file(path, &header, Keys::new(key)?)
    }

    /// Opens an existing vault and upgrades its schema if needed.
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with(path, |_| Ok(None))
    }

    /// Like [`open`](Self::open), but if the schema has to be upgraded, first saves the vault as it
    /// is in the file that `copy` names, given the number of the new format.
    pub fn open_keeping_copy(path: &Path, copy: impl FnOnce(u32) -> PathBuf) -> Result<Self> {
        Self::open_with(path, |conn| {
            if schema::is_outdated(conn)? {
                let copy = copy(schema::LATEST);
                crate::backup::save_before_upgrade(conn, &copy)?;
                return Ok(Some(copy));
            }
            Ok(None)
        })
    }

    fn open_with(
        path: &Path,
        before: impl FnOnce(&Connection) -> Result<Option<PathBuf>>,
    ) -> Result<Self> {
        let log = with_suffix(path, "-wal");
        let has_log = std::fs::metadata(&log).is_ok_and(|log| log.len() > 0);
        let kind = schema::check_file(path, has_log.then_some(log.as_path()))?;
        let mut conn = connect(path)?;
        // Nothing may write until the file is known to be a vault that this version understands.
        // Without this, closing the connection would still fold the write-ahead log into it. When
        // there is no log, a normal close writes nothing and deletes the files that SQLite made.
        conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, has_log)?;
        let application_id: i32 = conn
            .pragma_query_value(None, "application_id", |row| row.get(0))
            .map_err(|error| match error.sqlite_error_code() {
                Some(ErrorCode::NotADatabase) => Error::NotAVault,
                _ => error.into(),
            })?;
        if application_id != APPLICATION_ID {
            return Err(Error::NotAVault);
        }
        schema::check(&conn)?;
        // Before reading any table, because a view could take its place.
        match kind {
            FileKind::Unclosed if !schema::is_known(&conn)? => return Err(Error::NotAVault),
            FileKind::Vault if !schema::has_only_known(&conn)? => {
                return Err(Error::Integrity { table: "schema" });
            }
            _ => {}
        }
        check_format(&conn)?;
        // From here on, closing the vault moves the log into the file, with the application id if
        // it was only there.
        conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false)?;
        schema::configure(&conn)?;
        let copy = before(&conn)?;
        if let Err(error) = schema::migrate(&mut conn) {
            // The vault is as it was, and each attempt would leave another copy.
            if let Some(copy) = copy {
                remove_files(&copy);
            }
            return Err(error);
        }
        Ok(Self { conn })
    }

    /// Checks the structure of the database, which does not need any key. [`Vault::verify`] also
    /// decrypts what it holds.
    pub fn check(&self) -> Result<()> {
        crate::backup::check_structure(&self.conn)
    }

    /// Unlocks the vault with the master password. Blocks for the calibrated time.
    pub fn unlock(self, password: &SecretString) -> Result<Vault, UnlockError> {
        self.unlock_with(|header| {
            let params = KdfParams::from_bytes(&header.kdf_params)?;
            let wrapped = WrappedKey::from_bytes(&header.wrapped_vk)?;
            VaultKey::unwrap_with_password(&wrapped, password, &params)
        })
    }

    /// Unlocks the vault with the recovery key.
    pub fn unlock_with_recovery(self, recovery: &RecoveryKey) -> Result<Vault, UnlockError> {
        self.unlock_with(|header| {
            let wrapped = WrappedKey::from_bytes(&header.recovery_wrapped_vk)?;
            VaultKey::unwrap_with_recovery(&wrapped, recovery)
        })
    }

    /// Unlocks the vault with a session made by [`Vault::seal_session`]. Also returns how long
    /// the session still lasts.
    pub fn unlock_with_session(
        self,
        sealed: &[u8],
        key: &SessionKey,
    ) -> Result<(Vault, Duration), UnlockError> {
        let mut remaining = Duration::ZERO;
        let vault = self.unlock_with(|header| {
            let now = now_ms();
            let (key, window) = VaultKey::open_session(sealed, key, &header.wrapped_vk, now)?;
            let left = window.expires_at.saturating_sub(now);
            remaining = Duration::from_millis(left.try_into().unwrap_or(0));
            Ok(key)
        })?;
        Ok((vault, remaining))
    }

    fn unlock_with(
        self,
        unwrap: impl FnOnce(&Header) -> kryv_crypto::Result<VaultKey>,
    ) -> Result<Vault, UnlockError> {
        let keys = read_header(&self.conn).and_then(|(header, generation)| {
            let key = unwrap(&header).map_err(|error| match error {
                kryv_crypto::Error::Decrypt => Error::InvalidCredentials,
                kryv_crypto::Error::SessionExpired => Error::SessionExpired,
                error => error.into(),
            })?;
            Ok((Keys::new(key)?, generation))
        });
        match keys {
            Ok((keys, generation)) => Ok(Vault::new(self.conn, keys, generation)),
            Err(error) => Err(UnlockError { vault: self, error }),
        }
    }
}

impl Vault {
    fn new(conn: Connection, keys: Keys, key_generation: i64) -> Self {
        Self {
            conn,
            keys,
            key_generation,
            in_batch: false,
        }
    }

    /// Encrypts the vault key so that the vault can be unlocked again with `key` for the next
    /// `duration`. The session also ends when the password changes.
    pub fn seal_session(&self, key: &SessionKey, duration: Duration) -> Result<Vec<u8>> {
        let issued_at = now_ms();
        let duration = i64::try_from(duration.as_millis()).unwrap_or(i64::MAX);
        let window = SessionWindow {
            issued_at,
            expires_at: issued_at.saturating_add(duration),
        };
        let (header, generation) = read_header(&self.conn)?;
        // The session would give the previous key as if it were the current one.
        if generation != self.key_generation {
            return Err(Error::KeyChanged);
        }
        Ok(self
            .keys
            .vault
            .seal_session(key, &header.wrapped_vk, window)?)
    }

    /// Runs several operations as one: either all of them are saved or none is.
    pub fn atomically<T, E: From<Error>>(
        &mut self,
        work: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        if self.in_batch {
            return work(self);
        }
        self.conn
            .execute_batch("BEGIN IMMEDIATE")
            .map_err(Error::from)?;
        self.in_batch = true;
        let is_current = check_key(&self.conn, self.key_generation);
        let result = is_current.map_err(E::from).and_then(|()| work(self));
        self.in_batch = false;
        let end = if result.is_ok() { "COMMIT" } else { "ROLLBACK" };
        let ended = self.conn.execute_batch(end).map_err(Error::from);
        // A failed commit can leave the transaction open, and later changes would join it.
        if ended.is_err() && !self.conn.is_autocommit() {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
        let value = result?;
        ended?;
        Ok(value)
    }

    /// Locks the vault, erasing the keys from memory.
    pub fn lock(self) -> LockedVault {
        LockedVault { conn: self.conn }
    }

    /// Replaces the master password, recalibrating its cost. The recovery key stays valid. Waits a
    /// few seconds for other programs to stop reading the vault, to erase the old wrapped key.
    pub fn change_password(&mut self, new: &SecretString) -> Result<OldKey> {
        reject_empty(new)?;
        let params = KdfParams::calibrate(UNLOCK_TARGET)?;
        let wrapped = self.keys.vault.wrap_with_password(new, &params)?;
        let (tx, keys) = self.write()?;
        crate::rotation::make_way(&tx, keys)?;
        tx.execute(
            "UPDATE vault_header SET kdf_params = ?1, wrapped_vk = ?2 WHERE id = 1",
            params![params.to_bytes(), wrapped.to_bytes()],
        )?;
        crate::sync::change_password(&tx, keys, new, &params)?;
        audit::record(&tx, keys, AuditAction::PasswordChanged, AuditObject::Vault)?;
        tx.commit()?;
        Ok(self.erase_log())
    }

    /// Whether another program changed the vault key, so that this one cannot read it any more.
    pub fn is_outdated(&self) -> bool {
        matches!(
            check_key(&self.conn, self.key_generation),
            Err(Error::KeyChanged)
        )
    }

    pub(crate) fn replace_keys(&mut self, keys: Keys) {
        self.keys = keys;
        self.key_generation += 1;
    }

    /// The WAL may still hold the key wrapped under the old password, and what the old key encrypted. The
    /// change is already done, so a failure here must not look like a failure to do it. SQLite retries
    /// for as long as the busy timeout of the connection, and then answers 1 instead of failing.
    pub(crate) fn erase_log(&self) -> OldKey {
        let busy = self
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                row.get::<_, i64>(0)
            });
        match busy {
            Ok(0) => OldKey::Erased,
            _ => OldKey::InLog,
        }
    }

    /// Projects.
    pub fn projects(&mut self) -> Projects<'_> {
        Projects { vault: self }
    }

    /// Env files of each project.
    pub fn env_files(&mut self) -> EnvFiles<'_> {
        EnvFiles { vault: self }
    }

    /// Variables of each env file, with their history.
    pub fn variables(&mut self) -> Variables<'_> {
        Variables { vault: self }
    }

    /// Where each project lives on each device.
    pub fn locations(&mut self) -> Locations<'_> {
        Locations { vault: self }
    }

    /// What was last written to disk on each device.
    pub fn file_states(&mut self) -> FileStates<'_> {
        FileStates { vault: self }
    }

    /// Folders where projects are looked for.
    pub fn scan_roots(&mut self) -> ScanRoots<'_> {
        ScanRoots { vault: self }
    }

    /// Log of changes made to the vault.
    pub fn audit(&mut self) -> Audit<'_> {
        Audit { vault: self }
    }

    pub(crate) fn read(&self) -> (&Connection, &Keys) {
        (&self.conn, &self.keys)
    }

    // Immediate, because the app and the CLI may have the vault open at the same time and a
    // revision check is only meaningful if nobody else can write after it.
    pub(crate) fn write(&mut self) -> Result<(Write<'_>, &Keys)> {
        let tx = if self.in_batch {
            Write::Nested(self.conn.savepoint()?)
        } else {
            let behavior = TransactionBehavior::Immediate;
            let tx = self.conn.transaction_with_behavior(behavior)?;
            check_key(&tx, self.key_generation)?;
            Write::Alone(tx)
        };
        Ok((tx, &self.keys))
    }
}

/// A change in progress. Undone unless committed.
pub(crate) enum Write<'a> {
    Alone(Transaction<'a>),
    Nested(Savepoint<'a>),
}

impl Write<'_> {
    pub(crate) fn commit(self) -> Result<()> {
        match self {
            Self::Alone(tx) => tx.commit()?,
            Self::Nested(savepoint) => savepoint.commit()?,
        }
        Ok(())
    }
}

impl Deref for Write<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        match self {
            Self::Alone(tx) => tx,
            Self::Nested(savepoint) => savepoint,
        }
    }
}

/// What this program would write with a previous key, nobody could read.
fn check_key(conn: &Connection, expected: i64) -> Result<()> {
    let sql = "SELECT key_generation FROM vault_header WHERE id = 1";
    match conn.query_row(sql, [], |row| row.get::<_, i64>(0))? {
        current if current == expected => Ok(()),
        _ => Err(Error::KeyChanged),
    }
}

pub(crate) fn reject_empty(password: &SecretString) -> Result<()> {
    if password.expose_secret().is_empty() {
        return Err(Error::EmptyPassword);
    }
    Ok(())
}

pub(crate) fn connect(path: &Path) -> Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    Ok(Connection::open_with_flags(path, flags)?)
}

fn create_file(path: &Path, header: &Header, keys: Keys) -> Result<Vault> {
    kryv_platform::create_private(path)?;
    match initialize(path, header, &keys) {
        Ok(conn) => Ok(Vault::new(conn, keys, 1)),
        Err(error) => {
            remove_files(path);
            Err(error)
        }
    }
}

fn initialize(path: &Path, header: &Header, keys: &Keys) -> Result<Connection> {
    let mut conn = connect(path)?;
    // First, so that it is in the file itself and not only in the write-ahead log.
    conn.pragma_update(None, "application_id", APPLICATION_ID)?;
    schema::configure(&conn)?;
    schema::migrate(&mut conn)?;
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO vault_header
         (id, format_version, kdf_params, wrapped_vk, recovery_wrapped_vk, created_at)
         VALUES (1, ?1, ?2, ?3, ?4, ?5)",
        params![
            FORMAT_VERSION,
            header.kdf_params,
            header.wrapped_vk,
            header.recovery_wrapped_vk,
            now_ms()
        ],
    )?;
    audit::record(&tx, keys, AuditAction::Created, AuditObject::Vault)?;
    tx.commit()?;
    Ok(conn)
}

/// Works with every version of the schema.
fn check_format(conn: &Connection) -> Result<()> {
    let sql = "SELECT format_version FROM vault_header WHERE id = 1";
    match conn.query_row(sql, [], |row| row.get::<_, i64>(0)) {
        Ok(FORMAT_VERSION) => Ok(()),
        Ok(_) => Err(Error::UnsupportedVersion),
        Err(rusqlite::Error::QueryReturnedNoRows) => Err(Error::NotAVault),
        Err(error) => Err(error.into()),
    }
}

/// The wrapped keys, and which key of this vault they hold.
pub(crate) fn read_header(conn: &Connection) -> Result<(Header, i64)> {
    check_format(conn)?;
    Ok(conn.query_row(
        "SELECT kdf_params, wrapped_vk, recovery_wrapped_vk, key_generation
         FROM vault_header WHERE id = 1",
        [],
        |row| {
            let header = Header {
                kdf_params: row.get(0)?,
                wrapped_vk: row.get(1)?,
                recovery_wrapped_vk: row.get(2)?,
            };
            Ok((header, row.get(3)?))
        },
    )?)
}

/// Best effort: the original error matters more than a leftover file.
pub(crate) fn remove_files(path: &Path) {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(with_suffix(path, suffix));
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// Opens arbitrary bytes as a backup, up to the point where the password would be needed, and
/// checks that a copy that is refused is left as it was. Only exists in fuzzing builds.
#[cfg(fuzzing)]
pub fn fuzz_backup(bytes: &[u8]) {
    let path = std::env::temp_dir().join(format!("kryv-fuzz-{}.kryv", std::process::id()));
    std::fs::write(&path, bytes).expect("the temporary folder is writable");
    let opened = LockedVault::open(&path);
    // Opening a vault switches it to the write-ahead log, which changes its header.
    let is_refused = opened.is_err();
    if let Ok(vault) = opened {
        let _ = vault.unlock_with(|header| {
            KdfParams::from_bytes(&header.kdf_params)?;
            WrappedKey::from_bytes(&header.wrapped_vk)?;
            WrappedKey::from_bytes(&header.recovery_wrapped_vk)?;
            Err(kryv_crypto::Error::Decrypt)
        });
    }
    let after = std::fs::read(&path).expect("the file is still there");
    let leftovers = ["-wal", "-shm", "-journal"].map(|suffix| with_suffix(&path, suffix).exists());
    remove_files(&path);
    assert!(
        !is_refused || after == bytes,
        "refusing the backup changed it"
    );
    assert!(
        leftovers == [false; 3],
        "opening the backup left files next to it"
    );
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::{Delivery, ProjectData};

    #[test]
    fn a_failed_commit_leaves_no_transaction_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.kryvdb");
        let params = KdfParams::floor().unwrap();
        let password = SecretString::from("not-a-real-password");
        let (mut vault, _) = LockedVault::create_with_params(&path, &password, &params).unwrap();
        let data = |name: &str| ProjectData {
            name: name.into(),
            remote: None,
            root_commit: None,
            notes: None,
            delivery: Delivery::Files,
        };

        let failed: Result<()> = vault.atomically(|vault| {
            vault.projects().create(data("lost"))?;
            // A child without a parent, which is only noticed by the commit.
            vault.conn.execute_batch(
                "PRAGMA defer_foreign_keys = ON;
                 INSERT INTO env_file (id, project_id, payload, rev, updated_at)
                 VALUES (x'01', x'02', x'', 1, 0)",
            )?;
            Ok(())
        });
        assert!(matches!(failed, Err(Error::Database(_))), "{failed:?}");
        assert!(vault.conn.is_autocommit(), "the transaction is still open");

        vault
            .atomically(|vault| vault.projects().create(data("kept")))
            .unwrap();
        let projects = vault.projects().list().unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].data.name, "kept");
    }
}
