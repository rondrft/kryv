//! Secrets in the keychain, and the rest that only macOS has.

use std::ffi::CString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use security_framework::base::Error;
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};
use zeroize::Zeroizing;

use crate::unix::{existing, new_secret};

pub(crate) const OPENER: &str = "open";

const SERVICE: &str = "dev.kryv";
const COMPUTER_NAME: &str = "computer-key";

/// `errSecItemNotFound`.
const NOT_FOUND: i32 = -25300;

/// The keychain is a file that the system encrypts. Unlike in the other systems, the secret stays until Kryv
/// deletes it, and what it opens is only valid for 15 minutes.
pub(crate) fn store_secret(name: &str, secret: &[u8]) -> io::Result<()> {
    set_generic_password(SERVICE, checked(name)?, secret).map_err(io::Error::other)
}

pub(crate) fn load_secret(name: &str) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
    match get_generic_password(SERVICE, checked(name)?) {
        Ok(secret) => Ok(Some(Zeroizing::new(secret))),
        Err(error) if is_not_found(&error) => Ok(None),
        Err(error) => Err(io::Error::other(error)),
    }
}

pub(crate) fn delete_secret(name: &str) -> io::Result<()> {
    match delete_generic_password(SERVICE, checked(name)?) {
        Err(error) if !is_not_found(&error) => Err(io::Error::other(error)),
        _ => Ok(()),
    }
}

/// The keychain takes the length of a name, and accepts a NUL inside. The other systems cannot.
fn checked(name: &str) -> io::Result<&str> {
    if name.contains('\0') {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(name)
}

fn is_not_found(error: &Error) -> bool {
    error.code() == NOT_FOUND
}

/// The keychain keeps the secret, which does not leave this computer with a copy of the data folder.
pub(crate) fn computer_secret(create: bool) -> io::Result<(Zeroizing<Vec<u8>>, Vec<u8>)> {
    if let Some(secret) = load_secret(COMPUTER_NAME)? {
        return Ok((secret, Vec::new()));
    }
    if !create {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "the keychain does not have the key of this computer",
        ));
    }
    store_secret(COMPUTER_NAME, &new_secret()?)?;
    // Another program could have stored its own at the same time.
    let secret = load_secret(COMPUTER_NAME)?.ok_or(io::ErrorKind::NotFound)?;
    Ok((secret, Vec::new()))
}

pub(crate) fn is_remote(path: &Path) -> bool {
    let Some(Ok(path)) = existing(path).map(|path| CString::new(path.as_os_str().as_bytes()))
    else {
        return false;
    };
    let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the path ends in zero, and both outlive the call.
    if unsafe { libc::statfs(path.as_ptr(), info.as_mut_ptr()) } != 0 {
        return false;
    }
    // SAFETY: the call succeeded, so the structure is complete.
    let info = unsafe { info.assume_init() };
    info.f_flags & libc::MNT_LOCAL as u32 == 0
}

pub(crate) fn system_version() -> String {
    const FILE: &str = "/System/Library/CoreServices/SystemVersion.plist";
    let text = fs::read_to_string(FILE).unwrap_or_default();
    let version = text
        .split_once("<key>ProductVersion</key>")
        .and_then(|(_, rest)| rest.split_once("<string>"))
        .and_then(|(_, rest)| rest.split_once("</string>"));
    match version {
        Some((version, _)) => format!("macOS {version}"),
        None => "macOS".to_owned(),
    }
}

/// The reports of macOS have no heap, and it writes a copy of the memory only if the user asks for it.
pub(crate) fn keep_heap_out_of_crash_reports() -> io::Result<()> {
    Ok(())
}
