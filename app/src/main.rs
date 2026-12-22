//! Starts the desktop application.

#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> tauri::Result<ExitCode> {
    kryv_core::hide_panic_messages();
    kryv_platform::restrict_dll_search()?;
    kryv_platform::keep_heap_out_of_crash_reports()?;
    kryv_app::run()
}
