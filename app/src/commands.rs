//! Entry points for the interface. Each one hands over to [`App`], outside the main thread.
//! Folders and files are chosen in system dialogs opened here, never named by the interface.

use std::path::PathBuf;
use std::sync::Arc;

use rfd::FileDialog;
use secrecy::{ExposeSecret, SecretString};
use serde::{Serialize, Serializer};
use tauri::ipc::Invoke;
use tauri::{Runtime, State, WebviewWindow};

use crate::app::App;
use crate::appearance::{Appearance, SavedAppearance};
use crate::clipboard::LIFETIME;
use crate::error::Result;
use crate::input::{Mode, Proof, Secret, Value};
use crate::output::{
    Added, ChangeView, ComparisonView, DetailView, DetectionView, LeaksView, Loaded, MatchView,
    ProjectView, StrengthView, VaultState, VersionView,
};
use crate::window;

type Shared<'a> = State<'a, Arc<App>>;

/// A secret on its way to the interface.
pub struct Revealed(SecretString);

impl Serialize for Revealed {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.expose_secret())
    }
}

/// Returns the handler for every command.
pub fn handler<R: Runtime>() -> impl Fn(Invoke<R>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        set_appearance,
        vault_state,
        password_strength,
        create_vault,
        unlock,
        lock,
        touch,
        change_password,
        list_projects,
        project_detail,
        add_folder,
        link_folder,
        preview_save,
        save_to_vault,
        write_files,
        set_delivery,
        add_variable,
        edit_variable,
        delete_variable,
        undo_edit,
        reveal_value,
        variable_history,
        reveal_version,
        restore_version,
        compare,
        find_leaks,
        copy_value,
        copy_run_command,
        detections,
        accept_detection,
        dismiss_detection,
        add_watch_folder,
        choose_backup,
        restore_backup,
        restore_matches,
        load_projects,
        export_backup,
    ]
}

#[tauri::command(async)]
fn set_appearance<R: Runtime>(
    window: WebviewWindow<R>,
    saved: State<'_, SavedAppearance>,
    appearance: Appearance,
) -> Result<()> {
    saved.set(appearance)?;
    window::apply(&window, appearance);
    Ok(())
}

#[tauri::command(async)]
fn vault_state(app: Shared<'_>) -> Result<VaultState> {
    app.vault_state()
}

#[tauri::command(async)]
fn password_strength(app: Shared<'_>, password: Secret) -> StrengthView {
    app.password_strength(&password.0)
}

#[tauri::command(async)]
fn create_vault(app: Shared<'_>, password: Secret) -> Result<Revealed> {
    app.create_vault(&password.0).map(Revealed)
}

#[tauri::command(async)]
fn unlock(app: Shared<'_>, proof: Proof) -> Result<()> {
    app.unlock(proof)
}

#[tauri::command(async)]
fn lock(app: Shared<'_>) -> Result<()> {
    app.lock()
}

#[tauri::command(async)]
fn touch(app: Shared<'_>) -> Result<u64> {
    app.touch()
}

#[tauri::command(async)]
fn change_password(app: Shared<'_>, proof: Proof, password: Secret) -> Result<bool> {
    app.change_password(proof, &password.0)
}

#[tauri::command(async)]
fn list_projects(app: Shared<'_>) -> Result<Vec<ProjectView>> {
    app.list_projects()
}

#[tauri::command(async)]
fn project_detail(app: Shared<'_>, project: &str) -> Result<DetailView> {
    app.project_detail(project)
}

#[tauri::command(async)]
fn add_folder<R: Runtime>(
    app: Shared<'_>,
    window: WebviewWindow<R>,
    as_new: Option<u32>,
) -> Result<Option<Added>> {
    if let Some(token) = as_new {
        return app.add_as_new(token).map(Some);
    }
    let folder = choose_folder(&window, "Add a project folder");
    folder.map(|folder| app.add_folder(&folder)).transpose()
}

#[tauri::command(async)]
fn link_folder<R: Runtime>(
    app: Shared<'_>,
    window: WebviewWindow<R>,
    project: &str,
) -> Result<bool> {
    // Checked before opening the dialog.
    let name = app.project_detail(project)?.project.name;
    let Some(folder) = choose_folder(&window, &format!("Choose the folder of {name}")) else {
        return Ok(false);
    };
    app.link_folder(project, &folder)?;
    Ok(true)
}

#[tauri::command(async)]
fn preview_save(app: Shared<'_>, project: &str, replace: bool) -> Result<Vec<ChangeView>> {
    app.preview_save(project, replace)
}

#[tauri::command(async)]
fn save_to_vault(app: Shared<'_>, project: &str) -> Result<()> {
    app.save_to_vault(project)
}

#[tauri::command(async)]
fn write_files(app: Shared<'_>, project: &str, overwrite: bool) -> Result<usize> {
    app.write_files(project, overwrite)
}

#[tauri::command(async)]
fn set_delivery(app: Shared<'_>, project: &str, mode: Mode) -> Result<()> {
    app.set_delivery(project, mode)
}

#[tauri::command(async)]
fn add_variable(
    app: Shared<'_>,
    file: &str,
    key: &str,
    value: Value,
    description: &str,
) -> Result<()> {
    app.add_variable(file, key, &value.0, description)
}

/// Leaves alone what is missing.
#[tauri::command(async)]
fn edit_variable(
    app: Shared<'_>,
    variable: &str,
    rev: u32,
    value: Option<Value>,
    description: Option<&str>,
) -> Result<()> {
    let value = value.as_ref().map(|value| &value.0);
    app.edit_variable(variable, rev, value, description)
}

#[tauri::command(async)]
fn delete_variable(app: Shared<'_>, variable: &str, rev: u32) -> Result<()> {
    app.delete_variable(variable, rev)
}

#[tauri::command(async)]
fn undo_edit(app: Shared<'_>, project: &str) -> Result<()> {
    app.undo_edit(project)
}

#[tauri::command(async)]
fn reveal_value(app: Shared<'_>, variable: &str) -> Result<Revealed> {
    app.reveal_value(variable).map(Revealed)
}

#[tauri::command(async)]
fn variable_history(app: Shared<'_>, variable: &str) -> Result<Vec<VersionView>> {
    app.variable_history(variable)
}

#[tauri::command(async)]
fn reveal_version(app: Shared<'_>, variable: &str, version: &str) -> Result<Revealed> {
    app.reveal_version(variable, version).map(Revealed)
}

#[tauri::command(async)]
fn restore_version(app: Shared<'_>, variable: &str, rev: u32, version: &str) -> Result<bool> {
    app.restore_version(variable, rev, version)
}

#[tauri::command(async)]
fn compare(app: Shared<'_>, left: &str, right: &str) -> Result<ComparisonView> {
    app.compare(left, right)
}

#[tauri::command(async)]
fn find_leaks(app: Shared<'_>, project: &str) -> Result<LeaksView> {
    app.find_leaks(project)
}

#[tauri::command(async)]
fn copy_value(app: Shared<'_>, variable: &str) -> Result<()> {
    app.copy_value(variable, LIFETIME)
}

#[tauri::command(async)]
fn copy_run_command(app: Shared<'_>, project: &str) -> Result<()> {
    app.copy_run_command(project)
}

#[tauri::command(async)]
fn detections(app: Shared<'_>) -> Result<Vec<DetectionView>> {
    app.detections()
}

#[tauri::command(async)]
fn accept_detection(app: Shared<'_>, project: &str, token: u32) -> Result<usize> {
    app.accept_detection(project, token)
}

#[tauri::command(async)]
fn dismiss_detection(app: Shared<'_>, token: u32) -> Result<()> {
    app.dismiss_detection(token)
}

#[tauri::command(async)]
fn add_watch_folder<R: Runtime>(
    app: Shared<'_>,
    window: WebviewWindow<R>,
    token: Option<u32>,
) -> Result<bool> {
    if let Some(token) = token {
        app.watch_offered(token)?;
        return Ok(true);
    }
    let Some(folder) = choose_folder(&window, "Choose the folder where you keep your projects")
    else {
        return Ok(false);
    };
    app.watch_folder(&folder)?;
    Ok(true)
}

#[tauri::command(async)]
fn choose_backup<R: Runtime>(app: Shared<'_>, window: WebviewWindow<R>) -> Option<String> {
    let dialog = FileDialog::new()
        .set_parent(&window)
        .set_title("Choose a Kryv backup")
        .add_filter("Kryv backup", &["kryv"]);
    dialog.pick_file().map(|backup| app.choose_backup(backup))
}

#[tauri::command(async)]
fn restore_backup(app: Shared<'_>, proof: Proof, replace: bool) -> Result<usize> {
    app.restore_backup(&proof, replace)
}

#[tauri::command(async)]
fn restore_matches(app: Shared<'_>) -> Result<Vec<MatchView>> {
    app.restore_matches()
}

#[tauri::command(async)]
fn load_projects(app: Shared<'_>, choices: Vec<(String, u32)>) -> Result<Vec<Loaded>> {
    app.load_projects(&choices)
}

#[tauri::command(async)]
fn export_backup<R: Runtime>(app: Shared<'_>, window: WebviewWindow<R>) -> Result<bool> {
    let dialog = FileDialog::new()
        .set_parent(&window)
        .set_title("Save an encrypted backup")
        .add_filter("Kryv backup", &["kryv"])
        .set_file_name("backup.kryv");
    let Some(target) = dialog.save_file() else {
        return Ok(false);
    };
    app.export_backup(&target)?;
    Ok(true)
}

fn choose_folder<R: Runtime>(window: &WebviewWindow<R>, title: &str) -> Option<PathBuf> {
    FileDialog::new()
        .set_parent(window)
        .set_title(title)
        .pick_folder()
}
