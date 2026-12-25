mod account;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use kryv_core::{
    Credential, Delivery, Edit, Error, Found, Kryv, Match, OldKey, ProjectId, RecoveryKey, Review,
    Signal, Suggestion, VariableId, VaultError, Watcher, Workspace, display_text,
    password_strength,
};
use secrecy::{ExposeSecret, SecretString};

use crate::clipboard::{self, CopiedValue};
use crate::error::{Failure, Kind, Result};
use crate::input::{Mode, Proof};
use crate::output::{
    Added, ChangeView, ComparisonView, DetailView, DetectionView, FolderView, LeaksView, Loaded,
    MatchView, Named, ProjectView, StrengthView, VaultState, VersionView, changes, shown, signal,
};
use crate::timer::Timer;
use account::AccountState;

/// How deep a watched folder is searched for projects.
const DEPTH: u32 = 3;
/// Most folders that can be loaded at once, far above any real vault.
const MAX_LOADS: usize = 500;
/// Longest name and description of a variable, in bytes.
const MAX_KEY: usize = 256;
const MAX_DESCRIPTION: usize = 1024;

/// What the application tells the interface without being asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The vault locked itself.
    Locked,
    /// Something changed in the watched folders.
    Changed,
    /// Projects with these names appeared in the watched folders.
    Detected(Vec<String>),
    /// A synchronization ended, well or not.
    Synchronized,
    /// The daily search for a new version ended, well or not.
    UpdatesChecked,
}

type Browse = Box<dyn Fn(&str) -> io::Result<()> + Send + Sync>;

/// The logic behind the commands. It keeps no vault key: every operation opens the vault with
/// the session and closes it again, so there is nothing to erase when the session ends.
pub struct App {
    inner: Mutex<Inner>,
    auto_lock: Timer,
    auto_sync: Timer,
    copied: CopiedValue,
    notify: Box<dyn Fn(Event) + Send + Sync>,
    browse: Browse,
    this: Weak<Self>,
}

struct Inner {
    kryv: Arc<Kryv>,
    /// Changes that the user is reviewing.
    reviews: HashMap<ProjectId, Review>,
    /// Folders offered to the interface, which only sees their tokens.
    folders: BTreeMap<u32, Found>,
    next_token: u32,
    dismissed: HashSet<PathBuf>,
    announced: HashSet<PathBuf>,
    backup: Option<PathBuf>,
    /// The last edit of a variable, which can be undone. Holds no value.
    edit: Option<Edit>,
    /// Lets the user choose a new password right after using the recovery key.
    recovery: Option<RecoveryKey>,
    watcher: Option<Watcher>,
    account: AccountState,
}

impl App {
    /// Starts the automatic lock. `notify` receives the events.
    pub fn new(kryv: Kryv, notify: impl Fn(Event) + Send + Sync + 'static) -> Arc<Self> {
        Self::with_browser(kryv, notify, kryv_platform::open_in_browser)
    }

    /// The same, but `browse` opens the pages. Only tests need it.
    pub fn with_browser(
        kryv: Kryv,
        notify: impl Fn(Event) + Send + Sync + 'static,
        browse: impl Fn(&str) -> io::Result<()> + Send + Sync + 'static,
    ) -> Arc<Self> {
        let app = Arc::new_cyclic(|this| Self {
            inner: Mutex::new(Inner {
                kryv: Arc::new(kryv),
                reviews: HashMap::new(),
                folders: BTreeMap::new(),
                next_token: 1,
                dismissed: HashSet::new(),
                announced: HashSet::new(),
                backup: None,
                edit: None,
                recovery: None,
                watcher: None,
                account: AccountState::default(),
            }),
            auto_lock: Timer::default(),
            auto_sync: Timer::default(),
            copied: CopiedValue::default(),
            notify: Box::new(notify),
            browse: Box::new(browse),
            this: Weak::clone(this),
        });
        let this = Arc::downgrade(&app);
        app.auto_lock.spawn(move || this.upgrade()?.expire());
        let this = Arc::downgrade(&app);
        app.auto_sync
            .spawn(move || this.upgrade()?.synchronize_quietly());
        app
    }

    /// Says which screen to show. Does not count as activity.
    pub fn vault_state(&self) -> Result<VaultState> {
        let mut inner = self.inner();
        let exists = inner.kryv.exists()?;
        let remaining = match inner.kryv.peek() {
            Ok((_, remaining)) => Some(remaining),
            Err(Error::NoVault | Error::Locked | Error::SessionExpired) => None,
            Err(error) => return Err(error.into()),
        };
        match remaining {
            Some(remaining) => {
                self.auto_lock.start(remaining);
                // The vault may have been unlocked from the command line.
                if inner.watcher.is_none() {
                    self.watch(&mut inner)?;
                    self.sync_soon();
                }
            }
            // Without a vault, the user may be signing in to bring one.
            None if !exists => self.forget_vault(&mut inner),
            None => self.forget(&mut inner),
        }
        Ok(VaultState {
            exists,
            unlocked: remaining.is_some(),
            remaining: remaining.unwrap_or_default().as_secs(),
        })
    }

    /// Rates a password while the user types it.
    pub fn password_strength(&self, password: &SecretString) -> StrengthView {
        password_strength(password).into()
    }

    /// Creates the vault and returns the recovery key, which cannot be shown again.
    pub fn create_vault(&self, password: &SecretString) -> Result<SecretString> {
        Ok(self.inner().kryv.init(password)?.to_display())
    }

    /// Unlocks the vault.
    pub fn unlock(&self, proof: Proof) -> Result<()> {
        let mut inner = self.inner();
        match proof {
            Proof::Password(password) => {
                inner.kryv.unlock(Credential::Password(&password.0))?;
                inner.recovery = None;
            }
            Proof::Recovery(text) => {
                let key = parse_recovery(&text.0)?;
                inner.kryv.unlock(Credential::Recovery(&key))?;
                inner.recovery = Some(key);
            }
            Proof::RecentRecovery => return Err(Failure::invalid("credential")),
        }
        self.auto_lock.start(inner.kryv.session_length());
        self.sync_soon();
        self.watch(&mut inner)
    }

    /// Locks the vault.
    pub fn lock(&self) -> Result<()> {
        let mut inner = self.inner();
        self.forget(&mut inner);
        Ok(inner.kryv.lock()?)
    }

    /// Renews the session because the user is active. Returns the seconds it lasts.
    pub fn touch(&self) -> Result<u64> {
        let inner = self.inner();
        self.open(&inner)?;
        Ok(inner.kryv.session_length().as_secs())
    }

    /// Replaces the master password. Returns whether nothing that the old one opens is left in the
    /// files of the vault.
    pub fn change_password(&self, proof: Proof, new: &SecretString) -> Result<bool> {
        let mut inner = self.inner();
        let old_key = match proof {
            Proof::Password(password) => {
                let credential = Credential::Password(&password.0);
                inner.kryv.change_password(credential, new)?
            }
            Proof::Recovery(text) => {
                let key = parse_recovery(&text.0)?;
                inner
                    .kryv
                    .change_password(Credential::Recovery(&key), new)?
            }
            Proof::RecentRecovery => {
                let key = inner.recovery.as_ref();
                let key = key.ok_or_else(|| Failure::invalid("credential"))?;
                inner.kryv.change_password(Credential::Recovery(key), new)?
            }
        };
        inner.recovery = None;
        if inner.kryv.peek().is_ok() {
            self.auto_lock.start(inner.kryv.session_length());
            self.sync_soon();
        }
        Ok(old_key == OldKey::Erased)
    }

    /// Describes every project.
    pub fn list_projects(&self) -> Result<Vec<ProjectView>> {
        let summaries = self.peek(&self.inner())?.summaries()?;
        Ok(summaries.into_iter().map(Into::into).collect())
    }

    /// Describes a project.
    pub fn project_detail(&self, project: &str) -> Result<DetailView> {
        let id = project.parse()?;
        let inner = self.inner();
        let mut detail = DetailView::from(self.peek(&inner)?.detail(id)?);
        let edit = inner.edit.as_ref().filter(|edit| edit.project == id);
        detail.last_edit = edit.map(Into::into);
        Ok(detail)
    }

    /// Adds a folder that the user chose in a system dialog.
    pub fn add_folder(&self, folder: &Path) -> Result<Added> {
        let mut inner = self.inner();
        let mut workspace = self.open(&inner)?;
        let found = workspace.detect(folder)?;
        let text = display_text(&found.folder.display().to_string());
        if matches!(found.matched, Match::Unknown) && !kryv_core::is_project(&found.folder) {
            let count = kryv_core::scan(&found.folder, DEPTH)
                .map_err(Error::from)?
                .len();
            if count > 0 {
                return Ok(Added::Container {
                    token: inner.offer(found),
                    folder: text,
                    count,
                });
            }
        }
        match workspace.add_project(&found, None) {
            Ok(project) => {
                self.sync_soon();
                self.watch(&mut inner)?;
                Ok(Added::Project {
                    id: project.id.to_string(),
                })
            }
            Err(Error::LooksKnown(..)) => {
                let projects = match &found.matched {
                    Match::Candidate(_, project) => vec![project.clone()],
                    Match::Ambiguous(_, projects) => projects.clone(),
                    Match::Known(_) | Match::Unknown => Vec::new(),
                };
                let projects = projects.into_iter().map(|project| Named {
                    id: project.id.to_string(),
                    name: display_text(&project.data.name),
                });
                Ok(Added::LooksKnown {
                    projects: projects.collect(),
                    token: inner.offer(found),
                    folder: text,
                })
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Adds an offered folder as a separate project, whatever it looks like.
    pub fn add_as_new(&self, token: u32) -> Result<Added> {
        let mut inner = self.inner();
        let found = inner.offered(token)?;
        let project = self.open(&inner)?.create_project(&found, None)?;
        self.watch(&mut inner)?;
        self.sync_soon();
        Ok(Added::Project {
            id: project.id.to_string(),
        })
    }

    /// Links a project to a folder that the user chose in a system dialog.
    pub fn link_folder(&self, project: &str, folder: &Path) -> Result<()> {
        let id = project.parse()?;
        let mut inner = self.inner();
        let mut workspace = self.open(&inner)?;
        let found = workspace.detect(folder)?;
        workspace.link_project(&found, id)?;
        self.watch(&mut inner)
    }

    /// Works out what saving the files of a project would change in the vault.
    pub fn preview_save(&self, project: &str, replace: bool) -> Result<Vec<ChangeView>> {
        let id = project.parse()?;
        let mut inner = self.inner();
        let mut workspace = self.open(&inner)?;
        let (folder, project) = workspace.folder_of(id)?;
        workspace.refresh_project(&folder, project)?;
        let plan = workspace.plan_push(&folder, id, &[], false, replace)?;
        inner.reviews.insert(id, plan.review());
        Ok(changes(&plan))
    }

    /// Saves exactly the changes that the user reviewed.
    pub fn save_to_vault(&self, project: &str) -> Result<()> {
        let id = project.parse()?;
        let mut inner = self.inner();
        let review = inner.reviews.remove(&id).ok_or_else(Failure::stale)?;
        let mut workspace = self.open(&inner)?;
        let (folder, _) = workspace.folder_of(id)?;
        // The user has already seen any conflict in the preview.
        let plan = workspace.plan_push(&folder, id, &[], false, true)?;
        if plan.review() != review {
            return Err(Failure::stale());
        }
        workspace.push(&plan)?;
        // Undoing it would take back a part of what was saved now.
        inner.edit = None;
        self.sync_soon();
        Ok(())
    }

    /// Writes the files of a project. Returns how many were written.
    pub fn write_files(&self, project: &str, overwrite: bool) -> Result<usize> {
        let id = project.parse()?;
        let mut workspace = self.open(&self.inner())?;
        let (folder, _) = workspace.folder_of(id)?;
        Ok(workspace.pull(&folder, id, &[], overwrite)?.written.len())
    }

    /// Chooses how the variables of a project are used.
    pub fn set_delivery(&self, project: &str, mode: Mode) -> Result<()> {
        let id = project.parse()?;
        let delivery = match mode {
            Mode::Files => Delivery::Files,
            Mode::Run => Delivery::Run,
        };
        self.open(&self.inner())?.set_delivery(id, delivery)?;
        self.sync_soon();
        Ok(())
    }

    /// Adds a variable to a file of the vault.
    pub fn add_variable(
        &self,
        file: &str,
        key: &str,
        value: &SecretString,
        description: &str,
    ) -> Result<()> {
        let file = file.parse()?;
        if key.len() > MAX_KEY {
            return Err(Failure::invalid("name"));
        }
        check_description(description)?;
        let mut inner = self.inner();
        let edit = self
            .open(&inner)?
            .add_variable(file, key, value, description)?;
        inner.edit = Some(edit);
        self.sync_soon();
        Ok(())
    }

    /// Changes what is given of a variable that is still at `rev`.
    pub fn edit_variable(
        &self,
        variable: &str,
        rev: u32,
        value: Option<&SecretString>,
        description: Option<&str>,
    ) -> Result<()> {
        let id = variable.parse()?;
        check_description(description.unwrap_or_default())?;
        let mut inner = self.inner();
        let edit = self
            .open(&inner)?
            .edit_variable(id, rev, value, description)?;
        if edit.is_some() {
            inner.edit = edit;
            self.sync_soon();
        }
        Ok(())
    }

    /// Deletes a variable that is still at `rev`.
    pub fn delete_variable(&self, variable: &str, rev: u32) -> Result<()> {
        let id = variable.parse()?;
        let mut inner = self.inner();
        let edit = self.open(&inner)?.delete_variable(id, rev)?;
        inner.edit = Some(edit);
        self.sync_soon();
        Ok(())
    }

    /// Undoes the last edit, if it was in this project.
    pub fn undo_edit(&self, project: &str) -> Result<()> {
        let id = project.parse()?;
        let mut inner = self.inner();
        let mut workspace = self.open(&inner)?;
        let edit = inner.edit.take_if(|edit| edit.project == id);
        // Taken even if it fails, because it would fail again.
        workspace.undo(&edit.ok_or_else(Failure::stale)?)?;
        self.sync_soon();
        Ok(())
    }

    /// Returns one value for the user to see.
    pub fn reveal_value(&self, variable: &str) -> Result<SecretString> {
        let id: VariableId = variable.parse()?;
        Ok(self.open(&self.inner())?.reveal(id)?)
    }

    /// Lists when a variable had other values, without the values.
    pub fn variable_history(&self, variable: &str) -> Result<Vec<VersionView>> {
        let id = variable.parse()?;
        let versions = self.open(&self.inner())?.history(id)?.into_iter();
        Ok(versions
            .map(|version| VersionView {
                id: version.id.to_string(),
                until: version.until,
            })
            .collect())
    }

    /// Returns one previous value for the user to see.
    pub fn reveal_version(&self, variable: &str, version: &str) -> Result<SecretString> {
        let (id, version) = (variable.parse()?, version.parse()?);
        Ok(self.open(&self.inner())?.reveal_version(id, version)?)
    }

    /// Gives a variable that is still at `rev` a value that it had. Returns whether it changed.
    pub fn restore_version(&self, variable: &str, rev: u32, version: &str) -> Result<bool> {
        let (id, version) = (variable.parse()?, version.parse()?);
        let mut inner = self.inner();
        let edit = self.open(&inner)?.restore_version(id, rev, version)?;
        let is_changed = edit.is_some();
        if is_changed {
            inner.edit = edit;
            self.sync_soon();
        }
        Ok(is_changed)
    }

    /// Compares two files of the vault, of one project or of two.
    pub fn compare(&self, left: &str, right: &str) -> Result<ComparisonView> {
        let (left, right) = (left.parse()?, right.parse()?);
        let mut workspace = self.open(&self.inner())?;
        let left = workspace.environment(left)?;
        let right = workspace.environment(right)?;
        Ok(workspace.compare(&left, &right)?.into())
    }

    /// Looks for the values of a project in its repository.
    pub fn find_leaks(&self, project: &str) -> Result<LeaksView> {
        let id = project.parse()?;
        let mut workspace = self.open(&self.inner())?;
        let (folder, _) = workspace.folder_of(id)?;
        let search = workspace.leak_search(&folder, id)?;
        // It may take long, and meanwhile the vault has to be able to lock itself.
        drop(workspace);
        Ok(search.run()?.into())
    }

    /// Copies one value without showing it to the interface.
    pub fn copy_value(&self, variable: &str, lifetime: Duration) -> Result<()> {
        let value = self.reveal_value(variable)?;
        self.copied.copy(value, lifetime).map_err(clipboard_error)
    }

    /// Copies the command that runs a project with its variables.
    pub fn copy_run_command(&self, project: &str) -> Result<()> {
        let detail = self.project_detail(project)?;
        clipboard::copy_plain(&detail.run_command).map_err(clipboard_error)
    }

    /// Writes a report for a bug report, without anything of the user.
    pub fn diagnostic_report(&self) -> String {
        let program = std::env::current_exe().unwrap_or_default();
        let command = program.with_file_name("bin").join("kryv.exe");
        // Without the lock, because checking a large vault takes a while.
        let kryv = Arc::clone(&self.inner().kryv);
        let checks = kryv.diagnose(&command, std::env::var_os("PATH").as_deref());
        let webview = tauri::webview_version().unwrap_or_else(|_| "unknown".to_owned());
        let facts = [("Program", "application".to_owned()), ("WebView2", webview)];
        kryv.report(&checks, &facts)
    }

    /// Copies that report.
    pub fn copy_report(&self) -> Result<()> {
        clipboard::copy_plain(&self.diagnostic_report()).map_err(clipboard_error)
    }

    /// Returns the new folders whose project is certain.
    pub fn detections(&self) -> Result<Vec<DetectionView>> {
        let mut inner = self.inner();
        let suggestions = self.peek(&inner)?.suggestions()?;
        let certain = inner.certain(&suggestions);
        let views = certain.into_iter().map(|(suggestion, signal, found)| {
            let project = &suggestion.project;
            DetectionView {
                project: project.id.to_string(),
                name: display_text(&project.data.name),
                files: shown(&suggestion.files),
                folder: inner.folder_view(*signal, found),
            }
        });
        Ok(views.collect())
    }

    /// Links an offered folder to a project that it matches, and writes its files.
    pub fn accept_detection(&self, project: &str, token: u32) -> Result<usize> {
        let id = project.parse()?;
        let mut inner = self.inner();
        let found = inner.offered(token)?;
        let report = self.open(&inner)?.accept(&found, id)?;
        self.watch(&mut inner)?;
        Ok(report.written.len())
    }

    /// Stops offering a folder until the application restarts.
    pub fn dismiss_detection(&self, token: u32) -> Result<()> {
        let mut inner = self.inner();
        let found = inner.offered(token)?;
        inner.dismissed.insert(found.folder);
        Ok(())
    }

    /// Watches a folder that the user chose in a system dialog.
    pub fn watch_folder(&self, folder: &Path) -> Result<()> {
        let mut inner = self.inner();
        self.open(&inner)?.add_root(folder, DEPTH)?;
        self.watch(&mut inner)
    }

    /// Watches an offered folder.
    pub fn watch_offered(&self, token: u32) -> Result<()> {
        let found = self.inner().offered(token)?;
        self.watch_folder(&found.folder)
    }

    /// Remembers the backup that the user chose in a system dialog, and returns its name.
    pub fn choose_backup(&self, backup: PathBuf) -> String {
        let name = backup.file_name().unwrap_or(backup.as_os_str());
        let name = name.to_string_lossy().into_owned();
        self.inner().backup = Some(backup);
        name
    }

    /// Restores the chosen backup and unlocks it with the same credential.
    pub fn restore_backup(&self, proof: &Proof, replace: bool) -> Result<usize> {
        let mut inner = self.inner();
        let backup = inner.backup.clone();
        let backup = backup.ok_or_else(|| Failure::invalid("backup"))?;
        let key;
        let credential = match proof {
            Proof::Password(password) => Credential::Password(&password.0),
            Proof::Recovery(text) => {
                key = parse_recovery(&text.0)?;
                Credential::Recovery(&key)
            }
            Proof::RecentRecovery => return Err(Failure::invalid("credential")),
        };
        let report = inner.kryv.import(&backup, credential, replace)?;
        self.forget(&mut inner);
        inner.kryv.unlock(credential)?;
        self.auto_lock.start(inner.kryv.session_length());
        self.watch(&mut inner)?;
        Ok(report.projects)
    }

    /// Returns every project with the folders where it could be.
    pub fn restore_matches(&self) -> Result<Vec<MatchView>> {
        let mut inner = self.inner();
        let mut workspace = self.peek(&inner)?;
        let mut suggestions = workspace.suggestions()?;
        let matches = workspace.summaries()?.into_iter().map(|summary| {
            let id = summary.project.id;
            let at = suggestions
                .iter()
                .position(|suggestion| suggestion.project.id == id);
            let folders = at.map(|at| suggestions.swap_remove(at).folders);
            let folders = folders.unwrap_or_default();
            MatchView {
                project: id.to_string(),
                name: display_text(&summary.project.data.name),
                remote: summary.project.data.remote.as_deref().map(display_text),
                linked: summary
                    .folder
                    .map(|folder| display_text(&folder.display().to_string())),
                folders: folders
                    .iter()
                    .map(|(signal, found)| inner.folder_view(*signal, found))
                    .collect(),
            }
        });
        Ok(matches.collect())
    }

    /// Links and writes several projects. One that fails does not stop the others.
    pub fn load_projects(&self, choices: &[(String, u32)]) -> Result<Vec<Loaded>> {
        if choices.is_empty() || choices.len() > MAX_LOADS {
            return Err(Failure::invalid("selection"));
        }
        let mut checked = Vec::new();
        for (project, token) in choices {
            let id: ProjectId = project.parse()?;
            checked.push((id, *token, self.inner().offered(*token)?));
        }
        let mut inner = self.inner();
        let mut workspace = self.open(&inner)?;
        let results = checked.into_iter().map(|(id, token, found)| Loaded {
            token,
            error: workspace
                .accept(&found, id)
                .err()
                .map(|error| Failure::from(error).message),
        });
        let results = results.collect();
        self.watch(&mut inner)?;
        Ok(results)
    }

    /// Saves an encrypted backup where the user chose in a system dialog.
    pub fn export_backup(&self, target: &Path) -> Result<()> {
        Ok(self.open(&self.inner())?.export(target)?)
    }

    /// Erases what must not outlive the application.
    pub fn close(&self) {
        self.copied.clear();
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Opens the vault for something that the user asked for, which renews the session.
    fn open(&self, inner: &Inner) -> Result<Workspace> {
        let workspace = inner.kryv.open()?;
        self.auto_lock.start(inner.kryv.session_length());
        Ok(workspace)
    }

    /// Opens the vault to refresh what is shown, which does not renew the session.
    fn peek(&self, inner: &Inner) -> Result<Workspace> {
        Ok(inner.kryv.peek()?.0)
    }

    fn expire(&self) -> Option<Duration> {
        let mut inner = self.inner();
        if let Ok((_, remaining)) = inner.kryv.peek() {
            return Some(remaining.max(Duration::from_millis(10)));
        }
        // Reading an expired session erases it, but not one that cannot be read at all.
        let _ = inner.kryv.lock();
        self.forget(&mut inner);
        drop(inner);
        (self.notify)(Event::Locked);
        None
    }

    fn forget(&self, inner: &mut Inner) {
        self.forget_vault(inner);
        self.abandon(inner);
    }

    fn forget_vault(&self, inner: &mut Inner) {
        self.auto_lock.stop();
        self.auto_sync.stop();
        self.copied.clear();
        inner.reviews.clear();
        inner.folders.clear();
        inner.edit = None;
        inner.recovery = None;
        inner.watcher = None;
    }

    fn watch(&self, inner: &mut Inner) -> Result<()> {
        let folders = self.peek(inner)?.watched_folders()?;
        let this = Weak::clone(&self.this);
        let mut watcher = Watcher::new(move || {
            if let Some(app) = this.upgrade() {
                app.folders_changed();
            }
        })
        .map_err(Error::from)?;
        for folder in folders {
            // One that cannot be watched, such as a network drive, must not affect the rest.
            let _ = watcher.add(&folder);
        }
        inner.watcher = Some(watcher);
        Ok(())
    }

    fn folders_changed(&self) {
        let mut inner = self.inner();
        let Ok(suggestions) = self.peek(&inner).and_then(|mut it| Ok(it.suggestions()?)) else {
            return;
        };
        let certain = inner.certain(&suggestions);
        let mut names = Vec::new();
        for (suggestion, _, found) in certain {
            if inner.announced.insert(found.folder.clone()) {
                names.push(display_text(&suggestion.project.data.name));
            }
        }
        drop(inner);
        (self.notify)(Event::Changed);
        if !names.is_empty() {
            (self.notify)(Event::Detected(names));
        }
    }
}

impl Inner {
    fn offer(&mut self, found: Found) -> u32 {
        let known = self.folders.iter().find(|(_, known)| **known == found);
        if let Some((token, _)) = known {
            return *token;
        }
        let token = self.next_token;
        self.next_token += 1;
        self.folders.insert(token, found);
        token
    }

    fn offered(&self, token: u32) -> Result<Found> {
        let found = self.folders.get(&token).cloned();
        found.ok_or_else(|| Failure {
            kind: Kind::NotFound,
            ..Failure::invalid("folder")
        })
    }

    fn folder_view(&mut self, kind: Signal, found: &Found) -> FolderView {
        FolderView {
            token: self.offer(found.clone()),
            folder: display_text(&found.folder.display().to_string()),
            remote: found.signals.remote.as_deref().map(display_text),
            signal: signal(kind),
        }
    }

    /// Leaves out the projects with several folders and the folders with several projects.
    fn certain<'a>(
        &self,
        suggestions: &'a [Suggestion],
    ) -> Vec<(&'a Suggestion, &'a Signal, &'a Found)> {
        let single = suggestions.iter().filter_map(|suggestion| {
            let [(signal, found)] = suggestion.folders.as_slice() else {
                return None;
            };
            let is_certain = matches!(found.matched, Match::Candidate(..));
            let is_dismissed = self.dismissed.contains(&found.folder);
            (is_certain && !is_dismissed).then_some((suggestion, signal, found))
        });
        single.collect()
    }
}

fn check_description(text: &str) -> Result<()> {
    if text.len() > MAX_DESCRIPTION {
        return Err(Failure::invalid("description"));
    }
    Ok(())
}

fn parse_recovery(text: &SecretString) -> Result<RecoveryKey> {
    // A typo is a wrong credential like any other.
    RecoveryKey::parse(text.expose_secret())
        .map_err(|_| Error::Vault(VaultError::InvalidCredentials).into())
}

fn clipboard_error(_: arboard::Error) -> Failure {
    Failure {
        kind: Kind::Other,
        message: "the clipboard is in use by another program".to_owned(),
        details: Vec::new(),
    }
}
