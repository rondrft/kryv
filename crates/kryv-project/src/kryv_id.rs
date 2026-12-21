use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use kryv_vault::ProjectId;

use crate::{Error, Result, git};

const INSIDE_GIT: &str = "kryv-id";
const OUTSIDE_GIT: &str = ".kryv-id";

/// Returns where the id of a folder belongs: inside `.git`, so it is never committed, or in the
/// folder itself when there is no repository.
pub fn id_file(folder: &Path) -> Result<PathBuf> {
    let git_dir = folder.join(".git");
    match fs::metadata(&git_dir) {
        Ok(metadata) if metadata.is_dir() => Ok(git_dir.join(INSIDE_GIT)),
        Ok(_) => linked_id_file(folder),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(folder.join(OUTSIDE_GIT)),
        Err(error) => Err(error.into()),
    }
}

/// Linked worktrees and submodules have a `.git` file that points to the real directory. Anyone
/// can write one that points to the repository of another project, so it is only followed when
/// that repository names this folder back, as git itself does for worktrees and submodules.
fn linked_id_file(folder: &Path) -> Result<PathBuf> {
    let git_dir = git::git_dir(folder)?;
    let is_folder = |path: &Path, expected: &Path| {
        matches!(
            (fs::canonicalize(git_dir.join(path)), fs::canonicalize(expected)),
            (Ok(path), Ok(expected)) if path == expected
        )
    };
    if let Ok(back) = fs::read_to_string(git_dir.join("gitdir"))
        && is_folder(Path::new(back.trim()), &folder.join(".git"))
    {
        return Ok(git::common_dir(folder)?.join(INSIDE_GIT));
    }
    if let Some(worktree) = git::worktree_setting(folder)?
        && is_folder(Path::new(&worktree), folder)
    {
        return Ok(git_dir.join(INSIDE_GIT));
    }
    Err(Error::ForeignRepository)
}

/// Reads the project id of a folder. A missing or malformed file counts as no id.
pub fn read_id(folder: &Path) -> Result<Option<ProjectId>> {
    if let Ok(file) = id_file(folder)
        && let Some(id) = read(&file)?
    {
        return Ok(Some(id));
    }
    // The folder may have had an id before `git init`.
    read(&folder.join(OUTSIDE_GIT))
}

/// Writes the project id of a folder, replacing any other.
pub fn write_id(folder: &Path, id: ProjectId) -> Result<()> {
    let file = id_file(folder)?;
    // Removed first: the folder is untrusted, and writing through a link would change its target.
    remove(&file)?;
    let outside = folder.join(OUTSIDE_GIT);
    if outside != file {
        remove(&outside)?;
    }
    writeln!(File::create_new(file)?, "{id}")?;
    Ok(())
}

fn remove(file: &Path) -> Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

fn read(file: &Path) -> Result<Option<ProjectId>> {
    let file = match File::open(file) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(64).read_to_end(&mut bytes)?;
    Ok(parse(&bytes))
}

fn parse(bytes: &[u8]) -> Option<ProjectId> {
    std::str::from_utf8(bytes).ok()?.trim().parse().ok()
}
