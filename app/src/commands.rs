//! Entry points for the interface. Each one hands over to [`App`], outside the main thread.
//! Folders and files are chosen in system dialogs opened here, never named by the interface.

use std::path::PathBuf;
use std::sync::Arc;

use rfd::FileDialog;
use tauri::ipc::Invoke;
use tauri::{Manager, Runtime, State, WebviewWindow};

use crate::app::App;
use crate::appearance::{Appearance, SavedAppearance};
use crate::clipboard::LIFETIME;
use crate::error::Result;
use crate::input::{JoinProof, Method, Mode, Proof, Secret, Value};
use crate::output::{
    AccountView, Added, ChangeView, ComparisonView, ConflictView, DetailView, DetectionView,
    DeviceView, JoinedView, LeaksView, Loaded, MatchView, NewKeyView, NextView, ProjectView,
    Revealed, StrengthView, VaultState, VersionView, WaysInView,
};
use crate::shield::Shield;
use crate::updates::{Updates, UpdatesView};
use crate::window;

type Shared<'a> = State<'a, Arc<App>>;

/// Returns the handler for every command.
pub fn handler<R: Runtime>() -> impl Fn(Invoke<R>) -> bool + Send + Sync + 'static {
    let run: fn(Invoke<R>) -> bool = tauri::generate_handler![
        set_appearance,
        cover_screen,
        hides_secrets,
        set_hides_secrets,
        diagnostic_report,
        copy_report,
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
        account,
        sign_in,
        cancel_sign_in,
        replace_device,
        turn_on_sync,
        join_account,
        save_kit,
        forget_new_key,
        change_secret_key,
        prepare_new_key,
        confirm_new_key,
        cancel_new_key,
        finish_new_key,
        accept_new_key,
        synchronize,
        devices,
        revoke_device,
        ways_in,
        add_passkey,
        remove_passkey,
        create_recovery_codes,
        disconnect_github,
        sign_out,
        delete_account,
        set_synchronized,
        conflicts,
        reveal_conflict,
        resolve_conflict,
        updates,
        check_updates,
        set_automatic_updates,
        install_update,
    ];
    move |invoke| {
        let webview = invoke.message.webview_ref();
        if let Some(shield) = webview.try_state::<Shield>() {
            shield.before(invoke.message.command(), &webview.window());
        }
        run(invoke)
    }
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
fn updates(updates: State<'_, Arc<Updates>>) -> UpdatesView {
    updates.view()
}

#[tauri::command(async)]
fn check_updates(updates: State<'_, Arc<Updates>>) -> Result<()> {
    updates.check()
}

#[tauri::command(async)]
fn set_automatic_updates(updates: State<'_, Arc<Updates>>, automatic: bool) -> Result<()> {
    updates.set_automatic(automatic)
}

#[tauri::command(async)]
fn install_update(updates: State<'_, Arc<Updates>>, version: &str) -> Result<()> {
    updates.install(version)
}

/// The page says whether there is a secret on the screen. Not `async`, so that it runs in the order of the page.
#[tauri::command]
fn cover_screen<R: Runtime>(window: WebviewWindow<R>, shield: State<'_, Shield>, has_secret: bool) {
    shield.cover(&window, has_secret);
}

#[tauri::command(async)]
fn diagnostic_report(app: Shared<'_>) -> String {
    app.diagnostic_report()
}

#[tauri::command(async)]
fn copy_report(app: Shared<'_>) -> Result<()> {
    app.copy_report()
}

#[tauri::command(async)]
fn hides_secrets(shield: State<'_, Shield>) -> bool {
    shield.is_on()
}

#[tauri::command(async)]
fn set_hides_secrets(shield: State<'_, Shield>, is_on: bool) -> Result<()> {
    shield.set(is_on)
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

#[tauri::command(async)]
fn account(app: Shared<'_>) -> Result<Option<AccountView>> {
    app.account()
}

#[tauri::command(async)]
fn sign_in(app: Shared<'_>, server: &str, method: Method, again: bool) -> Result<NextView> {
    app.sign_in(server, method, again)
}

#[tauri::command(async)]
fn cancel_sign_in(app: Shared<'_>) {
    app.cancel_sign_in();
}

#[tauri::command(async)]
fn replace_device(app: Shared<'_>, device: &str) -> Result<NextView> {
    app.replace_device(device)
}

#[tauri::command(async)]
fn turn_on_sync(
    app: Shared<'_>,
    password: Secret,
    uses_secret_key: bool,
) -> Result<Option<Revealed>> {
    let key = app.turn_on_sync(&password.0, uses_secret_key)?;
    Ok(key.map(Revealed))
}

#[tauri::command(async)]
fn join_account(app: Shared<'_>, proof: JoinProof, replace: bool) -> Result<JoinedView> {
    app.join_account(proof, replace)
}

#[tauri::command(async)]
fn save_kit<R: Runtime>(app: Shared<'_>, window: WebviewWindow<R>) -> Result<bool> {
    let dialog = FileDialog::new()
        .set_parent(&window)
        .set_title("Save the recovery kit")
        .add_filter("Text", &["txt"])
        .set_file_name("kryv-recovery-kit.txt");
    let Some(target) = dialog.save_file() else {
        return Ok(false);
    };
    app.save_kit(&target)?;
    Ok(true)
}

#[tauri::command(async)]
fn forget_new_key(app: Shared<'_>) {
    app.forget_new_key();
}

#[tauri::command(async)]
fn change_secret_key(app: Shared<'_>, password: Secret, is_used: bool) -> Result<Option<Revealed>> {
    let key = app.change_secret_key(&password.0, is_used)?;
    Ok(key.map(Revealed))
}

#[tauri::command(async)]
fn prepare_new_key(app: Shared<'_>, password: Secret) -> Result<NewKeyView> {
    Ok(app.prepare_new_key(&password.0)?.into())
}

#[tauri::command(async)]
fn confirm_new_key(app: Shared<'_>) -> Result<()> {
    app.confirm_new_key()
}

#[tauri::command(async)]
fn cancel_new_key(app: Shared<'_>) -> Result<()> {
    app.cancel_new_key()
}

#[tauri::command(async)]
fn finish_new_key(app: Shared<'_>) -> Result<()> {
    app.finish_new_key()
}

#[tauri::command(async)]
fn accept_new_key(app: Shared<'_>, password: Secret, secret_key: Option<Secret>) -> Result<()> {
    app.accept_new_key(&password.0, secret_key.as_ref().map(|key| &key.0))
}

#[tauri::command(async)]
fn synchronize(app: Shared<'_>) -> Result<()> {
    app.synchronize()
}

#[tauri::command(async)]
fn devices(app: Shared<'_>) -> Result<Vec<DeviceView>> {
    app.devices()
}

#[tauri::command(async)]
fn revoke_device(app: Shared<'_>, device: &str) -> Result<()> {
    app.revoke_device(device)
}

#[tauri::command(async)]
fn ways_in(app: Shared<'_>) -> Result<WaysInView> {
    app.ways_in()
}

#[tauri::command(async)]
fn add_passkey(app: Shared<'_>, name: &str) -> Result<()> {
    app.add_passkey(name)
}

#[tauri::command(async)]
fn remove_passkey(app: Shared<'_>, passkey: &str) -> Result<()> {
    app.remove_passkey(passkey)
}

#[tauri::command(async)]
fn create_recovery_codes(app: Shared<'_>) -> Result<Vec<Revealed>> {
    let codes = app.create_recovery_codes()?;
    Ok(codes.into_iter().map(Revealed).collect())
}

#[tauri::command(async)]
fn disconnect_github(app: Shared<'_>) -> Result<()> {
    app.disconnect_github()
}

#[tauri::command(async)]
fn sign_out(app: Shared<'_>) -> Result<bool> {
    app.sign_out()
}

#[tauri::command(async)]
fn delete_account(app: Shared<'_>) -> Result<()> {
    app.delete_account()
}

#[tauri::command(async)]
fn set_synchronized(app: Shared<'_>, project: &str, is_synced: bool) -> Result<()> {
    app.set_synchronized(project, is_synced)
}

#[tauri::command(async)]
fn conflicts(app: Shared<'_>) -> Result<Vec<ConflictView>> {
    app.conflicts()
}

#[tauri::command(async)]
fn reveal_conflict(app: Shared<'_>, variable: &str, is_mine: bool) -> Result<Revealed> {
    app.reveal_conflict(variable, is_mine).map(Revealed)
}

#[tauri::command(async)]
fn resolve_conflict(app: Shared<'_>, variable: &str, keep_mine: bool) -> Result<()> {
    app.resolve_conflict(variable, keep_mine)
}

fn choose_folder<R: Runtime>(window: &WebviewWindow<R>, title: &str) -> Option<PathBuf> {
    FileDialog::new()
        .set_parent(window)
        .set_title(title)
        .pick_folder()
}
