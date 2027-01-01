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
#[cfg(windows)]
pub mod path;
mod placement;
mod quit;
mod settings;
mod shield;
mod system;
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

#[cfg(windows)]
const NO_WEBVIEW: &str = "Kryv needs Microsoft Edge WebView2 to show its window, and this computer does not \
    have it.\n\nRun the installer of Kryv again to add it. Your vault was not touched.";
#[cfg(unix)]
const NO_WEBVIEW: &str =
    "Kryv cannot use the web view of this system to show its window. Your vault was not touched.";

pub(crate) type SharedApp = Arc<App>;

/// Runs the application until the user quits. With `--quit` it only closes the one that is running,
/// so that the installer can replace it. The installer also uses it to change `PATH`.
pub fn run() -> tauri::Result<ExitCode> {
    #[cfg(windows)]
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
    let Some(first) = quit::First::claim(&context.config().identifier) else {
        return Ok(ExitCode::SUCCESS);
    };
    let app = tauri::Builder::default()
        .invoke_handler(commands::handler())
        .setup(move |app| {
            let home = Kryv::default_home().ok_or("KRYV_HOME is not an absolute path")?;
            let handle = app.handle().clone();
            let kryv = Kryv::new(home, Box::new(SystemStore));
            app.manage(App::new(kryv, move |event| window::emit(&handle, &event)));
            let settings = match cfg!(windows) {
                true => app.path().app_local_data_dir()?,
                // `~/.config` in Linux, and next to the vault in macOS.
                false => app.path().app_config_dir()?,
            };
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
            let handle = app.handle().clone();
            first.listen(move || {
                let app = handle.clone();
                // Fails only while the application is closing.
                let _ = handle.run_on_main_thread(move || window::show(&app));
            });
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                match system::STAYS_IN_TRAY {
                    true => window::hide(window.app_handle()),
                    false => window.app_handle().exit(0),
                }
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
    app.run(|app, event| match event {
        RunEvent::Exit => {
            app.state::<WindowMemory>().save();
            app.state::<SharedApp>().close();
        }
        // A click on the icon of the Dock while the window is closed.
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => window::show(app),
        _ => {}
    });
    Ok(ExitCode::SUCCESS)
}
