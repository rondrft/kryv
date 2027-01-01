use std::io::ErrorKind;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use kryv_platform::{Signal, notify_signal, send_signal};

/// The only argument that the application understands. It must be alone.
const ARGUMENT: &str = "--quit";

/// How long the running application has to close.
const TIMEOUT: Duration = Duration::from_secs(5);

/// How long the running application has to receive the one that starts after it.
const STARTING: Duration = Duration::from_secs(1);

/// Whether the arguments, without the program name, ask to close the running application.
pub fn is_requested(arguments: impl IntoIterator<Item = std::ffi::OsString>) -> bool {
    arguments.into_iter().eq([ARGUMENT])
}

/// Closes the application of this user and session, if it is running. Succeeds once it is closed.
pub fn request(identifier: &str) -> ExitCode {
    match send_signal(&signal_name(identifier), TIMEOUT) {
        Ok(true) => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}

/// Calls `quit` when [`request`] asks for it. The signal carries no data, so this is all that it
/// can do.
pub fn listen(identifier: &str, quit: impl FnOnce() + Send + 'static) {
    // Without the signal, the application still closes from its menu.
    let Ok(signal) = Signal::receive(&signal_name(identifier)) else {
        return;
    };
    thread::spawn(move || {
        if signal.wait().is_ok() {
            quit();
            // Dropping the signal would tell the sender that the process has already ended.
            std::mem::forget(signal);
        }
    });
}

/// What says that this is the application of the user, and not a second one.
pub struct First(Option<Signal>);

impl First {
    /// Takes the place, or shows the window of the application that has it and returns nothing.
    pub fn claim(identifier: &str) -> Option<Self> {
        let name = name(identifier, "show");
        match Signal::receive(&name) {
            Ok(signal) => Some(Self(Some(signal))),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                let start = Instant::now();
                // The other one may still be starting, or closing.
                while !notify_signal(&name).unwrap_or(false) && start.elapsed() < STARTING {
                    thread::sleep(Duration::from_millis(25));
                }
                None
            }
            // Without the signal, each start opens its own window, and all of them share the vault.
            Err(_) => Some(Self(None)),
        }
    }

    /// Calls `show` each time that another one starts.
    pub fn listen(self, show: impl Fn() + Send + 'static) {
        if let Some(signal) = self.0 {
            thread::spawn(move || {
                while signal.wait().is_ok() {
                    show();
                }
            });
        }
    }
}

fn signal_name(identifier: &str) -> String {
    name(identifier, "quit")
}

fn name(identifier: &str, request: &str) -> String {
    // Keeps tests and development builds from closing the installed application.
    let suffix = if cfg!(debug_assertions) { "-dev" } else { "" };
    format!("{identifier}-{request}{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_argument_is_accepted() {
        let is_requested = |arguments: &[&str]| is_requested(arguments.iter().map(Into::into));
        assert!(is_requested(&["--quit"]));
        for other in [
            &[][..],
            &["--QUIT"],
            &["--quit "],
            &["--quit=1"],
            &["quit"],
            &["--quit", "--quit"],
            &["--quit", "other"],
        ] {
            assert!(!is_requested(other), "{other:?}");
        }
    }
}
