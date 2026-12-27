use std::io::ErrorKind;
use std::path::PathBuf;

use kryv_inject::Duplicate;

use crate::projects::Candidates;
use crate::sync::Drift;

/// Result alias for this crate.
pub type Result<T> = std::result::Result<T, Error>;

/// Failures of a use case. None of them carry secret material.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// There is no vault yet.
    #[error("there is no vault on this computer")]
    NoVault,
    /// A vault already exists and would be replaced.
    #[error("there is already a vault on this computer")]
    VaultExists,
    /// The vault has not been unlocked.
    #[error("the vault is locked")]
    Locked,
    /// The vault was unlocked too long ago.
    #[error("the vault locked itself after a period without use")]
    SessionExpired,
    /// The password would be easy to guess.
    #[error("the password is too easy to guess{}", .0.as_deref().map(|hint| format!(": {hint}")).unwrap_or_default())]
    WeakPassword(Option<String>),
    /// No project matches.
    #[error("no project matches `{0}`")]
    ProjectNotFound(String),
    /// Several projects match.
    #[error("several projects match `{0}`")]
    AmbiguousProject(String, Vec<String>),
    /// The folder is not inside a project.
    #[error("{} is not inside a project", .0.display())]
    NotAProject(PathBuf),
    /// The folder is a project, but it is not linked to one in the vault.
    #[error("{} is not linked to a project in the vault", .0.display())]
    NotLinked(PathBuf, Candidates),
    /// A new project could be one that is already in the vault.
    #[error("{} looks like a project that is already in the vault", .0.display())]
    LooksKnown(PathBuf, Candidates),
    /// The project has no folder on this computer, or it is not there any more.
    #[error("`{0}` has no folder on this computer")]
    NoFolder(String),
    /// The project is not in a git repository.
    #[error("{} is not in a git repository", .0.display())]
    NoRepository(PathBuf),
    /// Two folders carry the same project id, so one is a copy of the other.
    #[error("{} and {} are copies with the same project id", .0.display(), .1.display())]
    CopiedFolder(PathBuf, PathBuf),
    /// The folder already belongs to another project.
    #[error("{folder} is already linked to `{name}`", folder = .0.display(), name = .1)]
    AlreadyLinked(PathBuf, String),
    /// The project has no such file in the vault.
    #[error("the vault has no `{0}` for this project")]
    FileNotInVault(String),
    /// The project has no variable with that name.
    #[error("there is no variable called `{0}`")]
    VariableNotFound(String),
    /// Git would commit a file with values.
    #[error("git does not ignore {}, so its values could end up in the repository", .0.display())]
    NotIgnored(PathBuf),
    /// The project folder has no env files, or not the requested one.
    #[error("there is no {0} in the project folder")]
    FileNotOnDisk(String),
    /// Files changed on disk since they were last written.
    #[error("files on disk have changes that are not in the vault")]
    DiskChanged(Vec<Drift>),
    /// The vault changed since the files were last written.
    #[error("the vault has changes that are not in the files on disk")]
    VaultChanged(Vec<Drift>),
    /// The vault could not be replaced nor put back. Its files have the name given here.
    #[error("the vault could not be replaced, and it is now called {}; rename it to vault.db, with its -wal file if there is one", .0.display())]
    ReplaceInterrupted(PathBuf, #[source] std::io::Error),
    /// Another process changed the vault while the user reviewed a plan.
    #[error("the vault changed in the meantime")]
    ChangedMeanwhile,
    /// A file assigns the same key more than once.
    #[error("`{0}` assigns some keys more than once")]
    DuplicateKeys(String, Vec<Duplicate>),
    /// The env file already has a variable with that name.
    #[error("the file already has a variable called `{0}`")]
    DuplicateVariable(String),
    /// Git tracks a private file, which would be committed with its values.
    #[error("git tracks `{0}`, so its values would end up in the repository")]
    TrackedByGit(String),
    /// Something is wrong with one file.
    #[error("cannot use `{0}`")]
    File(String, #[source] kryv_inject::Error),
    /// A path cannot be stored because it is not valid Unicode.
    #[error("{} is not valid Unicode", .0.display())]
    NotUnicode(PathBuf),
    /// This vault is not in any account, or this computer signed out.
    #[error("this computer is not signed in to any account")]
    NotSignedIn,
    /// The sign-in was with another account.
    #[error("that is not the account of this vault")]
    OtherAccount,
    /// There is nothing to restore.
    #[error("the account has no vault yet, and there is none on this computer")]
    EmptyAccount,
    /// The password, the Secret Key or the recovery key does not open the copy of the server.
    #[error("the password or the Secret Key is not the one of the account")]
    WrongAccountSecret,
    /// A new vault key always comes with another one.
    #[error("that is the previous Secret Key, and the vault key was changed with a new one")]
    PreviousSecretKey,
    /// The server says that the account has no Secret Key, and the user did not say so.
    #[error("the server says that this account has no Secret Key")]
    UnexpectedlyNoSecretKey,
    /// The server does not have another vault key.
    #[error("the vault key of the account has not changed")]
    KeyNotChanged,
    /// The password or the Secret Key of the account is not the one that this computer knows. Asking again
    /// means that the one of this computer has to be used.
    #[error(
        "the password or the Secret Key of the account was changed on another computer. If you go on, the \
         account will have the password of this computer"
    )]
    PasswordElsewhere,
    /// The password would have to hold on its own.
    #[error("this password is not strong enough to protect the account without a Secret Key")]
    NeedsSecretKey,
    /// The key of this device belongs to another computer or another user.
    #[error("the data folder comes from another computer, so its session does not work here")]
    OtherComputer,
    /// Another program is synchronizing.
    #[error("another program is synchronizing the vault")]
    SyncBusy,
    /// Failure of a server, or of the way to it.
    #[error(transparent)]
    Sync(#[from] kryv_sync::Error),
    /// Env file or process failure.
    #[error(transparent)]
    Inject(#[from] kryv_inject::Error),
    /// Project detection failure.
    #[error(transparent)]
    Project(#[from] kryv_project::Error),
    /// Vault failure.
    #[error(transparent)]
    Vault(#[from] kryv_vault::Error),
    /// Cryptographic failure.
    #[error(transparent)]
    Crypto(#[from] kryv_crypto::Error),
    /// A file operation failed.
    #[error("file error")]
    Io(#[from] std::io::Error),
}

impl Error {
    /// What to do about a file that the system refused to read or write, in plain words.
    pub fn file_advice(&self) -> Option<&'static str> {
        let mut source: Option<&(dyn std::error::Error + 'static)> = Some(self);
        while let Some(error) = source {
            if let Some(error) = error.downcast_ref::<std::io::Error>() {
                return advice(error);
            }
            source = error.source();
        }
        None
    }
}

fn advice(error: &std::io::Error) -> Option<&'static str> {
    // Sharing and lock violations, which the standard library does not name.
    if cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33)) {
        return Some("another program is using the file; close it and try again");
    }
    match error.kind() {
        ErrorKind::PermissionDenied => Some(
            "the system refused access to the file; if it is read-only, clear that in its \
             properties and try again",
        ),
        ErrorKind::ReadOnlyFilesystem => Some("the disk does not allow changes; use another one"),
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => {
            Some("the disk is full, so nothing was changed; free some space and try again")
        }
        ErrorKind::ResourceBusy => Some(
            "another program is using the vault for too long; close other windows of Kryv and try again",
        ),
        _ => None,
    }
}
