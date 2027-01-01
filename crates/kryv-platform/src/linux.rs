//! Secrets in the keyring of the kernel, and the rest that only Linux has.
//!
//! The Secret Service would need a desktop and a program that answers on the bus of the session, which a
//! server or a remote terminal do not have. The keyring of the kernel is always there, never touches the disk, and
//! protects the same: in both, the other programs of the user can read a secret.

use std::env;
use std::ffi::{CString, c_char, c_long};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use crate::unix::{create_private, create_private_folder, existing, new_secret};

pub(crate) const OPENER: &str = "xdg-open";

/// The keyring of the user, which all of their sessions share.
const KEYRING: c_long = libc::KEY_SPEC_USER_KEYRING as c_long;
const SESSION_KEYRING: c_long = libc::KEY_SPEC_SESSION_KEYRING as c_long;
const KIND: &[u8] = b"user\0";

/// Everything except changing the owner, for whoever has the key at hand and for the user. The keyring
/// gives by default nothing to a process of the user whose session does not include it, such as one that
/// `cron` or `su` started.
const ACCESS: c_long = 0x3f3f_0000;

/// Seconds that a secret lasts without being used, a bit more than the longest session of Kryv. The keyring can
/// outlive the sessions of the user.
const IDLE: c_long = 20 * 60;

/// Longest secret that is read. They have 32 bytes.
const MOST: usize = 4096;

const COMPUTER_FILE: &str = "computer-key";

pub(crate) fn store_secret(name: &str, secret: &[u8]) -> io::Result<()> {
    let name = text(name)?;
    // SAFETY: both texts end in zero, and the length is the one of the secret. The kernel copies them.
    let key = check(unsafe {
        libc::syscall(
            libc::SYS_add_key,
            KIND.as_ptr().cast::<c_char>(),
            name.as_ptr(),
            secret.as_ptr(),
            secret.len(),
            KEYRING,
        )
    })
    .map_err(explained)?;
    let prepared = allow_user(key)
        .or_else(|_| {
            // The session of the process, as one of `systemd`, may not have the keyring of the user.
            control(libc::KEYCTL_LINK, KEYRING, SESSION_KEYRING)?;
            allow_user(key)
        })
        .and_then(|_| control(libc::KEYCTL_SET_TIMEOUT, key, IDLE));
    if let Err(error) = prepared {
        let _ = control(libc::KEYCTL_UNLINK, key, KEYRING);
        return Err(error);
    }
    Ok(())
}

fn allow_user(key: c_long) -> io::Result<c_long> {
    control(libc::KEYCTL_SETPERM, key, ACCESS)
}

/// The operations that take only numbers.
fn control(operation: u32, first: c_long, second: c_long) -> io::Result<c_long> {
    // SAFETY: the callers use only operations without pointers.
    check(unsafe { libc::syscall(libc::SYS_keyctl, c_long::from(operation), first, second) })
}

pub(crate) fn load_secret(name: &str) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
    let Some(key) = find(name)? else {
        return Ok(None);
    };
    let mut secret = Zeroizing::new(vec![0; MOST]);
    // SAFETY: the buffer is writable and its real size is given.
    let read = check(unsafe {
        libc::syscall(
            libc::SYS_keyctl,
            c_long::from(libc::KEYCTL_READ),
            key,
            secret.as_mut_ptr(),
            secret.len(),
        )
    });
    match read {
        // The kernel answers with the whole length, also when it does not fit.
        Ok(length) => match usize::try_from(length) {
            Ok(length) if length <= MOST => {
                secret.truncate(length);
                // It is in use. If it fails, it only ends earlier.
                let _ = control(libc::KEYCTL_SET_TIMEOUT, key, IDLE);
                Ok(Some(secret))
            }
            _ => Err(ErrorKind::InvalidData.into()),
        },
        Err(error) if is_gone(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) fn delete_secret(name: &str) -> io::Result<()> {
    let Some(key) = find(name)? else {
        return Ok(());
    };
    // Revoked first: somebody else could have it in another keyring.
    let revoked = control(libc::KEYCTL_REVOKE, key, 0);
    match revoked.and_then(|_| control(libc::KEYCTL_UNLINK, key, KEYRING)) {
        Err(error) if !is_gone(&error) => Err(error),
        _ => Ok(()),
    }
}

fn find(name: &str) -> io::Result<Option<c_long>> {
    let name = text(name)?;
    // SAFETY: both texts end in zero and outlive the call, and the last keyring may be none.
    let found = check(unsafe {
        libc::syscall(
            libc::SYS_keyctl,
            c_long::from(libc::KEYCTL_SEARCH),
            KEYRING,
            KIND.as_ptr().cast::<c_char>(),
            name.as_ptr(),
            0 as c_long,
        )
    });
    match found {
        Ok(key) => Ok(Some(key)),
        Err(error) if is_gone(&error) => Ok(None),
        Err(error) => Err(explained(error)),
    }
}

fn is_gone(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(libc::ENOKEY | libc::EKEYREVOKED | libc::EKEYEXPIRED)
    )
}

/// Containers usually block these calls, and "operation not permitted" would say nothing.
fn explained(error: io::Error) -> io::Error {
    match error.raw_os_error() {
        Some(libc::EPERM | libc::ENOSYS | libc::EACCES) => io::Error::new(
            error.kind(),
            format!(
                "the keyring of the kernel, where Kryv keeps the open session, is blocked here ({error})"
            ),
        ),
        _ => error,
    }
}

fn check(result: c_long) -> io::Result<c_long> {
    match result {
        -1 => Err(io::Error::last_os_error()),
        result => Ok(result),
    }
}

fn text(text: &str) -> io::Result<CString> {
    CString::new(text).map_err(|_| ErrorKind::InvalidInput.into())
}

/// The secret of this user, in a file apart from the vault, and the identity of this computer. Neither a
/// copy of the data folder nor one of the whole home works elsewhere. Linux has nothing better that is always
/// there, and the vault key is still needed to reach what this protects.
pub(crate) fn computer_secret(create: bool) -> io::Result<(Zeroizing<Vec<u8>>, Vec<u8>)> {
    let folder = config_folder().ok_or(ErrorKind::NotFound)?;
    let path = folder.join(COMPUTER_FILE);
    let secret = match read_private(&path) {
        Err(error) if error.kind() == ErrorKind::NotFound && create => {
            create_secret(&folder, &path)?
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err(io::Error::new(
                ErrorKind::NotFound,
                format!("{} does not exist", path.display()),
            ));
        }
        secret => secret?,
    };
    // Without it, which is rare, only the file counts.
    let computer = fs::read("/etc/machine-id").unwrap_or_default();
    Ok((secret, computer))
}

fn create_secret(folder: &Path, path: &Path) -> io::Result<Zeroizing<Vec<u8>>> {
    create_private_folder(folder)?;
    let secret = new_secret()?;
    let random = new_secret()?;
    let suffix: String = random[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    // With its contents from the first moment, and without replacing the one of another program that was faster.
    let temporary = folder.join(format!("{COMPUTER_FILE}-{suffix}"));
    let written = create_private(&temporary)
        .and_then(|mut file| {
            file.write_all(&secret)?;
            file.sync_all()
        })
        .and_then(|()| fs::hard_link(&temporary, path));
    let _ = fs::remove_file(&temporary);
    match written {
        Err(error) if error.kind() == ErrorKind::AlreadyExists => read_private(path),
        written => written.map(|()| secret),
    }
}

/// Reads the file only if nobody else could have written it or read it.
fn read_private(path: &Path) -> io::Result<Zeroizing<Vec<u8>>> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)?;
    // SAFETY: takes no arguments and cannot fail.
    let user = unsafe { libc::geteuid() };
    let metadata = file.metadata()?;
    if metadata.uid() != user || metadata.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            format!("other users can open {}", path.display()),
        ));
    }
    let mut secret = Zeroizing::new(Vec::with_capacity(MOST));
    file.take(MOST as u64).read_to_end(&mut secret)?;
    Ok(secret)
}

fn config_folder() -> Option<PathBuf> {
    let absolute = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let base = absolute("XDG_CONFIG_HOME").or_else(|| Some(absolute("HOME")?.join(".config")))?;
    Some(base.join("kryv"))
}

pub(crate) fn is_remote(path: &Path) -> bool {
    /// NFS, SMB, CIFS, AFS, Ceph, Coda, and 9P, with which a virtual machine shares folders of its host.
    const REMOTE: [i64; 8] = [
        0x6969,
        0x517b,
        0xff53_4d42,
        0xfe53_4d42,
        0x5346_414f,
        0x00c3_6400,
        0x7375_7245,
        0x0102_1997,
    ];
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
    // Its type is not the same in every architecture.
    let kind = i64::from(info.f_type as u32);
    REMOTE.contains(&kind)
}

pub(crate) fn system_version() -> String {
    let text = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let name = text
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .map(|name| name.trim_matches('"'));
    match name {
        Some(name) if !name.is_empty() => format!("Linux, {name}"),
        _ => "Linux".to_owned(),
    }
}

/// No crash leaves a copy of the memory, and the other programs of the user cannot read it while this runs. The
/// programs that this one starts are not affected.
pub(crate) fn keep_heap_out_of_crash_reports() -> io::Result<()> {
    // SAFETY: takes only numbers.
    check(c_long::from(unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0)
    }))?;
    Ok(())
}
