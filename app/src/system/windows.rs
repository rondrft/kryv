pub(crate) use kryv_platform::{WindowShape, is_being_moved, side_border};
use kryv_platform::{before_first_window, show_through, watch_user_key, window_shape};
use raw_window_handle::HasWindowHandle;
use tauri::{Runtime, WebviewWindow};
use window_vibrancy::{apply_acrylic, apply_mica, apply_tabbed, clear_mica};
use windows_version::OsVersion;
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

use crate::appearance::Material;

/// Registry key with the colors that the user chose for the system.
const PERSONALIZATION: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

const WINDOWS_11: u32 = 22_000;

/// First Windows 11 build with documented window materials.
const MATERIALS_BUILD: u32 = 22_523;

/// The name that the page uses.
pub(crate) const NAME: &str = "windows";

/// Whether the application decides where its window goes.
pub(crate) const PLACES_WINDOW: bool = true;

/// Whether the application stays in the tray when its window closes.
pub(crate) const STAYS_IN_TRAY: bool = true;

pub(crate) fn shape<R: Runtime>(window: &WebviewWindow<R>) -> Option<WindowShape> {
    window_shape(window.window_handle().ok()?)
}

/// Width of the line that Windows 11 draws around the window. The windowing library keeps it out of
/// the page.
pub(crate) fn top_line(scale: f64) -> i32 {
    if OsVersion::current().build >= WINDOWS_11 {
        scale.round() as i32
    } else {
        0
    }
}

pub(crate) fn has_materials() -> bool {
    OsVersion::current().build >= MATERIALS_BUILD
}

/// Reads "Transparency effects" in the system settings.
pub(crate) fn has_transparency() -> bool {
    personalization("EnableTransparency").is_none_or(|value| value != 0)
}

/// Gives the material to the window that is about to open.
pub(crate) fn prepare_material(material: Material, is_dark: bool) {
    before_first_window(move |window| set_material(&window, material, is_dark));
}

/// Puts the material behind the open window.
pub(crate) fn show_material<R: Runtime>(
    window: &WebviewWindow<R>,
    material: Material,
    is_dark: bool,
) {
    if let Ok(handle) = window.window_handle() {
        show_through(handle);
    }
    set_material(window, material, is_dark);
}

pub(crate) fn clear_material<R: Runtime>(window: &WebviewWindow<R>) {
    // It cannot fail while the window is open.
    let _ = clear_mica(window);
}

fn set_material(window: &impl HasWindowHandle, material: Material, is_dark: bool) {
    // An older system keeps the solid color of the page.
    let _ = match material {
        // Also sets the tone of the material, which acrylic takes from the window.
        Material::Acrylic => {
            apply_mica(window, Some(is_dark)).and_then(|()| apply_acrylic(window, None))
        }
        Material::Mica => apply_tabbed(window, Some(is_dark)),
    };
}

/// Whether the system has a dark theme.
pub(crate) fn is_dark<R: Runtime>(_: Option<&WebviewWindow<R>>) -> bool {
    personalization("AppsUseLightTheme") == Some(0)
}

pub(crate) fn is_taskbar_light() -> bool {
    personalization("SystemUsesLightTheme") == Some(1)
}

/// Calls `changed` when the colors of the system may have changed. Returns only if they cannot be watched.
pub(crate) fn watch_taskbar(changed: impl FnMut()) {
    let _ = watch_user_key(PERSONALIZATION, changed);
}

fn personalization(name: &str) -> Option<u32> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let key = user.open_subkey(PERSONALIZATION).ok()?;
    key.get_value(name).ok()
}
