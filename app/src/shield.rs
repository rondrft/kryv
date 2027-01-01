//! Keeps the window out of screenshots and shared screens while there is a secret on it.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use kryv_platform::{HIDES_FROM_CAPTURE, hide_from_capture};
use raw_window_handle::HasWindowHandle;
use serde::{Deserialize, Serialize};

use crate::error::{Failure, Kind, Result};
use crate::settings;

/// Commands whose answer has a secret for the screen. The window hides before it arrives, and the page says
/// when there is nothing left.
const REVEALING: &[&str] = &[
    "create_vault",
    "reveal_value",
    "reveal_version",
    "reveal_conflict",
    "turn_on_sync",
    "join_account",
    "change_secret_key",
    "prepare_new_key",
    "create_recovery_codes",
];

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    hides_secrets: bool,
}

/// What the user chose, and the file that keeps it.
pub struct Shield {
    path: PathBuf,
    is_on: AtomicBool,
}

impl Shield {
    /// Reads the file. A missing or damaged one means that it is on.
    pub fn load(path: PathBuf) -> Self {
        let is_on = settings::read::<Saved>(&path).is_none_or(|saved| saved.hides_secrets);
        Self {
            path,
            is_on: AtomicBool::new(is_on),
        }
    }

    /// Whether secrets are kept out of the captures.
    pub fn is_on(&self) -> bool {
        self.is_on.load(Ordering::Relaxed)
    }

    /// Changes it and saves it.
    pub fn set(&self, is_on: bool) -> Result<()> {
        self.is_on.store(is_on, Ordering::Relaxed);
        let saved = Saved {
            hides_secrets: is_on,
        };
        settings::write(&self.path, &saved).map_err(|error| Failure {
            kind: Kind::Other,
            message: format!("the choice could not be saved: {error}"),
            details: Vec::new(),
        })
    }

    pub(crate) fn before(&self, command: &str, window: &impl HasWindowHandle) {
        if REVEALING.contains(&command) {
            self.cover(window, true);
        }
    }

    pub(crate) fn cover(&self, window: &impl HasWindowHandle, has_secret: bool) {
        if HIDES_FROM_CAPTURE && let Ok(handle) = window.window_handle() {
            // Some remote sessions do not have it, and the user still has to see the value.
            let _ = hide_from_capture(handle, has_secret && self.is_on());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_on_until_the_user_turns_it_off() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("shield.json");
        let shield = Shield::load(path.clone());
        assert!(shield.is_on());
        shield.set(false).expect("a file");
        assert!(!Shield::load(path.clone()).is_on());
        std::fs::write(&path, "damaged").expect("a file");
        assert!(Shield::load(path).is_on());
    }
}
