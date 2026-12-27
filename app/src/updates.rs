//! Looks for new versions, only if the user asks for it. It knows nothing about the vault.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kryv_core::display_text;
use kryv_sync::{HttpTransport, Transport};
use kryv_update::{Error, Installer, Known, Release, Source, Version, check};
use serde::{Deserialize, Serialize};

use crate::error::{Failure, Kind, Result};
use crate::settings;
use crate::timer::Timer;

/// Starting is not the moment to wait for a network.
const FIRST: Duration = Duration::from_secs(60);
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

type Start = Box<dyn Fn(&Installer) -> kryv_update::Result<()> + Send + Sync>;

/// What a restart remembers.
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    /// Whether to look every day. Nothing uses the network until the user turns it on.
    automatic: bool,
    /// The highest number of a manifest seen, so that nobody can repeat an older one.
    sequence: u64,
    /// In Unix milliseconds.
    last_check: Option<i64>,
}

#[derive(Default)]
struct Found {
    release: Option<Release>,
    problem: Option<String>,
}

/// The state of the updates, and the file that keeps a part of it.
pub struct Updates {
    /// Nothing if this build cannot be updated, or if whoever manages the computer turned it off.
    source: Option<Source>,
    transport: Box<dyn Transport>,
    path: PathBuf,
    folder: PathBuf,
    version: Version,
    saved: Mutex<Saved>,
    found: Mutex<Found>,
    timer: Timer,
    notify: Box<dyn Fn() + Send + Sync>,
    start: Start,
}

/// What the interface shows.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatesView {
    /// Whether this build can look for updates at all.
    is_supported: bool,
    is_automatic: bool,
    version: String,
    last_check: Option<i64>,
    found: Option<ReleaseView>,
    /// Why the last check failed.
    problem: Option<String>,
}

#[derive(Debug, Serialize)]
struct ReleaseView {
    version: String,
    published: i64,
    /// Size of the installer, in bytes.
    size: u64,
    /// What changed, by lines.
    notes: Vec<String>,
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self {
            kind: Kind::Other,
            message: describe(&error),
            details: Vec::new(),
        }
    }
}

/// The cause is only useful if the user can do something about it.
fn describe(error: &Error) -> String {
    match error {
        Error::Io(cause) => display_text(&format!("{error}: {cause}")),
        _ => error.to_string(),
    }
}

impl Updates {
    /// Reads the settings, and looks for updates every day if the user wanted it. `KRYV_UPDATES=off` turns
    /// all of it off, and `KRYV_UPDATE_URL` changes the address but not the keys.
    pub fn load(
        settings: &std::path::Path,
        version: &str,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Arc<Self> {
        // Whoever writes anything here wants to turn them off, and may write `0` or `Off`.
        let is_off = std::env::var_os("KRYV_UPDATES")
            .is_some_and(|value| !value.is_empty() && !value.eq_ignore_ascii_case("on"));
        let url = std::env::var("KRYV_UPDATE_URL").ok();
        let source = Source::of_this_build(url.filter(|url| !url.is_empty())).filter(|_| !is_off);
        let transport = Box::new(HttpTransport::for_downloads());
        Self::with(
            settings,
            version,
            source,
            transport,
            notify,
            Installer::start,
        )
    }

    /// The same, with another source and another way to start the installer. Only tests need it.
    pub fn with(
        settings: &std::path::Path,
        version: &str,
        source: Option<Source>,
        transport: Box<dyn Transport>,
        notify: impl Fn() + Send + Sync + 'static,
        start: impl Fn(&Installer) -> kryv_update::Result<()> + Send + Sync + 'static,
    ) -> Arc<Self> {
        let path = settings.join("updates.json");
        let saved: Saved = settings::read(&path).unwrap_or_default();
        let version = version.parse();
        let updates = Arc::new(Self {
            // Without knowing which one this is, every other one would look newer.
            source: source.filter(|_| version.is_ok()),
            version: version.unwrap_or_else(|()| Version::default()),
            transport,
            path,
            folder: settings.join("updates"),
            saved: Mutex::new(saved),
            found: Mutex::default(),
            timer: Timer::default(),
            notify: Box::new(notify),
            start: Box::new(start),
        });
        if updates.source.is_some() {
            let this: Weak<Self> = Arc::downgrade(&updates);
            updates.timer.spawn(move || {
                let this = this.upgrade()?;
                if !this.saved().automatic {
                    return None;
                }
                // The interface says what failed. There is nothing else to do until tomorrow.
                let _ = this.check();
                (this.notify)();
                Some(EVERY)
            });
            if saved.automatic {
                updates.timer.start(updates.next_check());
            }
        }
        updates
    }

    /// How long until the next automatic check. Once a day, however many times the application starts.
    pub fn next_check(&self) -> Duration {
        let every = i64::try_from(EVERY.as_millis()).unwrap_or(i64::MAX);
        let left = self.saved().last_check.map_or(0, |last| {
            last.saturating_add(every)
                .saturating_sub(now())
                .clamp(0, every)
        });
        Duration::from_millis(u64::try_from(left).unwrap_or(0)).max(FIRST)
    }

    /// Describes what is known, without using the network.
    pub fn view(&self) -> UpdatesView {
        let saved = *self.saved();
        let found = self.found();
        UpdatesView {
            is_supported: self.source.is_some(),
            is_automatic: saved.automatic,
            version: self.version.to_string(),
            last_check: saved.last_check,
            found: found.release.as_ref().map(|release| ReleaseView {
                version: release.version.to_string(),
                published: release.published,
                size: release.download.size,
                notes: release.notes.lines().map(display_text).collect(),
            }),
            problem: found.problem.clone(),
        }
    }

    /// Chooses whether to look every day.
    pub fn set_automatic(&self, automatic: bool) -> Result<()> {
        {
            let mut saved = self.saved();
            saved.automatic = automatic;
            self.save(&saved)?;
        }
        match automatic {
            true => self.timer.start(Duration::ZERO),
            false => self.timer.stop(),
        }
        Ok(())
    }

    /// Asks the server now.
    pub fn check(&self) -> Result<()> {
        let source = self.source.as_ref().ok_or_else(Failure::stale)?;
        let known = Known {
            version: self.version,
            sequence: self.saved().sequence,
            now: now(),
        };
        let result = check(self.transport.as_ref(), source, &known);
        let mut found = self.found();
        // Another check may have ended first, with a later list.
        let result = result.and_then(|checked| match checked.sequence < self.saved().sequence {
            true => Err(Error::Older),
            false => Ok(checked),
        });
        match result {
            Ok(checked) => {
                *found = Found {
                    release: checked.release,
                    problem: None,
                };
                let mut saved = self.saved();
                saved.sequence = saved.sequence.max(checked.sequence);
                saved.last_check = Some(known.now);
                self.save(&saved)
            }
            Err(error) => {
                if matches!(error, Error::Expired) {
                    // It may have been withdrawn.
                    found.release = None;
                }
                found.problem = Some(describe(&error));
                Err(error.into())
            }
        }
    }

    /// Downloads and starts the installer of the version that the user saw and accepted.
    pub fn install(&self, version: &str) -> Result<()> {
        let release = self.found().release.clone();
        let release = release
            .filter(|release| release.version.to_string() == version && release.expires >= now())
            .ok_or_else(Failure::stale)?;
        let installer = Installer::download(self.transport.as_ref(), &release, &self.folder)?;
        Ok((self.start)(&installer)?)
    }

    fn save(&self, saved: &Saved) -> Result<()> {
        settings::write(&self.path, saved).map_err(|error: io::Error| Failure {
            kind: Kind::Other,
            message: format!("the settings of the updates could not be saved: {error}"),
            details: Vec::new(),
        })
    }

    fn saved(&self) -> MutexGuard<'_, Saved> {
        self.saved.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn found(&self) -> MutexGuard<'_, Found> {
        self.found.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn now() -> i64 {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH);
    elapsed.map_or(0, |elapsed| {
        i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
    })
}
