use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// Calls a function when the session runs out. The thread sleeps until the deadline, and keeps
/// running while the window is hidden in the tray.
#[derive(Clone, Default)]
pub struct AutoLock(Arc<(Mutex<Option<Instant>>, Condvar)>);

impl AutoLock {
    /// Expects the session to end after `remaining`.
    pub fn start(&self, remaining: Duration) {
        self.set(Some(Instant::now() + remaining));
    }

    /// Stops waiting, because the vault is locked.
    pub fn stop(&self) {
        self.set(None);
    }

    fn set(&self, deadline: Option<Instant>) {
        let (current, changed) = &*self.0;
        *current.lock().unwrap_or_else(PoisonError::into_inner) = deadline;
        changed.notify_all();
    }

    /// Runs `expire` at every deadline, forever. It returns how long the session still lasts, in
    /// case another process renewed it.
    pub fn spawn(&self, expire: impl Fn() -> Option<Duration> + Send + 'static) {
        let clock = self.clone();
        thread::spawn(move || {
            loop {
                clock.wait();
                match expire() {
                    Some(remaining) => clock.start(remaining),
                    None => clock.stop_if_due(),
                }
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

    /// Keeps a deadline that was set by an unlock in the meantime.
    fn stop_if_due(&self) {
        let mut deadline = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        if deadline.is_some_and(|at| at <= Instant::now()) {
            *deadline = None;
        }
    }
}
