use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use kryv_inject::{
    Digest, Document, Duplicate, Format, Guard, descriptions, digest, discover, format, guard,
    parse, read_example, read_file, write_new, write_private,
};
use kryv_project::{git, is_in_repository};
use kryv_vault::{EnvFile, EnvFileData, ProjectId, Variable, VariableData, VariableId, Vault};
use secrecy::{ExposeSecret, SecretString};

use crate::{Error, Result, Workspace};

/// Files that [`Workspace::variables`] reads when none is named, from lowest to highest priority.
pub(crate) const DEFAULT_FILES: [&str; 2] = [".env", ".env.local"];

/// A file whose values on disk and in the vault differ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drift {
    /// Path relative to the project.
    pub file: String,
    /// Keys with different values, or present on one side only. Empty if the file on disk is not
    /// valid dotenv.
    pub keys: Vec<String>,
}

/// How an env file on disk compares with the vault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileState {
    /// Both have the same values.
    Same,
    /// The vault does not have it.
    OnlyOnDisk,
    /// The project folder does not have it.
    OnlyInVault,
    /// The file was edited since Kryv last saw it. Lists the keys that differ.
    DiskChanged(Vec<String>),
    /// The file is as Kryv left it, but the vault changed. Lists the keys that differ.
    VaultChanged(Vec<String>),
}

/// What storing one file would change in the vault.
pub struct FilePlan {
    /// Path relative to the project.
    pub file: String,
    /// The vault does not have this file yet.
    pub is_new: bool,
    /// Keys that the vault does not have.
    pub added: Vec<String>,
    /// Keys with another value.
    pub changed: Vec<String>,
    /// Keys that are no longer in the file.
    pub removed: Vec<String>,
    /// Keys that get a description from the example file.
    pub described: Vec<String>,
    /// Comments, order or quotes changed.
    pub layout_changed: bool,
    /// Keys assigned more than once. The last assignment is the one stored.
    pub duplicates: Vec<Duplicate>,
    /// Git tracks the file, so its values are in the repository.
    pub tracked: bool,
    stored: Option<Stored>,
    document: Document,
    descriptions: BTreeMap<String, String>,
    digest: Digest,
}

impl FilePlan {
    /// Whether the vault already matches the file.
    pub fn is_unchanged(&self) -> bool {
        !self.is_new
            && !self.layout_changed
            && self.added.is_empty()
            && self.changed.is_empty()
            && self.removed.is_empty()
            && self.described.is_empty()
    }
}

/// Leaves out the comments and the digest, which can give values away.
impl fmt::Debug for FilePlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FilePlan")
            .field("file", &self.file)
            .field("added", &self.added)
            .field("changed", &self.changed)
            .field("removed", &self.removed)
            .finish_non_exhaustive()
    }
}

/// Changes that a push would make, for the user to review.
#[derive(Debug)]
pub struct PushPlan {
    /// One entry per file.
    pub files: Vec<FilePlan>,
    project: ProjectId,
}

/// A file written by a pull.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pulled {
    /// Path relative to the project.
    pub file: String,
    /// What was needed to keep it out of git.
    pub guard: Guard,
}

/// Result of a pull.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullReport {
    /// Files written.
    pub written: Vec<Pulled>,
    /// Files that already had the right values.
    pub unchanged: Vec<String>,
}

/// An env file as it is in the vault.
pub(crate) struct Stored {
    pub(crate) file: EnvFile,
    pub(crate) variables: Vec<Variable>,
    /// Digest of the file when it was last read or written on this device.
    last_seen: Option<Digest>,
}

impl Stored {
    fn values(&self) -> BTreeMap<&str, &SecretString> {
        let variables = self.variables.iter();
        variables
            .map(|variable| (variable.data.key.as_str(), &variable.data.value))
            .collect()
    }

    pub(crate) fn render(&self) -> Result<SecretString> {
        let layout = self.file.data.layout.as_ref();
        let layout = layout.map(|layout| layout.as_str()).unwrap_or_default();
        let mut document = parse(layout).unwrap_or_default();
        let values = self.values();
        document.retain(|key| values.contains_key(key));
        for variable in &self.variables {
            let data = &variable.data;
            document.set(&data.key, &data.value, data.description.as_deref())?;
        }
        Ok(document.render())
    }

    /// Whether both were read from the same state of the vault.
    fn is_same_revision(&self, other: &Self) -> bool {
        let revisions = |stored: &Self| -> Vec<_> {
            let variables = stored.variables.iter();
            variables
                .map(|variable| (variable.id, variable.rev))
                .collect()
        };
        self.file.id == other.file.id
            && self.file.rev == other.file.rev
            && revisions(self) == revisions(other)
    }
}

impl Workspace {
    /// Compares every env file of a project with the vault.
    pub fn status(
        &mut self,
        folder: &Path,
        project: ProjectId,
    ) -> Result<Vec<(String, FileState)>> {
        let mut states = Vec::new();
        let stored = self.stored_files(project)?;
        for found in discover(folder)? {
            if !stored
                .iter()
                .any(|file| same_name(&file.file.data.path, &found))
            {
                states.push((found, FileState::OnlyOnDisk));
            }
        }
        for stored in stored {
            let file = stored.file.data.path.clone();
            let text = read_file(folder, &file).map_err(in_file(&file))?;
            let state = match text {
                None => FileState::OnlyInVault,
                Some(text) => match differences(&stored, &text) {
                    None => FileState::Same,
                    Some(keys) if stored.last_seen == Some(digest(&text)) => {
                        FileState::VaultChanged(keys)
                    }
                    Some(keys) => FileState::DiskChanged(keys),
                },
            };
            states.push((file, state));
        }
        states.sort_by(|(a, _), (b, _)| a.cmp(b));
        Ok(states)
    }

    /// Works out what storing the files of a project would change, without changing anything.
    /// With no names, takes every env file in the folder.
    ///
    /// When a key is assigned more than once the last assignment wins, as in every common dotenv
    /// loader; with `strict` it is an error instead. Fails if the vault has changes that the
    /// files never received, unless `force` is set.
    pub fn plan_push(
        &mut self,
        folder: &Path,
        project: ProjectId,
        names: &[String],
        strict: bool,
        force: bool,
    ) -> Result<PushPlan> {
        let mut names: Vec<String> = names.iter().map(|name| normalize(name)).collect();
        if names.is_empty() {
            names = discover(folder)?;
        }
        if names.is_empty() {
            return Err(Error::FileNotOnDisk("env file".to_owned()));
        }
        names.sort();
        names.dedup_by(|a, b| same_name(a, b));

        let mut stored = self.stored_files(project)?;
        let mut files = Vec::new();
        let mut conflicts = Vec::new();
        for name in names {
            let text = read_file(folder, &name)
                .map_err(in_file(&name))?
                .ok_or_else(|| Error::FileNotOnDisk(format!("`{name}`")))?;
            let known = stored
                .iter()
                .position(|stored| same_name(&stored.file.data.path, &name))
                .map(|at| stored.swap_remove(at));
            let plan = plan_file(folder, name, &text, known)?;
            if strict && !plan.duplicates.is_empty() {
                return Err(Error::DuplicateKeys(plan.file, plan.duplicates));
            }
            let is_stale = plan
                .stored
                .as_ref()
                .is_some_and(|stored| stored.last_seen == Some(plan.digest));
            let keys: Vec<String> = [&plan.added, &plan.changed, &plan.removed]
                .into_iter()
                .flatten()
                .cloned()
                .collect();
            if is_stale && !keys.is_empty() {
                conflicts.push(Drift {
                    file: plan.file.clone(),
                    keys,
                });
            }
            files.push(plan);
        }
        if !conflicts.is_empty() && !force {
            return Err(Error::VaultChanged(conflicts));
        }
        Ok(PushPlan { files, project })
    }

    /// Stores the planned changes, all or none. Fails if the vault changed since the plan was
    /// made, because the user did not review the result.
    pub fn push(&mut self, plan: &PushPlan) -> Result<()> {
        let device = self.device;
        self.vault.atomically(|vault| {
            let current = stored_files(vault, plan.project, device)?;
            for file in &plan.files {
                let current = current
                    .iter()
                    .find(|stored| same_name(&stored.file.data.path, &file.file));
                let is_current = match (&file.stored, current) {
                    (None, None) => true,
                    (Some(planned), Some(current)) => planned.is_same_revision(current),
                    _ => false,
                };
                if !is_current {
                    return Err(Error::ChangedMeanwhile);
                }
                let id = store_file(vault, plan.project, file)?;
                vault.file_states().set(id, device, &file.digest)?;
            }
            Ok(())
        })
    }

    /// Writes the files of a project from the vault. With no names, writes all of them.
    ///
    /// Nothing is written if git tracks one of the files, or if one was edited since Kryv last
    /// saw it and `force` is not set.
    pub fn pull(
        &mut self,
        folder: &Path,
        project: ProjectId,
        names: &[String],
        force: bool,
    ) -> Result<PullReport> {
        let files = self.select(project, names)?;
        let mut report = PullReport::default();
        let mut pending = Vec::new();
        let mut drifted = Vec::new();
        for stored in files {
            let file = stored.file.data.path.clone();
            let on_disk = read_file(folder, &file).map_err(in_file(&file))?;
            if let Some(text) = on_disk {
                let seen = digest(&text);
                match differences(&stored, &text) {
                    None => {
                        if stored.last_seen != Some(seen) {
                            let mut states = self.vault.file_states();
                            states.set(stored.file.id, self.device, &seen)?;
                        }
                        report.unchanged.push(file);
                        continue;
                    }
                    Some(keys) if stored.last_seen != Some(seen) => {
                        drifted.push(Drift {
                            file: file.clone(),
                            keys,
                        });
                    }
                    Some(_) => {}
                }
            }
            let text = stored.render().map_err(|error| match error {
                Error::Inject(error) => Error::File(file.clone(), error),
                error => error,
            })?;
            pending.push((stored.file.id, file, text));
        }
        if !drifted.is_empty() && !force {
            return Err(Error::DiskChanged(drifted));
        }

        let mut guarded = Vec::new();
        for (id, file, text) in pending {
            match guard(folder, &file).map_err(in_file(&file))? {
                Guard::Tracked => return Err(Error::TrackedByGit(file)),
                guard => guarded.push((id, text, Pulled { file, guard })),
            }
        }
        for (id, text, pulled) in guarded {
            let written =
                write_private(folder, &pulled.file, &text).map_err(in_file(&pulled.file))?;
            self.vault.file_states().set(id, self.device, &written)?;
            report.written.push(pulled);
        }
        Ok(report)
    }

    /// Returns the variables of a project for a process, read from the vault and not from disk.
    /// Later files override earlier ones. With no names, uses `.env` and then `.env.local`.
    pub fn variables(
        &mut self,
        project: ProjectId,
        names: &[String],
    ) -> Result<Vec<(String, SecretString)>> {
        let variables = self.merged(project, names)?.into_iter();
        Ok(variables
            .map(|(key, variable)| (key, variable.data.value))
            .collect())
    }

    /// Writes the variables of a project to a new file that only the user can open, in a format for
    /// other programs. The values are not encrypted there. Fails if git could commit the file.
    pub fn export_variables(
        &mut self,
        project: ProjectId,
        names: &[String],
        to: Format,
        path: &Path,
    ) -> Result<()> {
        let text = format(&self.variables(project, names)?, to)?;
        let path = std::path::absolute(path)?;
        check_ignored(&path)?;
        Ok(write_new(&path, &text)?)
    }

    /// Like [`variables`](Self::variables), with everything about each one.
    pub(crate) fn merged(
        &mut self,
        project: ProjectId,
        names: &[String],
    ) -> Result<BTreeMap<String, Variable>> {
        let files = if names.is_empty() {
            let mut stored = self.stored_files(project)?;
            let found: Vec<Stored> = DEFAULT_FILES
                .iter()
                .filter_map(|name| {
                    let at = stored
                        .iter()
                        .position(|stored| same_name(&stored.file.data.path, name))?;
                    Some(stored.swap_remove(at))
                })
                .collect();
            if found.is_empty() {
                return Err(Error::FileNotInVault(DEFAULT_FILES[0].to_owned()));
            }
            found
        } else {
            self.select(project, names)?
        };
        let mut variables = BTreeMap::new();
        for variable in files.into_iter().flat_map(|stored| stored.variables) {
            variables.insert(variable.data.key.clone(), variable);
        }
        Ok(variables)
    }

    /// Returns the named files in the given order, or all of them.
    fn select(&mut self, project: ProjectId, names: &[String]) -> Result<Vec<Stored>> {
        let mut stored = self.stored_files(project)?;
        if names.is_empty() {
            return Ok(stored);
        }
        let mut names: Vec<String> = names.iter().map(|name| normalize(name)).collect();
        names.dedup_by(|a, b| same_name(a, b));
        names
            .into_iter()
            .map(|name| {
                let at = stored
                    .iter()
                    .position(|stored| same_name(&stored.file.data.path, &name));
                at.map(|at| stored.swap_remove(at))
                    .ok_or(Error::FileNotInVault(name))
            })
            .collect()
    }

    pub(crate) fn stored_files(&mut self, project: ProjectId) -> Result<Vec<Stored>> {
        stored_files(&mut self.vault, project, self.device)
    }
}

pub(crate) fn stored_files(
    vault: &mut Vault,
    project: ProjectId,
    device: kryv_vault::DeviceId,
) -> Result<Vec<Stored>> {
    let files = vault.env_files().list(project)?;
    files
        .into_iter()
        .map(|file| {
            Ok(Stored {
                variables: vault.variables().list(file.id)?,
                last_seen: vault.file_states().get(file.id, device)?,
                file,
            })
        })
        .collect()
}

fn plan_file(
    folder: &Path,
    file: String,
    text: &SecretString,
    stored: Option<Stored>,
) -> Result<FilePlan> {
    let mut document =
        parse(text.expose_secret()).map_err(|error| Error::File(file.clone(), error.into()))?;
    let duplicates = document.duplicates();
    document.keep_last();

    let mut plan = FilePlan {
        is_new: stored.is_none(),
        added: Vec::new(),
        changed: Vec::new(),
        removed: Vec::new(),
        described: Vec::new(),
        layout_changed: false,
        duplicates,
        tracked: git::is_tracked(folder, Path::new(&file)).unwrap_or(false),
        descriptions: read_example(folder, &file)
            .map(|example| descriptions(&example))
            .unwrap_or_default(),
        digest: digest(text),
        file,
        stored,
        document,
    };
    let Some(stored) = &plan.stored else {
        let keys = plan.document.entries().map(|entry| entry.key().to_owned());
        plan.added = keys.collect();
        return Ok(plan);
    };
    let known = stored.values();
    for entry in plan.document.entries() {
        match known.get(entry.key()) {
            None => plan.added.push(entry.key().to_owned()),
            Some(value) if value.expose_secret() != entry.value().expose_secret() => {
                plan.changed.push(entry.key().to_owned());
            }
            Some(_) => {}
        }
    }
    for variable in &stored.variables {
        let data = &variable.data;
        if plan.document.get(&data.key).is_none() {
            plan.removed.push(data.key.clone());
        } else if data.description.is_none() && plan.descriptions.contains_key(&data.key) {
            plan.described.push(data.key.clone());
        }
    }
    plan.layout_changed = stored.file.data.layout.as_ref() != Some(&plan.document.layout());
    Ok(plan)
}

fn store_file(
    vault: &mut Vault,
    project: ProjectId,
    plan: &FilePlan,
) -> Result<kryv_vault::EnvFileId> {
    let layout = Some(plan.document.layout());
    let id = match &plan.stored {
        None => {
            let data = EnvFileData {
                path: plan.file.clone(),
                environment: environment(&plan.file),
                layout,
            };
            vault.env_files().create(project, data)?.id
        }
        Some(stored) => {
            if plan.layout_changed {
                let data = EnvFileData {
                    layout,
                    ..stored.file.data.clone()
                };
                let mut files = vault.env_files();
                files.update(stored.file.id, stored.file.rev, data)?;
            }
            stored.file.id
        }
    };
    let known = plan.stored.iter().flat_map(|stored| &stored.variables);
    let known: BTreeMap<&str, &Variable> = known
        .map(|variable| (variable.data.key.as_str(), variable))
        .collect();
    let mut variables = vault.variables();
    for entry in plan.document.entries() {
        let from_example = plan.descriptions.get(entry.key()).cloned();
        match known.get(entry.key()) {
            None => {
                let data = VariableData {
                    key: entry.key().to_owned(),
                    value: entry.value().clone(),
                    description: from_example,
                    is_secret: true,
                };
                variables.create(id, data)?;
            }
            Some(variable) => {
                let key = &variable.data.key;
                if plan.changed.contains(key) || plan.described.contains(key) {
                    let data = VariableData {
                        value: entry.value().clone(),
                        description: variable.data.description.clone().or(from_example),
                        ..variable.data.clone()
                    };
                    variables.update(variable.id, variable.rev, data)?;
                }
            }
        }
    }
    for key in &plan.removed {
        if let Some(variable) = known.get(key.as_str()) {
            variables.delete(variable.id, variable.rev)?;
        }
    }
    Ok(id)
}

/// Returns the keys that differ between the vault and a file, or `None` if there are none.
fn differences(stored: &Stored, text: &SecretString) -> Option<Vec<String>> {
    let Ok(document) = parse(text.expose_secret()) else {
        return Some(Vec::new());
    };
    let known = stored.values();
    let on_disk: BTreeMap<&str, &SecretString> = document
        .entries()
        .map(|entry| (entry.key(), entry.value()))
        .collect();
    let keys: BTreeSet<&str> = known.keys().chain(on_disk.keys()).copied().collect();
    let keys: Vec<String> = keys
        .into_iter()
        .filter(|key| {
            let known = known.get(key).map(|value| value.expose_secret());
            known != on_disk.get(key).map(|value| value.expose_secret())
        })
        .map(str::to_owned)
        .collect();
    (!keys.is_empty()).then_some(keys)
}

/// Identifies the exact changes that the user reviewed, without holding any value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review(Vec<ReviewedFile>);

#[derive(Debug, Clone, PartialEq, Eq)]
struct ReviewedFile {
    name: String,
    digest: Digest,
    revisions: Vec<(VariableId, u32)>,
}

impl PushPlan {
    /// Two plans with the same review store the same changes over the same data.
    pub fn review(&self) -> Review {
        let files = self.files.iter().map(|plan| {
            let stored = plan.stored.iter().flat_map(|stored| &stored.variables);
            let revisions = stored.map(|variable| (variable.id, variable.rev));
            ReviewedFile {
                name: plan.file.clone(),
                digest: plan.digest,
                revisions: revisions.collect(),
            }
        });
        Review(files.collect())
    }
}

/// Fails if git could commit the file, which has or will have something secret.
pub(crate) fn check_ignored(path: &Path) -> Result<()> {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput).into());
    };
    if is_in_repository(folder)
        && (git::is_tracked(folder, Path::new(name))? || !git::is_ignored(folder, Path::new(name))?)
    {
        return Err(Error::NotIgnored(path.to_owned()));
    }
    Ok(())
}

/// Names the environment of a file after its suffix, as in `.env.production`.
fn environment(file: &str) -> String {
    let name = file.rsplit('/').next().unwrap_or(file);
    let suffix = name
        .get(..5)
        .filter(|start| start.eq_ignore_ascii_case(".env."));
    suffix.map_or("default", |_| &name[5..]).to_owned()
}

/// Accepts the spellings of a relative path that people type on Windows.
fn normalize(name: &str) -> String {
    let name = name.replace('\\', "/");
    name.strip_prefix("./").unwrap_or(&name).to_owned()
}

/// Windows and macOS ignore the case of file names, so two spellings are the same file.
pub(crate) fn same_name(a: &str, b: &str) -> bool {
    if cfg!(any(windows, target_os = "macos")) {
        a.to_lowercase() == b.to_lowercase()
    } else {
        a == b
    }
}

fn in_file(file: &str) -> impl Fn(kryv_inject::Error) -> Error + use<> {
    let file = file.to_owned();
    move |error| Error::File(file.clone(), error)
}
