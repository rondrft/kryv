use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// Calls a function at a deadline, such as the end of the session. The thread sleeps until then,
/// and keeps running while the window is hidden in the tray.
#[derive(Clone, Default)]
pub struct Timer(Arc<(Mutex<Option<Instant>>, Condvar)>);

impl Timer {
    /// Expects the deadline after `remaining`.
    pub fn start(&self, remaining: Duration) {
        self.update(|_, now| Some(now + remaining));
    }

    /// Stops waiting.
    pub fn stop(&self) {
        self.update(|_, _| None);
    }

    fn update(&self, change: impl FnOnce(Option<Instant>, Instant) -> Option<Instant>) {
        let (current, changed) = &*self.0;
        let mut deadline = current.lock().unwrap_or_else(PoisonError::into_inner);
        *deadline = change(*deadline, Instant::now());
        changed.notify_all();
    }

    /// Runs `act` at every deadline, forever. It returns how long it is until the next one, if it
    /// already knows.
    pub fn spawn(&self, act: impl Fn() -> Option<Duration> + Send + 'static) {
        let clock = self.clone();
        thread::spawn(move || {
            loop {
                clock.wait();
                let next = act();
                clock.update(|current, now| {
                    // Another part of the program may have asked for a sooner one in the meantime.
                    let asked = current.filter(|at| *at > now);
                    let next = next.map(|remaining| now + remaining);
                    asked.into_iter().chain(next).min()
                });
            }
        });
    }

    fn wait(&self) {
        let (current, changed) = &*self.0;
        let mut deadline = current.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            let Some(at) = *deadline else {
                deadline = changed
                    .wait(deadline)
                    .unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            let left = at.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            deadline = changed
                .wait_timeout(deadline, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}
