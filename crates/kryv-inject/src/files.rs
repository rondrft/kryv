use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use kryv_project::{exists, subfolders};
use secrecy::{ExposeSecret, SecretString};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::{Document, Error, Result, parse};

const MAX_SIZE: u64 = 1024 * 1024;
const SEARCH_DEPTH: u32 = 3;

/// Start of the name that a file has while it is being written.
const TEMPORARY: &str = ".env.kryv-";

/// Files meant to be committed, which hold examples instead of values.
const TEMPLATES: [&str; 5] = ["example", "sample", "template", "dist", "defaults"];

/// SHA-256 of a file, used to notice changes made outside Kryv.
pub type Digest = [u8; 32];

/// Returns the digest of the contents of a file.
pub fn digest(text: &SecretString) -> Digest {
    use sha2::Digest as _;
    Sha256::digest(text.expose_secret().as_bytes()).into()
}

/// Whether a file name is one of the private files Kryv manages, such as `.env.local`.
pub fn is_env_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let is_env = lower == ".env" || lower.starts_with(".env.") || lower.ends_with(".env");
    is_env && !lower.split('.').any(|part| TEMPLATES.contains(&part)) && !is_device(name)
}

/// Whether Windows may take a name for a device, such as `COM1.env`, which would send the file
/// to a serial port instead of the disk. Newer versions only do it without an extension.
fn is_device(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ');
    let stem = stem.to_ascii_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix).is_some_and(|number| {
            matches!(
                number,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    };
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || numbered("COM")
        || numbered("LPT")
}

/// Whether a file is a copy that `write_private` left because it was interrupted.
fn is_temporary(name: &str) -> bool {
    name.strip_prefix(TEMPORARY).is_some_and(|random| {
        random.len() == 16 && random.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

/// Finds the private files of a project, as paths relative to it with `/` separators.
pub fn discover(project: &Path) -> Result<Vec<String>> {
    find(project, |name| is_env_name(name) && !is_temporary(name))
}

/// Finds the copies that writing a file leaves if the computer stops in the middle. They hold
/// values, and nothing uses them.
pub fn leftovers(project: &Path) -> Result<Vec<String>> {
    find(project, is_temporary)
}

fn find(project: &Path, is_wanted: impl Fn(&str) -> bool) -> Result<Vec<String>> {
    let mut found = Vec::new();
    let mut pending = vec![(project.to_owned(), String::new(), SEARCH_DEPTH)];
    while let Some((folder, prefix, depth)) = pending.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            if let Some(name) = entry.file_name().to_str()
                && is_wanted(name)
                && entry.file_type()?.is_file()
            {
                found.push(format!("{prefix}{name}"));
            }
        }
        if depth > 0 {
            for child in subfolders(&folder) {
                let name = child.file_name().and_then(|name| name.to_str());
                // A nested repository is another project.
                if let Some(name) = name
                    && !exists(&child.join(".git"))
                {
                    let prefix = format!("{prefix}{name}/");
                    pending.push((child, prefix, depth - 1));
                }
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Reads a private file of a project. Returns `None` if it does not exist.
pub fn read_file(project: &Path, file: &str) -> Result<Option<SecretString>> {
    read(&resolve(project, file)?, file)
}

/// Reads the example file that documents a private file, if there is a valid one next to it. Only
/// descriptions come from it, so a broken one is not worth failing for.
pub fn read_example(project: &Path, file: &str) -> Option<Document> {
    let folder = file.rsplit_once('/').map_or("", |(folder, _)| folder);
    [".env.example", ".env.sample", ".env.template"]
        .into_iter()
        .find_map(|name| {
            let file = format!("{folder}/{name}");
            let file = file.trim_start_matches('/');
            let text = read(&resolve_any(project, file).ok()?, file).ok()??;
            parse(text.expose_secret()).ok()
        })
}

fn read(path: &Path, file: &str) -> Result<Option<SecretString>> {
    let source = match File::open(path) {
        Ok(source) => source,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let not_text = || Error::NotText(file.to_owned());
    let size = source.metadata()?.len();
    if size > MAX_SIZE {
        return Err(not_text());
    }
    // The spare byte lets the read end without growing the buffer, which would leave a copy.
    let capacity = usize::try_from(size).map_err(|_| not_text())? + 1;
    let mut bytes = Zeroizing::new(Vec::with_capacity(capacity));
    source.take(MAX_SIZE).read_to_end(&mut bytes)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| not_text())?;
    Ok(Some(SecretString::from(text)))
}

/// Writes a private file of a project, replacing it in one step, so that readers never see half
/// of it. Only the current user and the system can open it.
pub fn write_private(project: &Path, file: &str, text: &SecretString) -> Result<Digest> {
    let path = resolve(project, file)?;
    let folder = path.parent().unwrap_or(project);
    fs::create_dir_all(folder)?;
    // Named like an env file, so that the usual `.env*` ignore rules also cover it.
    let random = u64::from_le_bytes(kryv_crypto::random_bytes()?);
    let temporary = folder.join(format!("{TEMPORARY}{random:016x}"));
    let result = fill(&temporary, text).and_then(|()| fs::rename(&temporary, &path));
    if let Err(error) = result {
        let _ = fs::remove_file(&temporary);
        return Err(error.into());
    }
    Ok(digest(text))
}

/// Writes a file that only the user can open. Fails if it exists.
pub fn write_new(path: &Path, text: &SecretString) -> std::io::Result<()> {
    let mut file = kryv_platform::create_private(path)?;
    let written = file.write_all(text.expose_secret().as_bytes());
    if written.is_err() {
        drop(file);
        let _ = fs::remove_file(path);
    }
    written
}

fn fill(path: &Path, text: &SecretString) -> std::io::Result<()> {
    let mut file = kryv_platform::create_private(path)?;
    file.write_all(text.expose_secret().as_bytes())?;
    file.sync_all()
}

/// Turns a relative path into a real one. Paths come from the vault, which may come from a
/// backup made by someone else, so they must not reach outside the project or name a file that
/// something could execute.
pub(crate) fn resolve(project: &Path, file: &str) -> Result<PathBuf> {
    let name = file.rsplit('/').next().unwrap_or_default();
    if !is_env_name(name) {
        return Err(Error::InvalidPath(file.to_owned()));
    }
    resolve_any(project, file)
}

fn resolve_any(project: &Path, file: &str) -> Result<PathBuf> {
    let invalid = || Error::InvalidPath(file.to_owned());
    let mut path = project.to_owned();
    for part in file.split('/') {
        let is_safe = !part.is_empty()
            && !matches!(part, "." | "..")
            && !part.eq_ignore_ascii_case(".git")
            && !part.ends_with(['.', ' '])
            && !part.contains(|c: char| c.is_control() || r#"\:*?"<>|"#.contains(c))
            && !is_device(part);
        if !is_safe {
            return Err(invalid());
        }
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(Error::Link(file.to_owned()));
            }
            Ok(_) if part.contains('~') && !is_listed(&path)? => return Err(invalid()),
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
    }
    Ok(path)
}

/// Whether the folder of a file shows it with this name. Windows also answers to short names, such
/// as `GIT~1` for `.git`, which would hide from the other checks what the path really is.
fn is_listed(path: &Path) -> Result<bool> {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Ok(false);
    };
    let name = name.to_string_lossy().to_lowercase();
    for entry in fs::read_dir(folder)? {
        if entry?.file_name().to_string_lossy().to_lowercase() == name {
            return Ok(true);
        }
    }
    Ok(false)
}
