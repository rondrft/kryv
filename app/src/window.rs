use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App as TauriApp, AppHandle, Emitter, Manager, Runtime, Webview};
use window_vibrancy::apply_mica;

use crate::SharedApp;
use crate::app::Event;

const WINDOW: &str = "main";
const TRAY: &str = "main";

/// Whether the system draws a translucent background behind the window.
#[derive(Debug, Clone, Copy)]
pub struct Glass(pub bool);

/// Applies the system material. The interface uses solid colors where there is none.
pub fn apply_glass<R: Runtime>(app: &TauriApp<R>) -> Glass {
    let window = app.get_webview_window(WINDOW);
    Glass(window.is_some_and(|window| apply_mica(&window, None).is_ok()))
}

/// Adds the tray icon, which keeps the application reachable while its window is closed.
pub fn add_tray<R: Runtime>(app: &TauriApp<R>) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Kryv", true, None::<&str>)?;
    let lock = MenuItem::with_id(app, "lock", "Lock now", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let mut tray = TrayIconBuilder::with_id(TRAY)
        .tooltip("Kryv")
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
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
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
