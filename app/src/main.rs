//! Starts the desktop application.

#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> tauri::Result<ExitCode> {
    kryv_platform::restrict_dll_search()?;
    kryv_app::run()
}
