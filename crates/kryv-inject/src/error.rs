use crate::ParseError;

/// Result alias for this crate.
pub type Result<T> = std::result::Result<T, Error>;

/// Failures while handling env files or running a program. None of them carry values.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The path is absolute, leaves the project or does not name an env file.
    #[error("`{0}` is not a valid env file path")]
    InvalidPath(String),
    /// The path goes through a symbolic link or junction.
    #[error("`{0}` is or goes through a link")]
    Link(String),
    /// The file is in a folder that is a repository of its own.
    #[error("`{0}` is inside another git repository, which is a project of its own")]
    OtherRepository(String),
    /// The file is too large or is not UTF-8 text.
    #[error("`{0}` is not a text file of a reasonable size")]
    NotText(String),
    /// A value contains a NUL character, which neither files nor processes can hold.
    #[error("the value of `{0}` contains a NUL character")]
    InvalidValue(String),
    /// The format has no way to write a value of several lines.
    #[error("the value of `{0}` has several lines, which this format cannot hold")]
    SeveralLines(String),
    /// The name cannot be used as an environment variable.
    #[error("`{0}` is not a valid variable name")]
    InvalidKey(String),
    /// Git still would not ignore the file after adding it to `.gitignore`.
    #[error("git does not ignore `{0}` even after adding it to .gitignore")]
    NotIgnored(String),
    /// The file is not valid dotenv.
    #[error(transparent)]
    Parse(#[from] ParseError),
    /// The program does not exist.
    #[error("`{0}` was not found in PATH")]
    ProgramNotFound(String),
    /// Looking at the project failed.
    #[error(transparent)]
    Project(#[from] kryv_project::Error),
    /// The random generator failed.
    #[error(transparent)]
    Crypto(#[from] kryv_crypto::Error),
    /// A file or process operation failed.
    #[error("file or process error")]
    Io(#[from] std::io::Error),
}
