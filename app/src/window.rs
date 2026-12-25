use std::thread;

use kryv_platform::{before_first_window, show_through, watch_user_key};
use raw_window_handle::HasWindowHandle;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::window::Color;
use tauri::{
    App as TauriApp, AppHandle, Emitter, Manager, Runtime, Webview, WebviewWindow,
    WebviewWindowBuilder,
};
use window_vibrancy::{apply_acrylic, apply_mica, apply_tabbed, clear_mica};
use windows_version::OsVersion;
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

use crate::SharedApp;
use crate::app::Event;
use crate::appearance::{Appearance, Material, Theme};
use crate::tray_icon::tray_icon;

const WINDOW: &str = "main";
const TRAY: &str = "main";

/// Registry key with the colors that the user chose for the system.
const PERSONALIZATION: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

/// First Windows 11 build with documented window materials.
const MATERIALS_BUILD: u32 = 22_523;

/// Without it, the system shows whatever was in memory until the page paints.
const NOTHING: Color = Color(0, 0, 0, 0);

/// Opens the window, which appears with its final background long before the page is ready.
pub fn open<R: Runtime>(app: &TauriApp<R>, appearance: Appearance) -> tauri::Result<()> {
    let Some(config) = app.config().app.windows.first() else {
        return Ok(());
    };
    let is_dark = is_dark(appearance);
    let page = serde_json::json!({
        "theme": if is_dark { Theme::Dark } else { Theme::Light },
        "translucent": appearance.translucent,
        "material": appearance.material,
        "isSupported": has_materials(),
    });
    let mut builder = WebviewWindowBuilder::from_config(app, config)?
        .theme(Some(window_theme(is_dark)))
        .initialization_script(format!("window.kryvAppearance = {page}"));
    if is_translucent(appearance) {
        builder = builder.transparent(true).background_color(NOTHING);
        before_first_window(move |window| set_material(&window, appearance.material, is_dark));
    } else {
        builder = builder.background_color(background(is_dark));
    }
    builder.build()?;
    Ok(())
}

/// Changes the background of the open window.
pub fn apply<R: Runtime>(window: &WebviewWindow<R>, appearance: Appearance) {
    let is_dark = is_dark(appearance);
    // Nothing here can fail while the window is open, and the page is readable without it.
    let _ = window.set_theme(Some(window_theme(is_dark)));
    if is_translucent(appearance) {
        let _ = window.set_background_color(Some(NOTHING));
        if let Ok(handle) = window.window_handle() {
            show_through(handle);
        }
        set_material(window, appearance.material, is_dark);
    } else {
        let _ = clear_mica(window);
        let _ = window.set_background_color(Some(background(is_dark)));
    }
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

fn is_translucent(appearance: Appearance) -> bool {
    appearance.translucent && has_materials() && has_transparency()
}

fn has_materials() -> bool {
    OsVersion::current().build >= MATERIALS_BUILD
}

/// Reads "Transparency effects" in the system settings.
fn has_transparency() -> bool {
    personalization("EnableTransparency").is_none_or(|value| value != 0)
}

fn is_dark(appearance: Appearance) -> bool {
    match appearance.theme {
        Some(theme) => theme == Theme::Dark,
        None => personalization("AppsUseLightTheme") == Some(0),
    }
}

fn personalization(name: &str) -> Option<u32> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let key = user.open_subkey(PERSONALIZATION).ok()?;
    key.get_value(name).ok()
}

/// The `--backdrop` color of the page.
fn background(is_dark: bool) -> Color {
    if is_dark {
        Color(0x07, 0x07, 0x09, 0xff)
    } else {
        Color(0xd9, 0xd9, 0xe1, 0xff)
    }
}

fn window_theme(is_dark: bool) -> tauri::Theme {
    if is_dark {
        tauri::Theme::Dark
    } else {
        tauri::Theme::Light
    }
}

/// Adds the tray icon, which keeps the application reachable while its window is closed.
pub fn add_tray<R: Runtime>(app: &TauriApp<R>) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Kryv", true, None::<&str>)?;
    let lock = MenuItem::with_id(app, "lock", "Lock now", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let scale = app
        .primary_monitor()?
        .map_or(1.0, |monitor| monitor.scale_factor());
    let is_light = is_taskbar_light();
    TrayIconBuilder::with_id(TRAY)
        .tooltip("Kryv")
        .icon(tray_icon(scale, is_light)?)
        .menu(&Menu::with_items(app, &[&open, &lock, &quit])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show(app),
            "lock" => {
                // Locking reports an error only if the session was already damaged.
                let _ = app.state::<SharedApp>().lock();
                emit(app, &Event::Locked);
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show(tray.app_handle());
            }
        })
        .build(app)?;
    let app = app.handle().clone();
    thread::spawn(move || follow_taskbar(&app, scale, is_light));
    Ok(())
}

/// Redraws the tray icon when the taskbar changes between light and dark. The theme events of the
/// window do not help, because they follow the theme of the applications.
fn follow_taskbar<R: Runtime>(app: &AppHandle<R>, scale: f64, mut is_light: bool) {
    // If the key cannot be watched, the icon keeps the color that it had at the start.
    let _ = watch_user_key(PERSONALIZATION, || {
        let is_light_now = is_taskbar_light();
        if is_light_now != is_light
            && let Some(tray) = app.tray_by_id(TRAY)
            && let Ok(icon) = tray_icon(scale, is_light_now)
            && tray.set_icon(Some(icon)).is_ok()
        {
            is_light = is_light_now;
        }
    });
}

fn is_taskbar_light() -> bool {
    personalization("SystemUsesLightTheme") == Some(1)
}

/// Brings the window to the front.
pub fn show<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        // Each call fails only if the window is gone, and then there is nothing to show.
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    sync_page(app);
    set_tooltip(app, "Kryv");
}

/// Hides the window, leaving the tray icon.
pub fn hide<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.hide();
    }
    sync_page(app);
}

/// Tells the page whether anybody can see it, which it does not notice by itself. It then clears
/// the values that it shows and stops its timers.
pub fn sync_page<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let is_minimized = window.is_minimized().unwrap_or(false);
        let is_visible = window.is_visible().unwrap_or(true) && !is_minimized;
        let page: &Webview<R> = window.as_ref();
        let _ = if is_visible { page.show() } else { page.hide() };
    }
}

/// Passes an event on to the interface.
pub fn emit<R: Runtime>(app: &AppHandle<R>, event: &Event) {
    // Fails only while the application is closing.
    let _ = match event {
        Event::Locked => app.emit("vault-locked", ()),
        Event::Synchronized => app.emit("synchronized", ()),
        Event::Changed => app.emit("projects-changed", ()),
        Event::Detected(names) => {
            let text = format!("Kryv: variables ready for {}", names.join(", "));
            set_tooltip(app, &text);
            app.emit("detection", ())
        }
    };
}

fn set_tooltip<R: Runtime>(app: &AppHandle<R>, text: &str) {
    if let Some(tray) = app.tray_by_id(TRAY) {
        // Windows cuts tooltips at 127 characters.
        let text: String = text.chars().take(120).collect();
        let _ = tray.set_tooltip(Some(text));
    }
}
