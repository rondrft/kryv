use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::placement::{Area, Placement};
use crate::settings;

/// Where the window was the last time, and the file that keeps it. An older version of Kryv
/// would reject it inside the file of the appearance, so it has its own.
pub struct WindowMemory {
    path: PathBuf,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    last: Option<Placement>,
    saved: Option<Placement>,
    /// The screens as they were, to notice when they change.
    areas: Vec<Area>,
}

impl WindowMemory {
    /// Reads the file. A missing or damaged one means that the window was never open.
    pub fn load(path: PathBuf) -> Self {
        let saved = settings::read(&path);
        let state = State {
            last: saved,
            saved,
            areas: Vec::new(),
        };
        Self {
            path,
            state: Mutex::new(state),
        }
    }

    /// Returns the last place of the window.
    pub fn last(&self) -> Option<Placement> {
        self.state().last
    }

    /// Changes the last place of the window, without writing it yet.
    pub fn set(&self, placement: Placement) {
        self.state().last = Some(placement);
    }

    /// Notes that the window is maximized, over the place that it had.
    pub fn set_maximized(&self) {
        if let Some(last) = &mut self.state().last {
            last.is_maximized = true;
        }
    }

    /// Writes the file if there is something new.
    pub fn save(&self) {
        let mut state = self.state();
        // Without the file, the window opens in the middle of the screen, which does no harm.
        if state.last != state.saved
            && let Some(last) = state.last
            && settings::write(&self.path, &last).is_ok()
        {
            state.saved = Some(last);
        }
    }

    /// Takes the screens as they are now, and says whether they were different.
    pub fn watch(&self, areas: Vec<Area>) -> bool {
        let mut state = self.state();
        let have_changed = state.areas != areas;
        state.areas = areas;
        have_changed
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    const PLACE: Placement = Placement {
        x: -1200,
        y: 40,
        width: 1100.5,
        height: 700.0,
        is_maximized: false,
    };

    #[test]
    fn the_place_survives_a_restart() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("settings").join("window.json");
        let memory = WindowMemory::load(path.clone());
        assert_eq!(memory.last(), None);
        memory.set_maximized();
        memory.save();
        assert!(!path.exists());

        memory.set(PLACE);
        memory.set_maximized();
        memory.save();
        let expected = Placement {
            is_maximized: true,
            ..PLACE
        };
        assert_eq!(WindowMemory::load(path).last(), Some(expected));
    }

    #[test]
    fn a_damaged_file_is_like_none() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("window.json");
        for text in [
            "",
            "{",
            "[]",
            r#"{"x":1}"#,
            r#"{"x":1e99,"y":0,"width":1,"height":1,"isMaximized":false}"#,
        ] {
            fs::write(&path, text).expect("a file");
            assert_eq!(WindowMemory::load(path.clone()).last(), None, "{text}");
        }
    }

    #[test]
    fn a_change_of_screens_is_noticed_once() {
        let folder = tempfile::tempdir().expect("a folder");
        let memory = WindowMemory::load(folder.path().join("window.json"));
        assert!(!memory.watch(Vec::new()));
        let area = Area {
            bounds: crate::placement::Bounds {
                x: 0,
                y: 0,
                width: 1920,
                height: 1032,
            },
            scale: 1.0,
        };
        assert!(memory.watch(vec![area]));
        assert!(!memory.watch(vec![area]));
    }
}
