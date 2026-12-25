use std::io;

use raw_window_handle::{RawWindowHandle, WindowHandle};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_MONITOR, WDA_NONE,
};

/// Keeps the window out of screenshots, recordings and shared screens, or lets it be in them again. The
/// screen itself does not change. Before Windows 10 2004 the window is black in them instead.
pub fn hide_from_capture(window: WindowHandle<'_>, is_hidden: bool) -> io::Result<()> {
    let RawWindowHandle::Win32(window) = window.as_raw() else {
        return Err(io::ErrorKind::Unsupported.into());
    };
    let window = window.hwnd.get() as HWND;
    let modes: &[_] = match is_hidden {
        true => &[WDA_EXCLUDEFROMCAPTURE, WDA_MONITOR],
        false => &[WDA_NONE],
    };
    // SAFETY: the window is borrowed, so it is open, and the call only takes numbers.
    let is_done = |mode| unsafe { SetWindowDisplayAffinity(window, mode) } != 0;
    match modes.iter().any(|mode| is_done(*mode)) {
        true => Ok(()),
        false => Err(io::Error::last_os_error()),
    }
}
