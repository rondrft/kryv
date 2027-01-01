//! Operating system calls that Kryv needs and the standard library lacks.
//!
//! This is the only crate with unsafe code. It exposes a few safe operations and nothing else:
//! creating a file that only the current user can open, keeping a secret for the current logon
//! session, encrypting one for the current user, opening a page in the browser, leaving Ctrl+C to a
//! child process, measuring the terminal, loading DLLs from System32 only, keeping the heap out of
//! crash reports, preparing the window of the application, keeping it out of screenshots, waiting
//! for changes in a registry key, and talking to the running application. The text of `PATH` is here
//! too, because only Windows writes it like this.
//!
//! What a system does not have fails with [`io::ErrorKind::Unsupported`] or does nothing, and the
//! function says which.

#[cfg(all(windows, feature = "window"))]
mod capture;
pub mod path_list;
#[cfg(all(windows, feature = "window"))]
mod registry;
#[cfg(all(windows, feature = "window"))]
mod signal;
#[cfg(all(unix, feature = "window"))]
#[path = "signal_unix.rs"]
mod signal;
#[cfg(all(windows, feature = "window"))]
mod window;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as imp;

use std::fs::File;
use std::io;
use std::path::Path;

use zeroize::Zeroizing;

#[cfg(all(windows, feature = "window"))]
pub use capture::hide_from_capture;
/// Whether [`hide_from_capture`] works in this system. Linux has nothing for it, and macOS 15 and later ignore
/// what there was.
#[cfg(feature = "window")]
pub const HIDES_FROM_CAPTURE: bool = cfg!(windows);

/// Only Windows can keep a window out of screenshots.
#[cfg(all(unix, feature = "window"))]
pub fn hide_from_capture(_: raw_window_handle::WindowHandle<'_>, _: bool) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(all(windows, feature = "window"))]
pub use registry::watch_user_key;
#[cfg(feature = "window")]
pub use signal::{Signal, notify_signal, send_signal};
#[cfg(all(windows, feature = "window"))]
pub use window::{
    WindowShape, before_first_window, is_being_moved, show_through, side_border, window_shape,
};

/// Creates a file that only the current user and the system can open. Fails if it exists.
pub fn create_private(path: &Path) -> io::Result<File> {
    imp::create_private(path)
}

/// Creates a folder, and the ones above it, that only the current user can open. Nothing changes if it exists.
/// In Windows it has the permissions of the folder above, which the data folders of each user already limit.
pub fn create_private_folder(path: &Path) -> io::Result<()> {
    imp::create_private_folder(path)
}

/// Whether only the current user, the system and its administrators can open a file.
pub fn is_private(path: &Path) -> io::Result<bool> {
    imp::is_private(path)
}

/// Whether the path is in a drive of another computer.
pub fn is_remote(path: &Path) -> bool {
    imp::is_remote(path)
}

/// Name, version and architecture of the system, without anything about this computer.
pub fn system_version() -> String {
    format!("{} {}", imp::system_version(), std::env::consts::ARCH)
}

/// The name that the user gave to this computer. Empty if it does not say.
pub fn computer_name() -> String {
    imp::computer_name()
}

/// Keeps a secret under `name` until the user logs off, without writing it to disk. Linux also forgets it when
/// nobody reads it for 20 minutes. macOS has only its keychain, which is an encrypted file, and keeps it until
/// [`delete_secret`].
///
/// It replaces any other under the same name. A name with a NUL fails with [`io::ErrorKind::InvalidInput`], here and in
/// the other two functions.
pub fn store_secret(name: &str, secret: &[u8]) -> io::Result<()> {
    imp::store_secret(name, secret)
}

/// Returns the secret kept under `name`, if any.
pub fn load_secret(name: &str) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
    imp::load_secret(name)
}

/// Forgets the secret kept under `name`. Succeeds if there is none.
pub fn delete_secret(name: &str) -> io::Result<()> {
    imp::delete_secret(name)
}

/// Encrypts a secret so that only the current user of this computer can read it, even if somebody
/// copies the result. `purpose` has to be the same to read it. Windows does it with the password of the
/// user. Linux uses a key in another folder and the identity of the computer, so a copy of the whole disk
/// can read it. macOS keeps that key in the keychain.
pub fn protect(purpose: &str, secret: &[u8]) -> io::Result<Vec<u8>> {
    imp::protect(purpose, secret)
}

/// Reads a secret encrypted by [`protect`].
pub fn unprotect(purpose: &str, protected: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
    imp::unprotect(purpose, protected)
}

/// Shows an error in a window of Windows, for a program that cannot open its own, and waits until it
/// is closed. The other systems write it in the terminal.
pub fn show_error(title: &str, text: &str) {
    imp::show_error(title, text);
}

/// Where a program writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// The results.
    Standard,
    /// The notices and the errors.
    Error,
}

/// Columns of the terminal that shows an output. `None` if it is not a terminal, or if it does not
/// say.
pub fn terminal_width(output: Output) -> Option<usize> {
    imp::terminal_width(output)
}

/// Opens a page in the browser of the user. Refuses anything that is not a web address, because the
/// system would run it.
pub fn open_in_browser(url: &str) -> io::Result<()> {
    let is_web = url.starts_with("https://") || url.starts_with("http://");
    let is_plain = url
        .bytes()
        .all(|byte| byte.is_ascii_graphic() && byte != b'"');
    if !is_web || !is_plain {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    imp::open_in_browser(url)
}

/// Prepares a program of the system to start without the libraries that an AppImage carries, which are
/// for Kryv and could be older than the ones that it needs. Does nothing anywhere else.
#[cfg(unix)]
pub fn clean_environment(command: &mut std::process::Command) {
    imp::clean_environment(command);
}

/// Makes this process survive Ctrl+C, which child processes still receive.
#[cfg(windows)]
pub fn leave_ctrl_c_to_children() -> io::Result<()> {
    imp::leave_ctrl_c_to_children()
}

/// Makes this process load DLLs named without a path from System32 only, never from the folder of
/// the program, the current folder or `PATH`, where somebody else may have put a file of that name.
/// Elsewhere there is nothing to restrict.
pub fn restrict_dll_search() -> io::Result<()> {
    imp::restrict_dll_search()
}

/// Tells Windows Error Reporting to leave the heap of this process out of the dump of a crash, where
/// copies of the password and of revealed values can remain. In Linux, a crash leaves no dump and the other
/// programs of the user cannot read the memory of this one. In macOS there is nothing to change.
pub fn keep_heap_out_of_crash_reports() -> io::Result<()> {
    imp::keep_heap_out_of_crash_reports()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    #[test]
    fn only_web_pages_are_opened() {
        for url in [
            "file:///C:/Windows/System32/calc.exe",
            "calc.exe",
            "ms-settings:",
            "https://kryv.example/\" --flag",
            "https://kryv.example/a b",
            "https://kryv.example/\r\n",
            "",
        ] {
            assert!(super::open_in_browser(url).is_err(), "opened {url:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_protected_secret_is_only_for_its_purpose() {
        let secret = b"not a real secret";
        let protected = super::protect("test/one", secret).unwrap();
        assert!(!protected.windows(6).any(|part| part == b"secret"));
        assert_eq!(
            super::unprotect("test/one", &protected).unwrap().as_slice(),
            secret
        );
        assert!(super::unprotect("test/two", &protected).is_err());
        let mut changed = protected.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(super::unprotect("test/one", &changed).is_err());
        assert!(super::unprotect("test/one", b"").is_err());
    }
}
