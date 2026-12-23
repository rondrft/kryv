/// Result alias for this crate.
pub type Result<T> = std::result::Result<T, Error>;

/// Failures while looking at a project folder.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// No git executable was found in the absolute folders of `PATH`.
    #[error("git is not installed or not in PATH")]
    GitMissing,
    /// Git refused to answer, for example because another user owns the repository.
    #[error("git could not read the repository")]
    GitFailed,
    /// Git would open a network path that the repository names, which gives away the account of the
    /// user to that server.
    #[error("the repository points git to a network path, so Kryv does not run git in it")]
    NetworkPath,
    /// The `.git` file of the folder names a repository that does not name the folder back.
    #[error("the .git file of the folder points to a repository that belongs to another folder")]
    ForeignRepository,
    /// The id of the folder is in the repository, so it would not count.
    #[error(
        "git tracks the .kryv-id of the folder, and everybody with the repository would have it; stop tracking it with `git rm --cached .kryv-id` and add it to .gitignore"
    )]
    TrackedId,
    /// The folder could not be read or written.
    #[error("cannot access the project folder")]
    Io(#[from] std::io::Error),
    /// The vault failed.
    #[error(transparent)]
    Vault(#[from] kryv_vault::Error),
}
