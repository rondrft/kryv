use std::ffi::OsStr;
use std::io::{self, ErrorKind};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForSingleObject,
};

use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

use crate::windows::{PrivateAccess, check, wide};

/// How often [`send_signal`] looks whether the receiver is gone.
const POLL: Duration = Duration::from_millis(50);

/// A signal without any data that only the current user can send, from the same logon session.
/// It exists until it is dropped or the process ends.
pub struct Signal(OwnedHandle);

impl Signal {
    /// Starts to receive a signal. Fails if any process already receives it, because that one
    /// chose who can send it.
    pub fn receive(name: &str) -> io::Result<Self> {
        let name = session_name(name)?;
        let access = PrivateAccess::new("GA")?;
        let attributes = access.attributes();
        // SAFETY: the name is NUL-terminated, and it and the attributes outlive the call.
        let handle = unsafe { CreateEventW(&attributes, 0, 0, name.as_ptr()) };
        let error = io::Error::last_os_error();
        if handle.is_null() {
            return Err(error);
        }
        // SAFETY: the handle was just opened and nothing else owns it.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        if error.raw_os_error() == Some(ERROR_ALREADY_EXISTS as i32) {
            return Err(ErrorKind::AlreadyExists.into());
        }
        Ok(Self(handle))
    }

    /// Sleeps until the signal arrives.
    pub fn wait(&self) -> io::Result<()> {
        // SAFETY: the handle is open while `self` is borrowed.
        match unsafe { WaitForSingleObject(self.0.as_raw_handle(), INFINITE) } {
            WAIT_OBJECT_0 => Ok(()),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

/// Sends a signal without waiting. Returns whether somebody receives it, and lets it bring its window to the
/// front, which Windows only allows to the program that the user just started.
pub fn notify_signal(name: &str) -> io::Result<bool> {
    let Some(signal) = open(&session_name(name)?)? else {
        return Ok(false);
    };
    // SAFETY: takes a constant. It fails if this process has no such right, and then nothing changes.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    // SAFETY: the handle is open.
    check(unsafe { SetEvent(signal.as_raw_handle()) })?;
    Ok(true)
}

/// Sends a signal and waits until its receiver is gone. Returns whether nothing receives it any
/// more, which is also true if nothing did.
pub fn send_signal(name: &str, timeout: Duration) -> io::Result<bool> {
    let name = session_name(name)?;
    let Some(signal) = open(&name)? else {
        return Ok(true);
    };
    // SAFETY: the handle is open.
    check(unsafe { SetEvent(signal.as_raw_handle()) })?;
    drop(signal);
    let start = Instant::now();
    while open(&name)?.is_some() {
        if start.elapsed() > timeout {
            return Ok(false);
        }
        thread::sleep(POLL);
    }
    Ok(true)
}

fn open(name: &[u16]) -> io::Result<Option<OwnedHandle>> {
    // SAFETY: the name is NUL-terminated and outlives the call.
    let handle = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr()) };
    if handle.is_null() {
        let error = io::Error::last_os_error();
        return if error.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32) {
            Ok(None)
        } else {
            Err(error)
        };
    }
    // SAFETY: the handle was just opened and nothing else owns it.
    Ok(Some(unsafe { OwnedHandle::from_raw_handle(handle) }))
}

/// Puts the name in the namespace of the logon session, which other sessions do not see.
fn session_name(name: &str) -> io::Result<Vec<u16>> {
    if name.is_empty() || name.contains('\\') {
        return Err(ErrorKind::InvalidInput.into());
    }
    wide(OsStr::new(&format!(r"Local\{name}")))
}
