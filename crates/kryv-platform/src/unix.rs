//! What Linux and macOS do in the same way.

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use kryv_crypto::ComputerKey;
use zeroize::Zeroizing;

#[cfg(target_os = "linux")]
use crate::linux as system;
#[cfg(target_os = "macos")]
use crate::macos as system;

pub(crate) use system::{
    delete_secret, is_remote, keep_heap_out_of_crash_reports, load_secret, store_secret,
    system_version,
};

/// Variables that the start program of an AppImage changes for the libraries that it carries. The programs of
/// the system must not get them.
const CARRIED: [&str; 14] = [
    "LD_LIBRARY_PATH",
    "GDK_BACKEND",
    "GDK_PIXBUF_MODULE_FILE",
    "GIO_EXTRA_MODULES",
    "GSETTINGS_SCHEMA_DIR",
    "GTK_DATA_PREFIX",
    "GTK_EXE_PREFIX",
    "GTK_IM_MODULE_FILE",
    "GTK_PATH",
    "GTK_THEME",
    "PERLLIB",
    "PYTHONHOME",
    "PYTHONPATH",
    "QT_PLUGIN_PATH",
];

pub(crate) fn create_private(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

pub(crate) fn create_private_folder(path: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)
}

pub(crate) fn is_private(path: &Path) -> io::Result<bool> {
    Ok(fs::metadata(path)?.mode() & 0o077 == 0)
}

/// The path, or the nearest folder above it that exists.
pub(crate) fn existing(path: &Path) -> Option<&Path> {
    path.ancestors().find(|path| path.exists())
}

pub(crate) fn protect(purpose: &str, secret: &[u8]) -> io::Result<Vec<u8>> {
    let (key, computer) = computer_key(true)?;
    key.seal(purpose, &computer, secret)
        .map_err(io::Error::other)
}

pub(crate) fn unprotect(purpose: &str, protected: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
    let (key, computer) = computer_key(false)?;
    key.open(purpose, &computer, protected)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// Only what is going to be protected creates the key. A new one could not read anything, and would hide that the
/// other one is missing.
fn computer_key(create: bool) -> io::Result<(ComputerKey, Vec<u8>)> {
    let (secret, computer) = system::computer_secret(create)?;
    let key = ComputerKey::from_bytes(&secret)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok((key, computer))
}

/// A new secret for [`computer_key`].
pub(crate) fn new_secret() -> io::Result<Zeroizing<Vec<u8>>> {
    let bytes: [u8; ComputerKey::LENGTH] = kryv_crypto::random_bytes().map_err(io::Error::other)?;
    Ok(Zeroizing::new(Zeroizing::new(bytes).to_vec()))
}

pub(crate) fn open_in_browser(url: &str) -> io::Result<()> {
    let program = program(system::OPENER).ok_or(io::ErrorKind::NotFound)?;
    let mut command = Command::new(program);
    clean_environment(&mut command);
    let mut child = command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // It can last as long as the browser. Nobody needs its answer, but it stays in the list of processes
    // until somebody asks.
    thread::spawn(move || child.wait());
    Ok(())
}

pub(crate) fn clean_environment(command: &mut Command) {
    let Some(carried) = env::var_os("APPDIR").filter(|folder| !folder.is_empty()) else {
        return;
    };
    for (name, value) in env::vars_os() {
        if CARRIED.iter().any(|carried| name == *carried) {
            command.env_remove(name);
        } else if let Some(value) = without(&value, Path::new(&carried)) {
            match value.is_empty() {
                true => command.env_remove(name),
                false => command.env(name, value),
            };
        }
    }
}

/// A list of paths without the ones inside a folder. `None` if there are none.
fn without(list: &OsStr, folder: &Path) -> Option<OsString> {
    let is_inside = |path: &PathBuf| path.starts_with(folder);
    if !env::split_paths(list).any(|path| is_inside(&path)) {
        return None;
    }
    env::join_paths(env::split_paths(list).filter(|path| !is_inside(path))).ok()
}

/// Finds a program in `PATH`, without the current folder.
fn program(name: &str) -> Option<PathBuf> {
    let folders = env::var_os("PATH")?;
    env::split_paths(&folders)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(name))
        .find(|path| path.is_file())
}

pub(crate) fn computer_name() -> String {
    let mut name = [0u8; 256];
    // SAFETY: the buffer is writable, and its last byte stays out so that it always ends in zero.
    let result = unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len() - 1) };
    if result != 0 {
        return String::new();
    }
    let length = name.iter().position(|byte| *byte == 0).unwrap_or(0);
    let name = String::from_utf8_lossy(&name[..length]);
    // macOS adds the domain of the local network.
    name.split('.').next().unwrap_or_default().to_owned()
}

/// A terminal is the only place that always exists.
pub(crate) fn show_error(title: &str, text: &str) {
    let _ = writeln!(io::stderr(), "{title}: {text}");
}

pub(crate) fn terminal_width(output: crate::Output) -> Option<usize> {
    let descriptor = match output {
        crate::Output::Standard => io::stdout().as_raw_fd(),
        crate::Output::Error => io::stderr().as_raw_fd(),
    };
    let mut size = libc::winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: the structure outlives the call, which fails with anything that is not a terminal.
    let result = unsafe { libc::ioctl(descriptor, libc::TIOCGWINSZ, &raw mut size) };
    (result == 0 && size.ws_col > 0).then_some(usize::from(size.ws_col))
}

pub(crate) fn restrict_dll_search() -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_folders_of_the_appimage_leave_a_list() {
        let without = |list: &str| without(OsStr::new(list), Path::new("/tmp/.mount_fake"));
        assert_eq!(without("/usr/bin:/tmp/.mount_fakes"), None);
        assert_eq!(without("en_US.UTF-8"), None);
        assert_eq!(
            without("/tmp/.mount_fake/usr/bin:/usr/bin:/bin"),
            Some("/usr/bin:/bin".into())
        );
        assert_eq!(without("/tmp/.mount_fake/usr/lib"), Some("".into()));
    }
}
