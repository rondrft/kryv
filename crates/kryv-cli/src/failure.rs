use std::error::Error as _;
use std::io;

use kryv_core::{Candidates, Drift, Error, Signal, SyncError, VaultError, display_text};

use crate::Terminal;

/// Exit codes, documented in `kryv --help`.
pub mod code {
    pub const OK: i32 = 0;
    pub const GENERAL: i32 = 1;
    pub const USAGE: i32 = 2;
    pub const CREDENTIALS: i32 = 3;
    pub const NOT_FOUND: i32 = 4;
    pub const AMBIGUOUS: i32 = 5;
    pub const CONFLICT: i32 = 6;
    pub const TRACKED: i32 = 7;
    /// A check worked and found a problem.
    pub const FOUND: i32 = 8;
    /// The network or the server failed.
    pub const SERVER: i32 = 9;
    pub const RUN: i32 = 125;
}

/// Why a command failed.
#[derive(Debug)]
pub enum Failure {
    Core(Error),
    /// A problem with how the command was used.
    Usage(&'static str),
    /// The user said no.
    Cancelled,
    /// The console could not be read.
    Console(io::Error),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Core(error)
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Core(error.into())
    }
}

impl Failure {
    pub fn code(&self) -> i32 {
        let error = match self {
            Self::Core(error) => error,
            Self::Usage(_) => return code::USAGE,
            Self::Cancelled | Self::Console(_) => return code::GENERAL,
        };
        match error {
            Error::Locked
            | Error::SessionExpired
            | Error::WeakPassword(_)
            | Error::NotSignedIn
            | Error::OtherAccount
            | Error::OtherComputer
            | Error::WrongAccountSecret
            | Error::PreviousSecretKey
            | Error::PasswordElsewhere
            | Error::NeedsSecretKey
            | Error::UnexpectedlyNoSecretKey
            | Error::Sync(
                SyncError::SessionEnded
                | SyncError::Revoked
                | SyncError::SignInAgain
                | SyncError::NotSignedIn
                | SyncError::Rotated,
            )
            | Error::Vault(VaultError::KeyChanged)
            | Error::Vault(VaultError::InvalidCredentials) => code::CREDENTIALS,
            Error::NoVault
            | Error::EmptyAccount
            | Error::ProjectNotFound(_)
            | Error::NotAProject(_)
            | Error::NoFolder(_)
            | Error::NoRepository(_)
            | Error::VariableNotFound(_)
            | Error::FileNotInVault(_)
            | Error::FileNotOnDisk(_) => code::NOT_FOUND,
            Error::NotLinked(_, candidates) if candidates.names.is_empty() => code::NOT_FOUND,
            Error::NotLinked(..)
            | Error::LooksKnown(..)
            | Error::CopiedFolder(..)
            | Error::AmbiguousProject(..) => code::AMBIGUOUS,
            Error::VaultExists
            | Error::AlreadyLinked(..)
            | Error::DiskChanged(_)
            | Error::VaultChanged(_)
            | Error::ChangedMeanwhile
            | Error::DuplicateKeys(..)
            | Error::Vault(VaultError::Conflict { .. }) => code::CONFLICT,
            Error::TrackedByGit(_) | Error::NotIgnored(_) => code::TRACKED,
            Error::Vault(VaultError::Untrusted(_)) => code::FOUND,
            Error::Sync(SyncError::BadServer) => code::USAGE,
            Error::Sync(SyncError::Conflict) => code::CONFLICT,
            Error::Sync(
                SyncError::TooManyDevices { .. }
                | SyncError::Full
                | SyncError::Cancelled
                | SyncError::LastWayIn,
            ) => code::GENERAL,
            Error::Sync(_) => code::SERVER,
            _ => code::GENERAL,
        }
    }

    pub fn report(&self, terminal: &mut dyn Terminal) {
        let error = match self {
            Self::Core(error) => error,
            Self::Usage(message) => return terminal.warn(&format!("error: {message}")),
            Self::Cancelled => return terminal.warn("Cancelled. Nothing was changed."),
            Self::Console(error) => {
                return terminal.warn(&format!("error: cannot read from the console: {error}"));
            }
        };
        let mut message = format!("error: {error}");
        let mut source = error.source();
        while let Some(error) = source {
            message.push_str(&format!(": {error}"));
            source = error.source();
        }
        // Errors name projects, files and keys.
        let mut warn = |line: &str| terminal.warn(&display_text(line));
        warn(&message);
        for detail in details(error) {
            warn(&format!("  {detail}"));
        }
        if let Some(hint) = hint(error) {
            warn(&format!("hint: {hint}"));
        }
    }
}

fn details(error: &Error) -> Vec<String> {
    match error {
        Error::DiskChanged(drifts) | Error::VaultChanged(drifts) => {
            drifts.iter().map(describe_drift).collect()
        }
        Error::AmbiguousProject(_, ids) => ids.clone(),
        Error::NotLinked(_, candidates) | Error::LooksKnown(_, candidates) => {
            describe_candidates(candidates).into_iter().collect()
        }
        Error::DuplicateKeys(_, keys) => keys
            .iter()
            .map(|key| format!("{} on lines {}", key.key, join(&key.lines)))
            .collect(),
        _ => Vec::new(),
    }
}

fn hint(error: &Error) -> Option<String> {
    let hint = match error {
        Error::NoVault => "create one with `kryv init`, or restore a backup with `kryv import`",
        Error::VaultExists => "to replace it with a backup, use `kryv import --replace`",
        Error::Locked | Error::SessionExpired => "unlock it with `kryv unlock`",
        Error::Vault(VaultError::KeyChanged) => "unlock it with `kryv unlock`, and try again",
        Error::Vault(VaultError::RotationPending) => {
            "continue it with `kryv account new-key`, or forget it with `kryv account new-key --cancel`. If the \
             server was already asked and cannot be reached, `kryv logout` leaves you free to change the password"
        }
        Error::Sync(SyncError::Rotated) => {
            "run `kryv account new-key`, with your password and the Secret Key that the other computer \
             showed. The ones of a change that you started here are not valid. If you did not change \
             it, somebody else may be using your account"
        }
        Error::PasswordElsewhere => {
            "to go on, run the same command again. To keep the other password, stop here and forget the \
             change with `kryv account new-key --cancel`"
        }
        Error::PreviousSecretKey => {
            "use the one that the other computer showed. If you do not have it, add `--recovery-key`"
        }
        Error::Vault(VaultError::UnsupportedVersion) => "update Kryv to open it",
        Error::Vault(VaultError::NotAVault) => {
            "if it is `vault.db`, put your vault back or replace it with `kryv import --replace`"
        }
        Error::ProjectNotFound(_) => "see them with `kryv project list`, or add `--deleted`",
        Error::AmbiguousProject(..) => "use the start of the id instead of the name",
        Error::NotAProject(_) => "go to the project folder, or add it with `kryv project add`",
        Error::NotLinked(_, candidates) if candidates.names.is_empty() => {
            "add it with `kryv project add`"
        }
        Error::NotLinked(_, candidates) | Error::LooksKnown(_, candidates) => {
            let name = match candidates.names.as_slice() {
                [name] => name,
                _ => "NAME",
            };
            return Some(format!(
                "if it is the same project and you trust this folder, use `kryv project link \
                 \"{name}\"`; otherwise, `kryv project add --new`"
            ));
        }
        Error::CopiedFolder(..) => {
            "to move the project to this folder, use `kryv project link NAME`; to make this a \
             separate project, `kryv project add --new`"
        }
        Error::AlreadyLinked(..) => "use `--new` to make it a separate project",
        Error::FileNotInVault(_) => "store it with `kryv push`, or choose another with `--file`",
        Error::DiskChanged(_) => {
            "keep the files with `kryv push`, or discard their changes with `kryv pull --force`"
        }
        Error::VaultChanged(_) => {
            "update the files with `kryv pull`, or keep them with `kryv push --force`"
        }
        Error::NotIgnored(_) => "choose a folder outside the repository, or add it to .gitignore",
        Error::ChangedMeanwhile => "nothing was stored; try again",
        Error::NotSignedIn => "sign in with `kryv login`",
        Error::Sync(SyncError::SessionEnded | SyncError::Revoked) => {
            "your projects are still here; sign in again with `kryv login`"
        }
        Error::OtherComputer => "sign in again with `kryv login`",
        Error::OtherAccount => "use the account that `kryv account` shows",
        Error::EmptyAccount => {
            "create a vault with `kryv init`, or restore a backup with `kryv import`, and sign in \
             again"
        }
        Error::WrongAccountSecret => {
            "check both; if you lost one of them, use `kryv login --recovery-key`"
        }
        Error::UnexpectedlyNoSecretKey => {
            "if you have a recovery kit or a Secret Key, stop: that is not your vault. If you chose \
             not to use one, add `--no-secret-key`"
        }
        Error::NeedsSecretKey => "use a Secret Key, or a longer password",
        Error::Sync(SyncError::Unreachable(_)) => {
            "nothing is lost: the vault works without it, and the next `kryv sync` continues"
        }
        Error::Sync(SyncError::LastWayIn) => {
            "add passkeys or create recovery codes with `kryv account sign-in`, and try again"
        }
        Error::Sync(SyncError::TooManyDevices { .. }) => {
            "remove one with `kryv devices remove` in another computer, or run this in a terminal to \
             choose it"
        }
        Error::Vault(VaultError::Untrusted(_)) => {
            "nothing was stored. Do not trust this server until whoever runs it explains it: it may \
             have been restored from an old backup, or attacked"
        }
        Error::TrackedByGit(file) => {
            return Some(format!(
                "stop tracking it with `git rm --cached \"{file}\"` and change the values that \
                 were committed"
            ));
        }
        _ => return error.file_advice().map(str::to_owned),
    };
    Some(hint.to_owned())
}

fn describe_drift(drift: &Drift) -> String {
    if drift.keys.is_empty() {
        format!("{}: not a valid env file", drift.file)
    } else {
        format!("{}: {}", drift.file, drift.keys.join(", "))
    }
}

pub fn describe_candidates(candidates: &Candidates) -> Option<String> {
    let shared = match candidates.signal? {
        Signal::Remote => "git remote",
        Signal::RootCommit => "first commit",
    };
    Some(format!(
        "it has the same {shared} as {}",
        candidates.names.join(", ")
    ))
}

pub fn join(numbers: &[usize]) -> String {
    let numbers: Vec<String> = numbers.iter().map(ToString::to_string).collect();
    numbers.join(", ")
}
