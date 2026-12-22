use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::Path;

use kryv_project::git;

use crate::files::resolve;
use crate::{Error, Result};

/// Whether git could end up committing a private file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Guard {
    /// The folder is not in a repository.
    NoRepository,
    /// Git already ignores the file.
    Ignored,
    /// The file was added to the `.gitignore` of the project.
    Added,
    /// Git already tracks the file, so ignoring it would not help. It must not be written.
    Tracked,
}

/// Makes sure that git ignores a private file before it is written. Fails if that cannot be
/// known, for example because git is not installed, and if the file is inside another repository,
/// which has its own rules and may track it.
pub fn guard(project: &Path, file: &str) -> Result<Guard> {
    let target = resolve(project, file)?;
    let is_nested = target
        .ancestors()
        .skip(1)
        .take_while(|folder| *folder != project)
        .any(|folder| fs::symlink_metadata(folder.join(".git")).is_ok());
    if is_nested {
        return Err(Error::OtherRepository(file.to_owned()));
    }
    if !project
        .ancestors()
        .any(|folder| folder.join(".git").exists())
    {
        return Ok(Guard::NoRepository);
    }
    let path = Path::new(file);
    if git::is_tracked(project, path)? {
        return Ok(Guard::Tracked);
    }
    if git::is_ignored(project, path)? {
        return Ok(Guard::Ignored);
    }
    add_rule(project, file)?;
    if git::is_ignored(project, path)? {
        Ok(Guard::Added)
    } else {
        Err(Error::NotIgnored(file.to_owned()))
    }
}

fn add_rule(project: &Path, file: &str) -> Result<()> {
    let path = project.join(".gitignore");
    let current = match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(Error::Link(".gitignore".to_owned()));
        }
        Ok(_) => fs::read(&path)?,
        Err(error) if error.kind() == ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error.into()),
    };
    let newline = if current.ends_with(b"\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let start = if current.is_empty() || current.ends_with(b"\n") {
        ""
    } else {
        newline
    };
    let mut rule = String::from("/");
    for c in file.chars() {
        if matches!(c, '[' | ']' | '\\') {
            rule.push('\\');
        }
        rule.push(c);
    }
    let mut gitignore = OpenOptions::new().append(true).create(true).open(path)?;
    gitignore.write_all(format!("{start}{rule}{newline}").as_bytes())?;
    Ok(())
}
