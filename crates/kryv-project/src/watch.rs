use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher as _};

use crate::{Error, Result};

/// Quiet time after the last event. Cloning a repository produces a burst of them.
const QUIET: Duration = Duration::from_millis(700);
/// Longest wait, so that a folder that never goes quiet is still reported.
const LONGEST: Duration = Duration::from_secs(5);

/// Reports changes in folders until it is dropped. It sleeps until the system has an event.
#[derive(Debug)]
pub struct Watcher {
    watcher: RecommendedWatcher,
}

impl Watcher {
    /// Calls `on_change` from another thread some time after something relevant changes.
    pub fn new(on_change: impl Fn() + Send + 'static) -> Result<Self> {
        let (sender, receiver) = channel();
        let watcher = notify::recommended_watcher(move |event| forward(&sender, event))
            .map_err(watch_error)?;
        thread::Builder::new()
            .name("kryv-watch".to_owned())
            .spawn(move || report(&receiver, on_change))?;
        Ok(Self { watcher })
    }

    /// Starts watching a folder and everything in it.
    pub fn add(&mut self, folder: &Path) -> Result<()> {
        self.watcher
            .watch(folder, RecursiveMode::Recursive)
            .map_err(watch_error)
    }
}

fn forward(sender: &Sender<()>, event: notify::Result<Event>) {
    // An error means that events were lost, so look again.
    let is_relevant = event.map_or(true, |event| {
        !event.kind.is_access()
            && (event.need_rescan() || event.paths.iter().any(|path| is_relevant(path)))
    });
    if is_relevant {
        // Fails only while the watcher is being dropped.
        let _ = sender.send(());
    }
}

fn report(receiver: &Receiver<()>, on_change: impl Fn()) {
    while receiver.recv().is_ok() {
        let limit = Instant::now() + LONGEST;
        loop {
            let wait = QUIET.min(limit.saturating_duration_since(Instant::now()));
            match receiver.recv_timeout(wait) {
                Ok(()) if Instant::now() < limit => {}
                Ok(()) | Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        on_change();
    }
}

/// Whether a change can affect which projects exist or what their env files say. Builds and
/// installs write thousands of files that cannot.
fn is_relevant(path: &Path) -> bool {
    let mut names = path.iter().rev().map(|name| name.to_string_lossy());
    let Some(name) = names.next() else {
        return false;
    };
    let parent = names.next().unwrap_or_default();
    if names.any(|name| crate::scan::is_skipped(&name)) || crate::scan::is_skipped(&parent) {
        return false;
    }
    let name = name.to_ascii_lowercase();
    match &*parent {
        ".git" => matches!(name.as_str(), "head" | "config" | "kryv-id"),
        // A folder that was moved or renamed produces a single event with its new name.
        _ => {
            name == ".git"
                || name.starts_with(".env")
                || name.ends_with(".env")
                || crate::scan::MARKERS
                    .iter()
                    .any(|marker| marker.eq_ignore_ascii_case(&name))
                // Not followed, because a link could lead to a server.
                || std::fs::symlink_metadata(path).is_ok_and(|entry| entry.is_dir())
        }
    }
}

fn watch_error(error: notify::Error) -> Error {
    match error.kind {
        notify::ErrorKind::Io(error) => error.into(),
        kind => std::io::Error::other(format!("{kind:?}")).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::is_relevant;
    use std::path::Path;

    #[test]
    fn builds_and_git_internals_are_ignored() {
        for path in [
            "w/shop/.git/HEAD",
            "w/shop/.git/config",
            "w/shop/.git",
            "w/shop/.env.local",
            "w/shop/package.json",
        ] {
            assert!(is_relevant(Path::new(path)), "{path}");
        }
        for path in [
            "w/shop/.git/objects/ab/cdef",
            "w/shop/.git/index.lock",
            "w/shop/node_modules/a/package.json",
            "w/shop/node_modules/a/.env",
            "w/shop/target/debug/x.o",
            "w/shop/src/main.rs",
        ] {
            assert!(!is_relevant(Path::new(path)), "{path}");
        }
    }
}
