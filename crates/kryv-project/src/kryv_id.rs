use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use kryv_vault::ProjectId;

use crate::{Result, git};

const INSIDE_GIT: &str = "kryv-id";
const OUTSIDE_GIT: &str = ".kryv-id";

/// Returns where the id of a folder belongs: inside `.git`, so it is never committed, or in the
/// folder itself when there is no repository.
pub fn id_file(folder: &Path) -> Result<PathBuf> {
    let git_dir = folder.join(".git");
    match fs::metadata(&git_dir) {
        Ok(metadata) if metadata.is_dir() => Ok(git_dir.join(INSIDE_GIT)),
        // Linked worktrees and submodules have a file that points to the real directory.
        Ok(_) => Ok(git::common_dir(folder)?.join(INSIDE_GIT)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(folder.join(OUTSIDE_GIT)),
        Err(error) => Err(error.into()),
    }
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
    let id = u128::from_be_bytes(*id.as_bytes());
    writeln!(File::create_new(file)?, "{id:032x}")?;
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
    let text = std::str::from_utf8(bytes).ok()?.trim();
    if text.len() != 32 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let id = u128::from_str_radix(text, 16).ok()?;
    Some(ProjectId::from_bytes(id.to_be_bytes()))
}
