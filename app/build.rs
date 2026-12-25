//! Declares the commands, so that each one needs a permission in `capabilities/main.json`.

use tauri_build::{AppManifest, Attributes, WindowsAttributes};

const COMMANDS: &[&str] = &[
    "set_appearance",
    "vault_state",
    "password_strength",
    "create_vault",
    "unlock",
    "lock",
    "touch",
    "change_password",
    "list_projects",
    "project_detail",
    "add_folder",
    "link_folder",
    "preview_save",
    "save_to_vault",
    "write_files",
    "set_delivery",
    "add_variable",
    "edit_variable",
    "delete_variable",
    "undo_edit",
    "reveal_value",
    "variable_history",
    "reveal_version",
    "restore_version",
    "compare",
    "find_leaks",
    "copy_value",
    "copy_run_command",
    "detections",
    "accept_detection",
    "dismiss_detection",
    "add_watch_folder",
    "choose_backup",
    "restore_backup",
    "restore_matches",
    "load_projects",
    "export_backup",
    "account",
    "sign_in",
    "cancel_sign_in",
    "replace_device",
    "turn_on_sync",
    "join_account",
    "save_kit",
    "forget_new_key",
    "change_secret_key",
    "prepare_new_key",
    "confirm_new_key",
    "cancel_new_key",
    "finish_new_key",
    "accept_new_key",
    "synchronize",
    "devices",
    "revoke_device",
    "ways_in",
    "add_passkey",
    "remove_passkey",
    "create_recovery_codes",
    "disconnect_github",
    "sign_out",
    "delete_account",
    "set_synchronized",
    "conflicts",
    "reveal_conflict",
    "resolve_conflict",
    "cover_screen",
    "hides_secrets",
    "diagnostic_report",
    "copy_report",
    "set_hides_secrets",
    "updates",
    "check_updates",
    "set_automatic_updates",
    "install_update",
];

fn main() {
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        // LOAD_LIBRARY_SEARCH_SYSTEM32, for the DLLs that load before `main` can restrict the
        // search.
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        if std::env::var("PROFILE").is_ok_and(|profile| profile == "release") {
            // Even with `strip`, the program would name the file with its debug symbols.
            println!("cargo:rustc-link-arg-bins=/DEBUG:NONE");
        }
    }
    let manifest = AppManifest::new().commands(COMMANDS);
    // Tauri would link the Universal CRT dynamically; `+crt-static` in `.cargo/config.toml` links
    // all of the C runtime instead.
    let windows = WindowsAttributes::new().static_vc_runtime(false);
    let attributes = Attributes::new()
        .app_manifest(manifest)
        .windows_attributes(windows);
    if let Err(error) = tauri_build::try_build(attributes) {
        panic!("{error:#}");
    }
}
