//! Project detection and identification.
//!
//! A project is recognized by the `kryv-id` file in its folder, which survives renames and
//! moves, and otherwise by its git remote or first commit, which survive a new clone.

#![forbid(unsafe_code)]

mod error;
pub mod git;
mod identify;
mod kryv_id;
mod remote;
mod scan;
mod stack;
#[cfg(feature = "watch")]
mod watch;

pub use error::{Error, Result};
pub use identify::{Match, Signal, Signals, identify, inspect};
pub use kryv_id::{id_file, read_id, write_id};
pub use remote::normalize_remote;
pub use scan::{is_project, scan, subfolders};
pub use stack::{Stack, stack};
#[cfg(feature = "watch")]
pub use watch::Watcher;
