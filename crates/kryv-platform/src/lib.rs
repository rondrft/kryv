//! Operating system calls that Kryv needs and the standard library lacks.
//!
//! This is the only crate with unsafe code. It exposes a few safe operations and nothing else:
//! creating a file that only the current user can open, keeping a secret for the current logon
//! session, encrypting one for the current user, opening a page in the browser, leaving Ctrl+C to a child process, measuring the terminal, loading DLLs from System32 only, keeping the heap out
//! of crash reports, preparing the window of the application, keeping it out of screenshots, waiting for changes in a registry
//! key, and asking the running application to close. The text of `PATH` is here too, because only
//! Windows writes it like this.

#[cfg(all(windows, feature = "window"))]
mod capture;
pub mod path_list;
#[cfg(all(windows, feature = "window"))]
mod registry;
#[cfg(all(windows, feature = "window"))]
mod signal;
#[cfg(all(windows, feature = "window"))]
mod window;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

#[cfg(not(windows))]
mod other;
#[cfg(not(windows))]
use other as imp;

use std::fs::File;
use std::io;
use std::path::Path;

use zeroize::Zeroizing;

#[cfg(all(windows, feature = "window"))]
pub use capture::hide_from_capture;
#[cfg(all(windows, feature = "window"))]
pub use registry::watch_user_key;
#[cfg(all(windows, feature = "window"))]
pub use signal::{Signal, send_signal};
#[cfg(all(windows, feature = "window"))]
pub use window::{
    WindowShape, before_first_window, is_being_moved, show_through, side_border, window_shape,
};

/// Creates a file that only the current user and the system can open. Fails if it exists.
pub fn create_private(path: &Path) -> io::Result<File> {
    imp::create_private(path)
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

/// Keeps a secret under `name` until the user logs off. It is never written to disk.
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
/// copies the result. `purpose` has to be the same to read it.
pub fn protect(purpose: &str, secret: &[u8]) -> io::Result<Vec<u8>> {
    imp::protect(purpose, secret)
}

/// Reads a secret encrypted by [`protect`].
pub fn unprotect(purpose: &str, protected: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
    imp::unprotect(purpose, protected)
}

/// Shows an error in a window of Windows, for a program that cannot open its own, and waits until it
/// is closed.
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

/// Makes this process survive Ctrl+C, which child processes still receive.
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
/// copies of the password and of revealed values can remain. Elsewhere there is nothing to change.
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
