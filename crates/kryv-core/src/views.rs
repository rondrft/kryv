use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use kryv_inject::read_example;
use kryv_project::{Match, Signal, Stack, inspect, read_id, stack};
use kryv_vault::{Delivery, EnvFileId, Project, ProjectData, ProjectId, VariableId};
use secrecy::SecretString;

use crate::sync::Stored;
use crate::{Error, FileState, Found, PullReport, Result, Workspace};

type States = Vec<(String, FileState)>;

/// The most useful thing to say about a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// It has no folder on this computer.
    NoFolder,
    /// Nothing is stored yet.
    Empty,
    /// These files differ from the vault.
    Different(Vec<String>),
    /// These files are in the vault and not in the folder.
    NotWritten(Vec<String>),
    /// These files are in the folder and not in the vault.
    NotStored(Vec<String>),
    /// The example file mentions variables that the project lacks.
    Missing(Vec<String>),
    /// Everything matches.
    UpToDate,
}

/// A project in the list. Holds names and never values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    /// The project.
    pub project: Project,
    /// Its folder on this computer, if it is still there.
    pub folder: Option<PathBuf>,
    /// Files in the vault.
    pub files: Vec<String>,
    /// Number of variables in all the files.
    pub variables: usize,
    /// How it compares with its folder.
    pub status: Status,
    /// Last change to its variables, in Unix milliseconds.
    pub changed_at: i64,
}

/// A variable without its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariableDetail {
    /// Stable id.
    pub id: VariableId,
    /// Revision, which an edit has to name.
    pub rev: u32,
    /// Name.
    pub key: String,
    /// What it is for.
    pub description: Option<String>,
}

/// An env file in the vault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDetail {
    /// Stable id.
    pub id: EnvFileId,
    /// Path relative to the project.
    pub name: String,
    /// How it compares with the file on disk. `None` if the project has no folder.
    pub state: Option<FileState>,
    /// Its variables.
    pub variables: Vec<VariableDetail>,
}

/// Everything about a project except its values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    /// What the list shows.
    pub summary: Summary,
    /// What it is built with.
    pub stack: Option<Stack>,
    /// What the folder has in common with the project, apart from its id.
    pub signal: Option<Signal>,
    /// Files in the vault.
    pub files: Vec<FileDetail>,
    /// Variable whose value changed last, and when, in Unix milliseconds.
    pub last_change: Option<(String, i64)>,
}

/// A project in the vault that could live in a folder found on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// The project.
    pub project: Project,
    /// Files it has in the vault.
    pub files: Vec<String>,
    /// Folders that match. With more than one, the user has to choose.
    pub folders: Vec<(Signal, Found)>,
}

impl Workspace {
    /// Describes every project.
    pub fn summaries(&mut self) -> Result<Vec<Summary>> {
        let projects = self.list_projects()?;
        projects
            .into_iter()
            .map(|(project, folder)| self.summarize(project, folder).map(|(summary, ..)| summary))
            .collect()
    }

    /// Describes a project.
    pub fn detail(&mut self, id: ProjectId) -> Result<Detail> {
        let project = self.project(id)?;
        let folder = self.location(id)?;
        let (summary, stored, mut states) = self.summarize(project, folder)?;
        let folder = summary.folder.as_deref();
        let signals = folder.map(inspect).transpose()?.unwrap_or_default();
        let data = &summary.project.data;
        let signal = if signals.remote.is_some() && signals.remote == data.remote {
            Some(Signal::Remote)
        } else if signals.root_commit.is_some() && signals.root_commit == data.root_commit {
            Some(Signal::RootCommit)
        } else {
            None
        };

        let mut last_change: Option<(String, i64)> = None;
        for variable in stored.iter().flat_map(|stored| &stored.variables) {
            // Only the first version of a variable has no history.
            if variable.rev == 1 {
                continue;
            }
            let history = self.vault.variables().history(variable.id)?;
            let changed_at = history.iter().map(|version| version.changed_at).max();
            if let Some(at) = changed_at
                && last_change.as_ref().is_none_or(|(_, last)| at > *last)
            {
                last_change = Some((variable.data.key.clone(), at));
            }
        }
        let files = stored.into_iter().map(|stored| {
            let name = stored.file.data.path;
            let state = states.iter().position(|(file, _)| *file == name);
            let variables = stored.variables.into_iter();
            FileDetail {
                id: stored.file.id,
                state: state.map(|at| states.swap_remove(at).1),
                variables: variables
                    .map(|variable| VariableDetail {
                        id: variable.id,
                        rev: variable.rev,
                        key: variable.data.key,
                        description: variable.data.description,
                    })
                    .collect(),
                name,
            }
        });
        Ok(Detail {
            files: files.collect(),
            stack: folder.and_then(stack),
            signal,
            last_change,
            summary,
        })
    }

    /// Returns a project and its folder, after checking that the folder still carries its id.
    pub fn folder_of(&mut self, id: ProjectId) -> Result<(PathBuf, Project)> {
        let project = self.project(id)?;
        match self.location(id)? {
            Some(folder) if read_id(&folder)? == Some(id) => Ok((folder, project)),
            _ => Err(Error::NoFolder(project.data.name)),
        }
    }

    /// Returns one value, for the user to see or copy.
    pub fn reveal(&mut self, id: VariableId) -> Result<SecretString> {
        Ok(self.vault.variables().get(id)?.data.value)
    }

    /// Chooses how the variables of a project are used.
    pub fn set_delivery(&mut self, id: ProjectId, delivery: Delivery) -> Result<()> {
        let project = self.project(id)?;
        if project.data.delivery != delivery {
            let data = ProjectData {
                delivery,
                ..project.data
            };
            self.vault.projects().update(id, project.rev, data)?;
        }
        Ok(())
    }

    /// Searches the watched folders for the projects that have variables in the vault and no
    /// folder on this computer.
    pub fn suggestions(&mut self) -> Result<Vec<Suggestion>> {
        let found = self.scan_roots()?;
        let mut suggestions = Vec::new();
        for summary in self.summaries()? {
            if summary.folder.is_some() || summary.files.is_empty() {
                continue;
            }
            let folders = found
                .iter()
                .filter_map(|found| {
                    let signal = matching_signal(&found.matched, summary.project.id)?;
                    Some((signal, found.clone()))
                })
                .collect();
            suggestions.push(Suggestion {
                project: summary.project,
                files: summary.files,
                folders,
            });
        }
        Ok(suggestions)
    }

    /// Links a folder that the user confirmed and writes its files. Fails if the folder is not
    /// what the user saw any more, or if it has nothing in common with the project.
    pub fn accept(&mut self, found: &Found, id: ProjectId) -> Result<PullReport> {
        if self.detect(&found.folder)? != *found {
            return Err(Error::ChangedMeanwhile);
        }
        if matching_signal(&found.matched, id).is_none() {
            return Err(Error::ProjectNotFound(id.to_string()));
        }
        let project = self.link_project(found, id)?;
        self.pull(&found.folder, project.id, &[], false)
    }

    /// Returns the folders to watch: the roots and the folders of the projects.
    pub fn watched_folders(&mut self) -> Result<Vec<PathBuf>> {
        let roots = self.vault.scan_roots().list()?;
        let roots = roots.into_iter().map(|root| PathBuf::from(root.path));
        let projects = self.list_projects()?;
        let projects = projects.into_iter().filter_map(|(_, folder)| folder);
        let mut folders: Vec<PathBuf> = Vec::new();
        for folder in roots.chain(projects) {
            let is_covered = folders.iter().any(|known| folder.starts_with(known));
            if !is_covered && folder.is_dir() {
                folders.push(folder);
            }
        }
        Ok(folders)
    }

    fn project(&mut self, id: ProjectId) -> Result<Project> {
        Ok(self.vault.projects().get(id)?)
    }

    fn location(&mut self, id: ProjectId) -> Result<Option<PathBuf>> {
        let location = self.vault.locations().get(id, self.device)?;
        Ok(location.map(|location| PathBuf::from(location.path)))
    }

    fn summarize(
        &mut self,
        project: Project,
        folder: Option<PathBuf>,
    ) -> Result<(Summary, Vec<Stored>, States)> {
        let stored = self.stored_files(project.id)?;
        let folder = folder.filter(|folder| read_id(folder).ok().flatten() == Some(project.id));
        let states = match &folder {
            Some(folder) => self.status(folder, project.id)?,
            None => Vec::new(),
        };
        let variables = stored.iter().flat_map(|stored| &stored.variables);
        let summary = Summary {
            status: status(folder.as_deref(), &stored, &states),
            files: stored
                .iter()
                .map(|stored| stored.file.data.path.clone())
                .collect(),
            variables: variables.clone().count(),
            changed_at: variables
                .map(|variable| variable.updated_at)
                .max()
                .unwrap_or(project.updated_at),
            project,
            folder,
        };
        Ok((summary, stored, states))
    }
}

fn matching_signal(matched: &Match, id: ProjectId) -> Option<Signal> {
    match matched {
        Match::Candidate(signal, project) => (project.id == id).then_some(*signal),
        Match::Ambiguous(signal, projects) => projects
            .iter()
            .any(|project| project.id == id)
            .then_some(*signal),
        Match::Known(_) | Match::Unknown => None,
    }
}

fn status(folder: Option<&Path>, stored: &[Stored], states: &[(String, FileState)]) -> Status {
    let Some(folder) = folder else {
        return Status::NoFolder;
    };
    let files = |wanted: fn(&FileState) -> bool| -> Option<Vec<String>> {
        let files = states.iter().filter(|(_, state)| wanted(state));
        let files: Vec<String> = files.map(|(file, _)| file.clone()).collect();
        (!files.is_empty()).then_some(files)
    };
    if let Some(files) = files(|state| {
        matches!(
            state,
            FileState::DiskChanged(_) | FileState::VaultChanged(_)
        )
    }) {
        return Status::Different(files);
    }
    if let Some(files) = files(|state| *state == FileState::OnlyInVault) {
        return Status::NotWritten(files);
    }
    if let Some(files) = files(|state| *state == FileState::OnlyOnDisk) {
        return Status::NotStored(files);
    }
    if stored.is_empty() {
        return Status::Empty;
    }
    let missing = missing_variables(folder, stored);
    if missing.is_empty() {
        Status::UpToDate
    } else {
        Status::Missing(missing)
    }
}

/// Returns the variables of the example files that no env file of the same folder has.
fn missing_variables(folder: &Path, stored: &[Stored]) -> Vec<String> {
    let parent = |path: &str| {
        path.rsplit_once('/')
            .map_or("", |(parent, _)| parent)
            .to_owned()
    };
    let folders: BTreeSet<String> = stored
        .iter()
        .map(|stored| parent(&stored.file.data.path))
        .collect();
    let mut missing = Vec::new();
    for subfolder in folders {
        let files = || {
            let files = stored.iter();
            files.filter(|stored| parent(&stored.file.data.path) == subfolder)
        };
        let Some(file) = files().next() else { continue };
        let Some(example) = read_example(folder, &file.file.data.path) else {
            continue;
        };
        let known: BTreeSet<&str> = files()
            .flat_map(|stored| &stored.variables)
            .map(|variable| variable.data.key.as_str())
            .collect();
        let keys = example.entries().map(|entry| entry.key());
        missing.extend(keys.filter(|key| !known.contains(key)).map(str::to_owned));
    }
    missing
}
