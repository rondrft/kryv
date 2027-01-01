use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

#[cfg(target_os = "macos")]
use arboard::SetExtApple;
#[cfg(target_os = "linux")]
use arboard::SetExtLinux;
#[cfg(windows)]
use arboard::SetExtWindows;
use arboard::{Clipboard, Error, Set};
use secrecy::{ExposeSecret, SecretString};
use zeroize::Zeroizing;

/// How long a copied value stays in the clipboard.
pub const LIFETIME: Duration = Duration::from_secs(30);

/// Tells copies apart, so that the timer of one does not clear a later one.
static TURN: AtomicU64 = AtomicU64::new(0);

/// In Linux the program that copied has to stay there to give the text to the others. Without this, closing the
/// clipboard would hand the value over to the manager of the clipboard, which may keep a history.
#[cfg(target_os = "linux")]
static OWNER: Mutex<Option<Clipboard>> = Mutex::new(None);

/// The value that Kryv put in the clipboard, if it may still be there.
#[derive(Clone, Default)]
pub struct CopiedValue(Arc<Mutex<Option<(u64, SecretString)>>>);

impl CopiedValue {
    /// Copies a value, keeping it out of the clipboard history and of other devices, and clears
    /// it after `lifetime`.
    pub fn copy(&self, value: SecretString, lifetime: Duration) -> Result<(), Error> {
        let mut current = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        open()?;
        private(Clipboard::new()?.set()).text(value.expose_secret())?;
        let turn = TURN.fetch_add(1, Ordering::Relaxed);
        *current = Some((turn, value));
        drop(current);

        let copied = self.clone();
        thread::spawn(move || {
            thread::sleep(lifetime);
            copied.clear_if(|current| current == turn);
        });
        Ok(())
    }

    /// Clears the value now.
    pub fn clear(&self) {
        self.clear_if(|_| true);
    }

    fn clear_if(&self, is_current: impl Fn(u64) -> bool) {
        let mut current = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((turn, value)) = current.as_ref() else {
            return;
        };
        if !is_current(*turn) {
            return;
        }
        // Whatever the user copied afterwards is theirs. If another program holds the clipboard,
        // waiting a little is usually enough.
        for _ in 0..5 {
            let done = Clipboard::new().and_then(|mut clipboard| {
                let text = match clipboard.get_text() {
                    Ok(text) => Zeroizing::new(text),
                    Err(Error::ContentNotAvailable) => return Ok(()),
                    Err(error) => return Err(error),
                };
                if text.as_str() == value.expose_secret() {
                    clipboard.clear()?;
                }
                Ok(())
            });
            if done.is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        *current = None;
    }
}

/// Copies text that is not secret.
pub fn copy_plain(text: &str) -> Result<(), Error> {
    open()?;
    Clipboard::new()?.set_text(text)
}

/// Keeps the clipboard of this program open until it ends, where that matters.
fn open() -> Result<(), Error> {
    #[cfg(target_os = "linux")]
    {
        let mut owner = OWNER.lock().unwrap_or_else(PoisonError::into_inner);
        if owner.is_none() {
            *owner = Some(Clipboard::new()?);
        }
    }
    Ok(())
}

/// Asks the programs that keep what is copied to leave this out. In Linux and macOS it is only a convention.
fn private(set: Set<'_>) -> Set<'_> {
    let set = set.exclude_from_history();
    #[cfg(windows)]
    let set = set.exclude_from_cloud().exclude_from_monitoring();
    set
}
