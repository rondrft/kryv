use std::io::{self, ErrorKind};

use rusqlite::ErrorCode;

use crate::LockedVault;

/// Result alias for this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Failures reported by the vault. None of them carry secret material.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The master password is empty.
    #[error("the master password is empty")]
    EmptyPassword,
    /// The password or recovery key is wrong, or the vault header was modified.
    #[error("wrong password or recovery key")]
    InvalidCredentials,
    /// The session is not valid any more.
    #[error("the session has expired")]
    SessionExpired,
    /// The file is not a Kryv vault.
    #[error("the file is not a Kryv vault, and nothing was changed")]
    NotAVault,
    /// The vault was written by a newer version of Kryv.
    #[error("the vault needs a newer version of Kryv, and nothing in it was changed")]
    UnsupportedVersion,
    /// The record does not exist or was deleted.
    #[error("record not found")]
    NotFound,
    /// The record changed since it was read.
    #[error("the record is at revision {current}, not {expected}")]
    Conflict {
        /// Revision the caller based its change on.
        expected: u32,
        /// Revision currently stored.
        current: u32,
    },
    /// The vault has no account to synchronize with.
    #[error("this vault is not signed in to any account")]
    NotSynchronized,
    /// Another program changed the vault at the same time.
    #[error("the vault changed in the meantime")]
    ChangedMeanwhile,
    /// Another program changed the vault key, so this one has to open the vault again.
    #[error("the vault key was changed, so the vault has to be unlocked again")]
    KeyChanged,
    /// A change of the vault key has not ended, and this would leave it without effect.
    #[error("changing the vault key has not ended yet")]
    RotationPending,
    /// What the server returned cannot be true.
    #[error("the server cannot be trusted: {0}")]
    Untrusted(#[from] crate::Distrust),
    /// A stored record was modified or is corrupt.
    #[error("a record in `{table}` was modified or is corrupt")]
    Integrity {
        /// Table that holds the record.
        table: &'static str,
    },
    /// The cryptographic layer failed.
    #[error(transparent)]
    Crypto(#[from] kryv_crypto::Error),
    /// The database failed.
    #[error("database error")]
    Database(#[source] rusqlite::Error),
    /// The vault file could not be accessed.
    #[error("cannot access the vault file")]
    Io(#[from] io::Error),
}

/// The failures of the disk are the same whether SQLite or the standard library finds them.
impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        let kind = match error.sqlite_error_code() {
            Some(ErrorCode::DiskFull) => ErrorKind::StorageFull,
            // Kryv has read the start of the file before, so if SQLite cannot open it, it is because it cannot write.
            Some(ErrorCode::ReadOnly | ErrorCode::PermissionDenied | ErrorCode::CannotOpen) => {
                ErrorKind::PermissionDenied
            }
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => ErrorKind::ResourceBusy,
            _ => return Self::Database(error),
        };
        Self::Io(io::Error::new(kind, error))
    }
}

/// A failed unlock. Gives the vault back so the caller can try again.
#[derive(Debug, thiserror::Error)]
#[error("cannot unlock the vault")]
pub struct UnlockError {
    /// The vault, still locked.
    pub vault: LockedVault,
    /// Why it could not be unlocked.
    #[source]
    pub error: Error,
}
