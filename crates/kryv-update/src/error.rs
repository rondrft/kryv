use std::io;

/// Result alias for this crate.
pub type Result<T> = std::result::Result<T, Error>;

/// Why there is no answer about new versions, or no installer.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The address is not safe, or there are no keys.
    #[error("the address for updates is not valid")]
    BadSource,
    /// The server cannot be reached.
    #[error("the server for updates cannot be reached")]
    Unreachable(#[source] kryv_sync::Error),
    /// The server answered something else.
    #[error("the server for updates answered with an error ({0})")]
    Status(u16),
    /// The manifest is not one, or no key of this build signed it.
    #[error("the list of versions is not signed by Kryv, so it was ignored")]
    Untrusted,
    /// It says that it was signed after today.
    #[error("the list of versions has a date in the future; check the clock of this computer")]
    Early,
    /// Somebody repeats a manifest from before the last one.
    #[error("the list of versions is older than the one seen before, so it was ignored")]
    Older,
    /// The manifest is too old to say anything about today.
    #[error("the list of versions is out of date; check that the date of this computer is right")]
    Expired,
    /// The file is not the one that the manifest names.
    #[error("the installer is damaged or is not the one of Kryv, so it was deleted")]
    WrongInstaller,
    /// The installer cannot be written, read or started.
    #[error("the installer cannot be saved or started")]
    Io(#[from] io::Error),
}

impl From<kryv_sync::Error> for Error {
    fn from(error: kryv_sync::Error) -> Self {
        match error {
            // Longer than it can be.
            kryv_sync::Error::BadAnswer => Self::Untrusted,
            error => Self::Unreachable(error),
        }
    }
}
