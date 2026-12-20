use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use kryv_platform::{Signal, send_signal};

/// The only argument that the application understands. It must be alone.
const ARGUMENT: &str = "--quit";

/// How long the running application has to close.
const TIMEOUT: Duration = Duration::from_secs(5);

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

fn signal_name(identifier: &str) -> String {
    // Keeps tests and development builds from closing the installed application.
    let suffix = if cfg!(debug_assertions) { "-dev" } else { "" };
    format!("{identifier}-quit{suffix}")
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
