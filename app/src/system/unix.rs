use tauri::{Runtime, WebviewWindow};

use crate::appearance::Material;

/// The name that the page uses.
pub(crate) const NAME: &str = std::env::consts::OS;

/// The window manager decides where the window goes, and some do not even say it. Only its size is ours.
pub(crate) const PLACES_WINDOW: bool = false;

/// Whether the application stays in the tray when its window closes. Many Linux desktops have no tray, and
/// there the user could not find Kryv again to close it.
pub(crate) const STAYS_IN_TRAY: bool = cfg!(target_os = "macos");

/// How the window takes the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WindowShape {
    Normal,
    Maximized,
    Minimized,
}

pub(crate) fn shape<R: Runtime>(window: &WebviewWindow<R>) -> Option<WindowShape> {
    let is_minimized = window.is_minimized().ok()?;
    let is_maximized = window.is_maximized().ok()?;
    Some(match (is_minimized, is_maximized) {
        (true, _) => WindowShape::Minimized,
        (_, true) => WindowShape::Maximized,
        _ => WindowShape::Normal,
    })
}

pub(crate) fn is_being_moved() -> bool {
    false
}

pub(crate) fn side_border(_: f64) -> i32 {
    0
}

pub(crate) fn top_line(_: f64) -> i32 {
    0
}

// Only Windows has the materials. The window is solid here, and the page says so.

pub(crate) fn has_materials() -> bool {
    false
}

pub(crate) fn has_transparency() -> bool {
    false
}

pub(crate) fn prepare_material(_: Material, _: bool) {}

pub(crate) fn show_material<R: Runtime>(_: &WebviewWindow<R>, _: Material, _: bool) {}

pub(crate) fn clear_material<R: Runtime>(_: &WebviewWindow<R>) {}

/// Whether the system has a dark theme, which only a window knows.
pub(crate) fn is_dark<R: Runtime>(window: Option<&WebviewWindow<R>>) -> bool {
    window
        .and_then(|window| window.theme().ok())
        .is_some_and(|theme| theme == tauri::Theme::Dark)
}

/// The bar with the icons is dark in most Linux desktops, whatever the theme is. macOS colors the icon by itself.
pub(crate) fn is_taskbar_light() -> bool {
    false
}

pub(crate) fn watch_taskbar(_: impl FnMut()) {}
