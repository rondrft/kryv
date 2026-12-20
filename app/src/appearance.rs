use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use crate::error::{Failure, Kind, Result};

/// Colors of the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    /// Light text over dark panels.
    Dark,
    /// Dark text over light panels.
    Light,
}

/// What a translucent window shows behind it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Material {
    /// The windows behind, blurred.
    #[default]
    Acrylic,
    /// The tones of the wallpaper.
    Mica,
}

/// How the window looks. None of this is secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Appearance {
    /// Nothing until the user chooses one, which follows the system.
    pub theme: Option<Theme>,
    /// Whether to use the material, where the system has it.
    pub translucent: bool,
    /// Material of a translucent window.
    pub material: Material,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: None,
            translucent: true,
            material: Material::default(),
        }
    }
}

/// The appearance and the file that keeps it. The page cannot keep it, because the window appears
/// before the page exists.
pub struct SavedAppearance {
    path: PathBuf,
    current: Mutex<Appearance>,
}

impl SavedAppearance {
    /// Reads the file. A missing or damaged one means the default appearance.
    pub fn load(path: PathBuf) -> Self {
        let text = fs::read(&path).unwrap_or_default();
        Self {
            path,
            current: Mutex::new(serde_json::from_slice(&text).unwrap_or_default()),
        }
    }

    /// Returns the current appearance.
    pub fn get(&self) -> Appearance {
        *self.current()
    }

    /// Changes the appearance and saves it.
    pub fn set(&self, appearance: Appearance) -> Result<()> {
        let mut current = self.current();
        *current = appearance;
        self.save(appearance).map_err(|error| Failure {
            kind: Kind::Other,
            message: format!("the appearance could not be saved: {error}"),
            details: Vec::new(),
        })
    }

    fn save(&self, appearance: Appearance) -> io::Result<()> {
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        let temporary = self.path.with_extension("tmp");
        fs::write(&temporary, serde_json::to_vec(&appearance)?)?;
        fs::rename(temporary, &self.path)
    }

    fn current(&self) -> MutexGuard<'_, Appearance> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
