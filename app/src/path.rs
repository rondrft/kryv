//! Adds the folder of the `kryv` command to the `PATH` of the user, for the installer, and takes it out.
//!
//! The installer cannot do it by itself: its strings hold 1023 characters, and a longer `PATH`
//! would lose the rest. The value is read and written here as Windows keeps it, so every other
//! entry stays as it was, whatever it contains.

use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::process::ExitCode;
use std::{env, io};

use winreg::enums::{HKEY_CURRENT_USER, REG_EXPAND_SZ, REG_SZ, RegType};
use winreg::{RegKey, RegValue};

/// Folder of the command, next to this program. It is apart so that `PATH` offers nothing else, such
/// as the uninstaller.
const COMMANDS: &str = "bin";
const VALUE: &str = "Path";
const SEPARATOR: u16 = b';' as u16;
/// Windows cannot hand a longer variable to a program.
const MAX_LENGTH: usize = 32_766;

/// Exit code for a `PATH` that already was as asked, so that the installer knows whether the
/// entry is its own.
const UNCHANGED: u8 = 2;

/// Handles `--add-to-path`, which adds the folder of the command, `--remove-from-path ENTRY`, and
/// `--is-in-path FOLDER`, which changes nothing and ends as if it had if the folder is there. `environment` is the key that holds the `PATH` of the user. Returns
/// nothing if the arguments ask for something else.
pub fn request(
    arguments: impl IntoIterator<Item = OsString>,
    environment: impl FnOnce() -> io::Result<RegKey>,
) -> Option<ExitCode> {
    let arguments: Vec<OsString> = arguments.into_iter().collect();
    let changed = match arguments.as_slice() {
        [action] if action == "--add-to-path" => env::current_exe().and_then(|program| {
            let folder = program.parent().ok_or(io::ErrorKind::NotFound)?;
            add(&environment()?, &folder.join(COMMANDS))
        }),
        [action, entry] if action == "--remove-from-path" => {
            environment().and_then(|environment| remove(&environment, entry))
        }
        [action, folder] if action == "--is-in-path" => {
            environment().and_then(|environment| contains(&environment, Path::new(folder)))
        }
        _ => return None,
    };
    Some(match changed {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(UNCHANGED),
        Err(_) => ExitCode::FAILURE,
    })
}

/// The key that holds the variables of the user.
pub fn user_environment() -> io::Result<RegKey> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey("Environment")?;
    Ok(key)
}

/// Adds a folder at the end, unless an entry already names it. Returns whether it was added.
pub fn add(environment: &RegKey, folder: &Path) -> io::Result<bool> {
    let entry: Vec<u16> = folder.as_os_str().encode_wide().collect();
    // Windows would split it or expand it.
    if entry
        .iter()
        .any(|unit| b";%\"".map(u16::from).contains(unit))
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let (kind, mut text) = read(environment)?;
    if names(&text, &entry) {
        return Ok(false);
    }
    match text.last() {
        None => text.extend(entry),
        // Keeps the separator last, so that removing the entry leaves the value as it was.
        Some(&SEPARATOR) => {
            text.extend(entry);
            text.push(SEPARATOR);
        }
        Some(_) => {
            text.push(SEPARATOR);
            text.extend(entry);
        }
    }
    if text.len() > MAX_LENGTH {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    write(environment, kind, text)?;
    Ok(true)
}

/// Returns whether an entry names the folder, however it is written.
pub fn contains(environment: &RegKey, folder: &Path) -> io::Result<bool> {
    let entry: Vec<u16> = folder.as_os_str().encode_wide().collect();
    let (_, text) = read(environment)?;
    Ok(names(&text, &entry))
}

fn names(text: &[u16], entry: &[u16]) -> bool {
    let wanted = normalized(entry);
    text.split(|unit| *unit == SEPARATOR)
        .any(|entry| normalized(entry) == wanted)
}

/// Removes an entry that [`add`] added. Returns whether it was there, written exactly like that.
pub fn remove(environment: &RegKey, entry: &OsStr) -> io::Result<bool> {
    let entry: Vec<u16> = entry.encode_wide().collect();
    if entry.is_empty() {
        return Ok(false);
    }
    let (kind, mut text) = read(environment)?;
    let mut found = None;
    let mut start = 0;
    for part in text.split(|unit| *unit == SEPARATOR) {
        if part == entry {
            found = Some(start..start + part.len());
        }
        start += part.len() + 1;
    }
    let Some(mut range) = found else {
        return Ok(false);
    };
    // One separator goes with it.
    if range.end < text.len() {
        range.end += 1;
    } else if range.start > 0 {
        range.start -= 1;
    }
    text.drain(range);
    if text.is_empty() {
        environment.delete_value(VALUE)?;
    } else {
        write(environment, kind, text)?;
    }
    Ok(true)
}

fn read(environment: &RegKey) -> io::Result<(RegType, Vec<u16>)> {
    let value = match environment.get_raw_value(VALUE) {
        Ok(value) => value,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok((REG_EXPAND_SZ, Vec::new()));
        }
        Err(error) => return Err(error),
    };
    if !matches!(value.vtype, REG_SZ | REG_EXPAND_SZ) || value.bytes.len() % 2 != 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let (units, _) = value.bytes.as_chunks();
    let units = units.iter().map(|unit| u16::from_le_bytes(*unit));
    // Windows reads up to the first zero.
    Ok((value.vtype, units.take_while(|unit| *unit != 0).collect()))
}

fn write(environment: &RegKey, kind: RegType, mut text: Vec<u16>) -> io::Result<()> {
    text.push(0);
    let bytes: Vec<u8> = text.into_iter().flat_map(u16::to_le_bytes).collect();
    let value = RegValue {
        vtype: kind,
        bytes: Cow::Owned(bytes),
    };
    environment.set_raw_value(VALUE, &value)
}

/// The folder that an entry names, to compare it with another one.
fn normalized(entry: &[u16]) -> String {
    let text = String::from_utf16_lossy(entry)
        .replace('"', "")
        .replace('/', "\\");
    expanded(text.trim()).trim_end_matches('\\').to_lowercase()
}

/// Replaces `%NAME%` like Windows does, which leaves unknown names as they are.
fn expanded(text: &str) -> String {
    let mut result = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('%') {
        result.push_str(before);
        let value = after.split_once('%').and_then(|(name, tail)| {
            let value = (!name.is_empty()).then(|| env::var(name).ok())??;
            Some((value, tail))
        });
        match value {
            Some((value, tail)) => {
                result.push_str(&value);
                rest = tail;
            }
            None => {
                result.push('%');
                rest = after;
            }
        }
    }
    result + rest
}
