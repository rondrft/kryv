use kryv_core::{Error, InjectError, MalformedId, SyncError, VaultError, display_text};
use serde::Serialize;

/// Result of a command.
pub type Result<T> = std::result::Result<T, Failure>;

/// Kind of failure, for the interface to react to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// The vault has to be unlocked first.
    Locked,
    /// Wrong password or recovery key.
    Credentials,
    /// The new password is too weak.
    WeakPassword,
    /// The input is malformed or out of range.
    Invalid,
    /// The file already has a variable with that name.
    Duplicate,
    /// Something does not exist any more.
    NotFound,
    /// Files on disk were edited.
    DiskChanged,
    /// The vault has values that the files never received.
    VaultChanged,
    /// Something changed after the user reviewed it.
    Stale,
    /// The vault was written by a newer version of Kryv.
    NewerVault,
    /// The file in the place of the vault is something else.
    NotAVault,
    /// The password, the Secret Key or the recovery key is not the one of the account.
    AccountSecret,
    /// The password is too weak to protect the account without a Secret Key.
    NeedsSecretKey,
    /// The server only does it right after signing in.
    SignInAgain,
    /// This computer does not use the account any more.
    SignedOut,
    /// The user did not want to continue.
    Cancelled,
    /// Git tracks a private file.
    Tracked,
    /// Anything else.
    Other,
}

/// A failure as the interface receives it. Never carries values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failure {
    /// What went wrong, for the interface.
    pub kind: Kind,
    /// What went wrong, for the user.
    pub message: String,
    /// Files and keys involved.
    pub details: Vec<String>,
}

impl Failure {
    /// Rejects an input that the interface should never send.
    pub fn invalid(what: &str) -> Self {
        Self {
            kind: Kind::Invalid,
            message: format!("invalid {what}"),
            details: Vec::new(),
        }
    }

    /// Describes an error for the user.
    pub fn text(error: &Error) -> String {
        let mut message = error.to_string();
        if let Some(advice) = error.file_advice() {
            // The system's own text adds nothing that the user can act on.
            message = format!("{message}: {advice}");
        } else {
            let mut source = std::error::Error::source(error);
            while let Some(error) = source {
                message.push_str(&format!(": {error}"));
                source = error.source();
            }
        }
        // It can have names that somebody else chose.
        display_text(&message)
    }

    /// Reports something that is gone.
    pub fn stale() -> Self {
        Error::ChangedMeanwhile.into()
    }
}

impl From<MalformedId> for Failure {
    fn from(_: MalformedId) -> Self {
        Self::invalid("id")
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        let kind = match &error {
            Error::Locked
            | Error::SessionExpired
            | Error::NoVault
            | Error::Vault(VaultError::KeyChanged) => Kind::Locked,
            Error::Vault(VaultError::InvalidCredentials) => Kind::Credentials,
            Error::WeakPassword(_) => Kind::WeakPassword,
            Error::ProjectNotFound(_)
            | Error::NotAProject(_)
            | Error::NoFolder(_)
            | Error::FileNotInVault(_)
            | Error::FileNotOnDisk(_)
            | Error::VariableNotFound(_)
            | Error::Vault(VaultError::NotFound) => Kind::NotFound,
            Error::DuplicateVariable(_) => Kind::Duplicate,
            Error::Inject(InjectError::InvalidKey(_) | InjectError::InvalidValue(_)) => {
                Kind::Invalid
            }
            Error::DiskChanged(_) => Kind::DiskChanged,
            Error::VaultChanged(_) => Kind::VaultChanged,
            Error::ChangedMeanwhile | Error::Vault(VaultError::Conflict { .. }) => Kind::Stale,
            Error::Vault(VaultError::UnsupportedVersion) => Kind::NewerVault,
            Error::Vault(VaultError::NotAVault) => Kind::NotAVault,
            Error::TrackedByGit(_) => Kind::Tracked,
            Error::WrongAccountSecret | Error::UnexpectedlyNoSecretKey => Kind::AccountSecret,
            Error::NeedsSecretKey => Kind::NeedsSecretKey,
            Error::NotSignedIn | Error::Sync(SyncError::Revoked | SyncError::SessionEnded) => {
                Kind::SignedOut
            }
            Error::Sync(SyncError::SignInAgain) => Kind::SignInAgain,
            Error::Sync(SyncError::Cancelled) => Kind::Cancelled,
            _ => Kind::Other,
        };
        let details = match &error {
            Error::DiskChanged(drifts) | Error::VaultChanged(drifts) => drifts
                .iter()
                .map(|drift| format!("{}: {}", drift.file, drift.keys.join(", ")))
                .collect(),
            _ => Vec::new(),
        };
        Self {
            kind,
            message: Self::text(&error),
            details: details.iter().map(|text| display_text(text)).collect(),
        }
    }
}
