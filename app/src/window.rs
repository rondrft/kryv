use std::thread;
use std::time::Duration;

use kryv_platform::{
    WindowShape, before_first_window, is_being_moved, show_through, side_border, watch_user_key,
    window_shape,
};
use raw_window_handle::HasWindowHandle;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::window::Color;
use tauri::{
    App as TauriApp, AppHandle, Emitter, Manager, Monitor, PhysicalPosition, PhysicalSize, Runtime,
    Webview, WebviewWindow, WebviewWindowBuilder,
};
use window_vibrancy::{apply_acrylic, apply_mica, apply_tabbed, clear_mica};
use windows_version::OsVersion;
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

use crate::SharedApp;
use crate::app::Event;
use crate::appearance::{Appearance, Material, SavedAppearance, Theme};
use crate::memory::WindowMemory;
use crate::placement::{self, Area, Bounds, Placement};
use crate::tray_icon::tray_icon;

const WINDOW: &str = "main";
const TRAY: &str = "main";

/// Registry key with the colors that the user chose for the system.
const PERSONALIZATION: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

const WINDOWS_11: u32 = 22_000;

/// First Windows 11 build with documented window materials.
const MATERIALS_BUILD: u32 = 22_523;

/// How long Windows takes to rearrange everything after the screens change.
const REARRANGING: Duration = Duration::from_millis(400);

/// Without it, the system shows whatever was in memory until the page paints.
const NOTHING: Color = Color(0, 0, 0, 0);

/// Opens the window, which appears with its final background long before the page is ready.
pub fn open<R: Runtime>(app: &TauriApp<R>, appearance: Appearance) -> tauri::Result<()> {
    let Some(config) = app.config().app.windows.first() else {
        return Ok(());
    };
    let is_dark = is_dark(appearance);
    let page = serde_json::json!({
        "theme": appearance.theme,
        "translucent": appearance.translucent,
        "material": appearance.material,
        "isSupported": has_materials(),
    });
    let mut builder = WebviewWindowBuilder::from_config(app, config)?
        .theme(appearance.theme.map(window_theme))
        .initialization_script(format!("window.kryvAppearance = {page}"));
    let areas = areas(app.handle());
    let memory = app.state::<WindowMemory>();
    if let Some((bounds, scale, is_maximized)) = first_bounds(memory.last(), &areas) {
        // Tauri wants the corner of the border. One pixel of difference would move the window a bit
        // more each time that it opens.
        let (left, top) = (side_border(scale), top_line(scale));
        builder = builder
            .position(
                f64::from(bounds.x - left) / scale,
                f64::from(bounds.y - top) / scale,
            )
            .inner_size(
                f64::from(bounds.width) / scale,
                f64::from(bounds.height) / scale,
            )
            .maximized(is_maximized);
        memory.set(Placement {
            x: bounds.x,
            y: bounds.y,
            width: f64::from(bounds.width) / scale,
            height: f64::from(bounds.height) / scale,
            is_maximized,
        });
    }
    memory.watch(areas);
    if is_translucent(appearance) {
        builder = builder.transparent(true).background_color(NOTHING);
        before_first_window(move |window| set_material(&window, appearance.material, is_dark));
    } else {
        builder = builder.background_color(background(is_dark));
    }
    builder.build()?;
    settle(app.handle());
    Ok(())
}

/// Width of the line that Windows 11 draws around the window. The windowing library keeps it out of
/// the page.
fn top_line(scale: f64) -> i32 {
    if OsVersion::current().build >= WINDOWS_11 {
        scale.round() as i32
    } else {
        0
    }
}

/// Bounds for the window that is about to open, their scale and whether to maximize it.
fn first_bounds(saved: Option<Placement>, areas: &[Area]) -> Option<(Bounds, f64, bool)> {
    let is_maximized = saved.is_some_and(|saved| saved.is_maximized);
    let known = saved.and_then(|saved| placement::restored(saved, areas));
    let (bounds, area) = match known {
        Some(known) => known,
        None => {
            let main = *areas.first()?;
            (placement::initial(main), main)
        }
    };
    Some((bounds, area.scale, is_maximized))
}

/// The free part of every monitor, the main one first.
fn areas<R: Runtime>(app: &AppHandle<R>) -> Vec<Area> {
    let area = |monitor: &Monitor| {
        let free = monitor.work_area();
        let scale = monitor.scale_factor();
        Area {
            bounds: bounds(free.position, free.size).inset(top_line(scale)),
            scale,
        }
    };
    // Without a screen there is nothing to respect, and the window keeps its default size.
    let main = app.primary_monitor().ok().flatten().as_ref().map(area);
    let all = app.available_monitors().unwrap_or_default();
    let others = all.iter().map(area).filter(|area| Some(*area) != main);
    main.into_iter().chain(others).collect()
}

fn bounds(position: PhysicalPosition<i32>, size: PhysicalSize<u32>) -> Bounds {
    let length = |length: u32| i32::try_from(length).unwrap_or(i32::MAX);
    Bounds {
        x: position.x,
        y: position.y,
        width: length(size.width),
        height: length(size.height),
    }
}

/// What the user sees of the window, without the invisible border.
fn visible_bounds<R: Runtime>(window: &WebviewWindow<R>) -> tauri::Result<Bounds> {
    Ok(bounds(window.inner_position()?, window.inner_size()?))
}

fn shape<R: Runtime>(window: &WebviewWindow<R>) -> Option<WindowShape> {
    window_shape(window.window_handle().ok()?)
}

/// Remembers where the user leaves the window, for the next time.
pub fn remember<R: Runtime>(app: &AppHandle<R>) {
    let Some(window) = app.get_webview_window(WINDOW) else {
        return;
    };
    let memory = app.state::<WindowMemory>();
    match shape(&window) {
        Some(WindowShape::Normal) => {
            if let (Ok(bounds), Ok(scale)) = (visible_bounds(&window), window.scale_factor()) {
                memory.set(Placement {
                    x: bounds.x,
                    y: bounds.y,
                    width: f64::from(bounds.width) / scale,
                    height: f64::from(bounds.height) / scale,
                    is_maximized: false,
                });
            }
        }
        Some(WindowShape::Maximized) => memory.set_maximized(),
        // It comes back with the shape that it had.
        Some(WindowShape::Minimized) | None => {}
    }
}

/// Brings the window back to the screen if part of it is outside.
fn settle<R: Runtime>(app: &AppHandle<R>) {
    let Some(window) = app.get_webview_window(WINDOW) else {
        return;
    };
    // The user decides where it goes, and Windows takes care of a maximized one.
    if shape(&window) != Some(WindowShape::Normal) || is_being_moved() {
        return;
    }
    let (Ok(now), Ok(outer)) = (visible_bounds(&window), window.outer_position()) else {
        return;
    };
    if let Some(bounds) = placement::corrected(now, &areas(app)) {
        let (left, top) = (now.x - outer.x, now.y - outer.y);
        // They fail only if the window is gone.
        let _ = window.set_position(PhysicalPosition::new(bounds.x - left, bounds.y - top));
        if (bounds.width, bounds.height) != (now.width, now.height) {
            let _ = window.set_size(PhysicalSize::new(bounds.width, bounds.height));
        }
    }
}

/// Puts the window in its place if a monitor, its resolution, its scale or its taskbar changed.
/// No event says so, but the window gets others then.
pub fn follow_screens<R: Runtime>(app: &AppHandle<R>, is_certain: bool) {
    let have_changed = app.state::<WindowMemory>().watch(areas(app));
    if !have_changed && !is_certain {
        return;
    }
    let app = app.clone();
    thread::spawn(move || {
        thread::sleep(REARRANGING);
        let handle = app.clone();
        // Fails only while the application is closing.
        let _ = app.run_on_main_thread(move || {
            settle(&handle);
            // With the old icon it would be blurry at worst.
            let _ = redraw_tray(&handle, is_taskbar_light());
        });
    });
}

/// Changes the background with the system, if the user did not choose a theme.
pub fn follow_theme<R: Runtime>(app: &AppHandle<R>) {
    let appearance = app.state::<SavedAppearance>().get();
    if appearance.theme.is_none()
        && let Some(window) = app.get_webview_window(WINDOW)
    {
        apply(&window, appearance);
    }
}

/// Changes the background of the open window.
pub fn apply<R: Runtime>(window: &WebviewWindow<R>, appearance: Appearance) {
    let is_dark = is_dark(appearance);
    // Nothing here can fail while the window is open, and the page is readable without it.
    let _ = window.set_theme(appearance.theme.map(window_theme));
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

fn window_theme(theme: Theme) -> tauri::Theme {
    match theme {
        Theme::Dark => tauri::Theme::Dark,
        Theme::Light => tauri::Theme::Light,
    }
}

/// Adds the tray icon, which keeps the application reachable while its window is closed.
pub fn add_tray<R: Runtime>(app: &TauriApp<R>) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Kryv", true, None::<&str>)?;
    let lock = MenuItem::with_id(app, "lock", "Lock now", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let is_light = is_taskbar_light();
    TrayIconBuilder::with_id(TRAY)
        .tooltip("Kryv")
        .icon(draw_tray(app.handle(), is_light)?)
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
    thread::spawn(move || follow_taskbar(&app, is_light));
    Ok(())
}

/// Redraws the tray icon when the taskbar changes between light and dark. The theme events of the
/// window do not help, because they follow the theme of the applications.
fn follow_taskbar<R: Runtime>(app: &AppHandle<R>, mut is_light: bool) {
    // If the key cannot be watched, the icon keeps the color that it had at the start.
    let _ = watch_user_key(PERSONALIZATION, || {
        let is_light_now = is_taskbar_light();
        if is_light_now != is_light && redraw_tray(app, is_light_now).is_ok() {
            is_light = is_light_now;
        }
    });
}

fn redraw_tray<R: Runtime>(app: &AppHandle<R>, is_light: bool) -> tauri::Result<()> {
    match app.tray_by_id(TRAY) {
        Some(tray) => tray.set_icon(Some(draw_tray(app, is_light)?)),
        None => Ok(()),
    }
}

/// Draws the icon for the scale of the main monitor, which has the taskbar with the icons.
fn draw_tray<R: Runtime>(app: &AppHandle<R>, is_light: bool) -> tauri::Result<Image<'static>> {
    let scale = app
        .primary_monitor()?
        .map_or(1.0, |monitor| monitor.scale_factor());
    tray_icon(scale, is_light)
}

fn is_taskbar_light() -> bool {
    personalization("SystemUsesLightTheme") == Some(1)
}

/// Brings the window to the front.
pub fn show<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        if !window.is_visible().unwrap_or(true) {
            // The screens may have changed while nobody saw it.
            settle(app);
        }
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
    app.state::<WindowMemory>().save();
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
        Event::UpdatesChecked => app.emit("updates-checked", ()),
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
