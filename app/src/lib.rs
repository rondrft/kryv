//! Desktop application of Kryv. It shows what `kryv-core` does and adds no vault logic.

#![forbid(unsafe_code)]

mod app;
mod appearance;
mod auto_lock;
mod clipboard;
pub mod commands;
mod error;
pub mod input;
mod output;
pub mod path;
mod quit;
mod tray_icon;
mod window;

use std::process::ExitCode;
use std::sync::Arc;

use kryv_core::{Kryv, SystemStore};
use tauri::{Manager, RunEvent, WindowEvent};

pub use app::{App, Event};
pub use appearance::{Appearance, Material, SavedAppearance, Theme};
pub use error::{Failure, Kind};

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
            let settings = app.path().app_local_data_dir()?.join("appearance.json");
            let saved = SavedAppearance::load(settings);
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
            // One of them follows whenever the window is minimized or restored.
            WindowEvent::Resized(_) | WindowEvent::Focused(_) => {
                window::sync_page(window.app_handle());
            }
            _ => {}
        })
        .build(context)?;
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            app.state::<SharedApp>().close();
        }
    });
    Ok(ExitCode::SUCCESS)
}
