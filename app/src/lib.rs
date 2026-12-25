//! Desktop application of Kryv. It shows what `kryv-core` does and adds no vault logic.

#![forbid(unsafe_code)]

mod app;
mod appearance;
mod clipboard;
pub mod commands;
mod error;
pub mod input;
mod memory;
mod output;
pub mod path;
mod placement;
mod quit;
mod settings;
mod shield;
mod timer;
mod tray_icon;
mod updates;
mod window;

use std::process::ExitCode;
use std::sync::Arc;

use kryv_core::{Kryv, SystemStore};
use tauri::{Manager, RunEvent, WindowEvent};

pub use app::{App, Event};
pub use appearance::{Appearance, Material, SavedAppearance, Theme};
pub use error::{Failure, Kind};
use memory::WindowMemory;
pub use shield::Shield;
pub use updates::{Updates, UpdatesView};

const NO_WEBVIEW: &str = "Kryv needs Microsoft Edge WebView2 to show its window, and this computer does not \
    have it.\n\nRun the installer of Kryv again to add it. Your vault was not touched.";

pub(crate) type SharedApp = Arc<App>;

/// Runs the application until the user quits. With `--quit` it only closes the one that is running,
/// so that the installer can replace it. The installer also uses it to change `PATH`.
pub fn run() -> tauri::Result<ExitCode> {
    if let Some(code) = path::request(std::env::args_os().skip(1), path::user_environment) {
        return Ok(code);
    }
    let context = tauri::generate_context!();
    if quit::is_requested(std::env::args_os().skip(1)) {
        return Ok(quit::request(&context.config().identifier));
    }
    if tauri::webview_version().is_err() {
        // Without it there is no window where the error could be.
        kryv_platform::show_error("Kryv", NO_WEBVIEW);
        return Ok(ExitCode::FAILURE);
    }
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            window::show(app);
        }))
        .invoke_handler(commands::handler())
        .setup(|app| {
            let home = Kryv::default_home().ok_or("KRYV_HOME is not an absolute path")?;
            let handle = app.handle().clone();
            let kryv = Kryv::new(home, Box::new(SystemStore));
            app.manage(App::new(kryv, move |event| window::emit(&handle, &event)));
            let settings = app.path().app_local_data_dir()?;
            app.manage(WindowMemory::load(settings.join("window.json")));
            app.manage(Shield::load(settings.join("shield.json")));
            let handle = app.handle().clone();
            let version = app.package_info().version.to_string();
            app.manage(Updates::load(&settings, &version, move || {
                window::emit(&handle, &Event::UpdatesChecked);
            }));
            let saved = SavedAppearance::load(settings.join("appearance.json"));
            let appearance = saved.get();
            app.manage(saved);
            window::open(app, appearance)?;
            window::add_tray(app)?;
            let handle = app.handle().clone();
            quit::listen(&app.config().identifier, move || handle.exit(0));
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                window::hide(window.app_handle());
            }
            WindowEvent::Moved(_) => window::remember(window.app_handle()),
            // One of them follows whenever the window is minimized or restored.
            WindowEvent::Resized(_) | WindowEvent::Focused(true) => {
                window::remember(window.app_handle());
                window::sync_page(window.app_handle());
                window::follow_screens(window.app_handle(), false);
            }
            WindowEvent::Focused(false) => {
                window::sync_page(window.app_handle());
                // Windows may end the application without a word when the user signs out.
                window.state::<WindowMemory>().save();
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                window::follow_screens(window.app_handle(), true);
            }
            WindowEvent::ThemeChanged(_) => window::follow_theme(window.app_handle()),
            _ => {}
        })
        .build(context)?;
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            app.state::<WindowMemory>().save();
            app.state::<SharedApp>().close();
        }
    });
    Ok(ExitCode::SUCCESS)
}
