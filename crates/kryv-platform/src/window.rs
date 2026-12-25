use std::cell::RefCell;
use std::num::NonZeroIsize;
use std::ptr;

use raw_window_handle::{RawWindowHandle, Win32WindowHandle, WindowHandle};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND, DwmEnableBlurBehindWindow,
};
use windows_sys::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GUI_INMOVESIZE, GUITHREADINFO, GetGUIThreadInfo, HCBT_ACTIVATE, HHOOK,
    IsIconic, IsZoomed, SM_CXFRAME, SM_CXPADDEDBORDER, SetWindowsHookExW, USER_DEFAULT_SCREEN_DPI,
    UnhookWindowsHookEx, WH_CBT,
};

struct Pending {
    hook: HHOOK,
    prepare: Box<dyn FnOnce(WindowHandle<'_>)>,
}

thread_local! {
    static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
}

/// Calls `prepare` with the next window that this thread shows, just before it appears. The
/// libraries that create the window give no access to it until much later.
pub fn before_first_window(prepare: impl FnOnce(WindowHandle<'_>) + 'static) {
    // SAFETY: takes no arguments and cannot fail.
    let thread = unsafe { GetCurrentThreadId() };
    // SAFETY: the procedure is a function of this program, and the hook covers only this thread.
    let hook = unsafe { SetWindowsHookExW(WH_CBT, Some(on_event), ptr::null_mut(), thread) };
    if !hook.is_null() {
        let prepare = Box::new(prepare);
        PENDING.with_borrow_mut(|pending| *pending = Some(Pending { hook, prepare }));
    }
}

unsafe extern "system" fn on_event(code: i32, window: WPARAM, details: LPARAM) -> LRESULT {
    if code == HCBT_ACTIVATE as i32
        && let Some(Pending { hook, prepare }) = PENDING.take()
    {
        // SAFETY: the hook was installed by this thread and is removed only here.
        unsafe { UnhookWindowsHookEx(hook) };
        if let Some(window) = NonZeroIsize::new(window as isize) {
            let raw = RawWindowHandle::Win32(Win32WindowHandle::new(window));
            // SAFETY: the system is activating this window, so it lives during the call.
            prepare(unsafe { WindowHandle::borrow_raw(raw) });
        }
    }
    // SAFETY: passes on the arguments of the system unchanged.
    unsafe { CallNextHookEx(ptr::null_mut(), code, window, details) }
}

/// How the window takes the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowShape {
    /// With the size and the place that the user gave it.
    Normal,
    /// Over the whole monitor.
    Maximized,
    /// Only in the taskbar.
    Minimized,
}

/// Asks the system for the shape of the window. What the libraries remember is late while it
/// changes.
pub fn window_shape(window: WindowHandle<'_>) -> Option<WindowShape> {
    let RawWindowHandle::Win32(window) = window.as_raw() else {
        return None;
    };
    let window = window.hwnd.get() as HWND;
    // SAFETY: the window is borrowed, so it is open, and the call only reads its state.
    let is_minimized = unsafe { IsIconic(window) } != 0;
    // SAFETY: as above.
    let is_maximized = unsafe { IsZoomed(window) } != 0;
    Some(match (is_minimized, is_maximized) {
        (true, _) => WindowShape::Minimized,
        (_, true) => WindowShape::Maximized,
        _ => WindowShape::Normal,
    })
}

/// Width of the invisible border on the sides of a window that can be resized, for a scale of the
/// screen. The system rounds each part of it in its own way.
pub fn side_border(scale: f64) -> i32 {
    let dpi = (scale * f64::from(USER_DEFAULT_SCREEN_DPI)).round() as u32;
    // SAFETY: takes numbers and only reads the metrics of the system.
    let part = |metric| unsafe { GetSystemMetricsForDpi(metric, dpi) };
    part(SM_CXFRAME) + part(SM_CXPADDEDBORDER)
}

/// Whether the user is moving or resizing a window of this thread.
pub fn is_being_moved() -> bool {
    // SAFETY: takes no arguments and cannot fail.
    let thread = unsafe { GetCurrentThreadId() };
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure has its size and outlives the call.
    let is_known = unsafe { GetGUIThreadInfo(thread, &mut info) } != 0;
    is_known && info.flags & GUI_INMOVESIZE != 0
}

/// Lets the system material show wherever the window paints nothing.
pub fn show_through(window: WindowHandle<'_>) {
    let RawWindowHandle::Win32(window) = window.as_raw() else {
        return;
    };
    // SAFETY: takes numbers only. An empty region asks for transparency without blur.
    let region = unsafe { CreateRectRgn(0, 0, -1, -1) };
    let blur = DWM_BLURBEHIND {
        dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
        fEnable: 1,
        hRgnBlur: region,
        fTransitionOnMaximized: 0,
    };
    // SAFETY: the window is borrowed, so it is open, and the structure outlives the call.
    unsafe { DwmEnableBlurBehindWindow(window.hwnd.get() as HWND, &blur) };
    // SAFETY: the region was created above and the system keeps its own copy.
    unsafe { DeleteObject(region) };
}
