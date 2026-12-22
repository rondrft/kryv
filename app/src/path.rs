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

use kryv_platform::path_list;
use winreg::enums::{HKEY_CURRENT_USER, REG_EXPAND_SZ, REG_SZ, RegType};
use winreg::{RegKey, RegValue};

/// Folder of the command, next to this program. It is apart so that `PATH` offers nothing else, such
/// as the uninstaller.
const COMMANDS: &str = "bin";
const VALUE: &str = "Path";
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
    let (kind, mut text) = read(environment)?;
    let was_added =
        path_list::insert(&mut text, &wide(folder)).ok_or(io::ErrorKind::InvalidInput)?;
    if text.len() > MAX_LENGTH {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    if was_added {
        write(environment, kind, text)?;
    }
    Ok(was_added)
}

/// Returns whether an entry names the folder, however it is written.
pub fn contains(environment: &RegKey, folder: &Path) -> io::Result<bool> {
    Ok(path_list::contains(&read(environment)?.1, &wide(folder)))
}

/// Removes an entry that [`add`] added. Returns whether it was there, written exactly like that.
pub fn remove(environment: &RegKey, entry: &OsStr) -> io::Result<bool> {
    let (kind, mut text) = read(environment)?;
    let was_removed = path_list::remove(&mut text, &wide(entry));
    if was_removed && text.is_empty() {
        environment.delete_value(VALUE)?;
    } else if was_removed {
        write(environment, kind, text)?;
    }
    Ok(was_removed)
}

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().collect()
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
