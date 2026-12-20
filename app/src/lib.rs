//! Desktop application of Kryv. It shows what `kryv-core` does and adds no vault logic.

#![forbid(unsafe_code)]

mod app;
mod auto_lock;
mod clipboard;
pub mod commands;
mod error;
pub mod input;
mod output;
mod window;

use std::sync::Arc;

use kryv_core::{Kryv, SystemStore};
use tauri::{Manager, RunEvent, WindowEvent};

pub use app::{App, Event};
pub use error::{Failure, Kind};
pub use window::Glass;

pub(crate) type SharedApp = Arc<App>;

/// Runs the application until the user quits.
pub fn run() -> tauri::Result<()> {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            window::show(app);
        }))
        .invoke_handler(commands::handler())
        .setup(|app| {
            app.manage(window::apply_glass(app));
            let home = Kryv::default_home().ok_or("KRYV_HOME is not an absolute path")?;
            let handle = app.handle().clone();
            let kryv = Kryv::new(home, Box::new(SystemStore));
            app.manage(App::new(kryv, move |event| window::emit(&handle, &event)));
            window::add_tray(app)?;
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                window::hide(window.app_handle());
            }
            // Windows reports no size while the window is minimized.
            WindowEvent::Resized(size) => {
                window::set_page_visible(window.app_handle(), size.width > 0 && size.height > 0);
            }
            _ => {}
        })
        .build(tauri::generate_context!())?;
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            app.state::<SharedApp>().close();
        }
    });
    Ok(())
}
