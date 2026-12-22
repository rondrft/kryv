//! Operating system calls that Kryv needs and the standard library lacks.
//!
//! This is the only crate with unsafe code. It exposes a few safe operations and nothing else:
//! creating a file that only the current user can open, keeping a secret for the current logon
//! session, leaving Ctrl+C to a child process, loading DLLs from System32 only, keeping the heap out
//! of crash reports, preparing the window of the application, waiting for changes in a registry
//! key, and asking the running application to close. The text of `PATH` is here too, because only
//! Windows writes it like this.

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
pub use registry::watch_user_key;
#[cfg(all(windows, feature = "window"))]
pub use signal::{Signal, send_signal};
#[cfg(all(windows, feature = "window"))]
pub use window::{before_first_window, show_through};

/// Creates a file that only the current user and the system can open. Fails if it exists.
pub fn create_private(path: &Path) -> io::Result<File> {
    imp::create_private(path)
}

/// Whether only the current user, the system and its administrators can open a file.
pub fn is_private(path: &Path) -> io::Result<bool> {
    imp::is_private(path)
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
