use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

use zeroize::Zeroizing;

pub(crate) fn create_private(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

pub(crate) fn is_private(path: &Path) -> io::Result<bool> {
    let metadata = std::fs::metadata(path)?;
    #[cfg(unix)]
    return Ok(std::os::unix::fs::PermissionsExt::mode(&metadata.permissions()) & 0o077 == 0);
    #[cfg(not(unix))]
    Ok(metadata.is_file())
}

/// The systems that are not Windows have no common way to ask.
pub(crate) fn is_remote(_: &Path) -> bool {
    false
}

pub(crate) fn system_version() -> String {
    std::env::consts::OS.to_owned()
}

pub(crate) fn store_secret(_: &str, _: &[u8]) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

pub(crate) fn load_secret(_: &str) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
    Err(io::ErrorKind::Unsupported.into())
}

pub(crate) fn delete_secret(_: &str) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

pub(crate) fn protect(_: &str, _: &[u8]) -> io::Result<Vec<u8>> {
    Err(io::ErrorKind::Unsupported.into())
}

pub(crate) fn unprotect(_: &str, _: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
    Err(io::ErrorKind::Unsupported.into())
}

pub(crate) fn open_in_browser(_: &str) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

pub(crate) fn show_error(_: &str, _: &str) {}

pub(crate) fn terminal_width(_: crate::Output) -> Option<usize> {
    // Shells that know it can export it. Without it, the terminal breaks the lines.
    std::env::var("COLUMNS").ok()?.parse().ok()
}

pub(crate) fn leave_ctrl_c_to_children() -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

pub(crate) fn restrict_dll_search() -> io::Result<()> {
    Ok(())
}

pub(crate) fn keep_heap_out_of_crash_reports() -> io::Result<()> {
    Ok(())
}
