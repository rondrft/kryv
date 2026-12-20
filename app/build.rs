//! Declares the commands, so that each one needs a permission in `capabilities/main.json`.

use tauri_build::{AppManifest, Attributes};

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
    "reveal_value",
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
];

fn main() {
    let manifest = AppManifest::new().commands(COMMANDS);
    let attributes = Attributes::new().app_manifest(manifest);
    if let Err(error) = tauri_build::try_build(attributes) {
        panic!("{error:#}");
    }
}
