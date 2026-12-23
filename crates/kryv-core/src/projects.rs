use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use kryv_project::{
    Match, Signal, Signals, exists, id_file, identify, inspect, inspect_all, is_project, read_id,
    scan, write_id,
};
use kryv_vault::{Delivery, Project, ProjectData, ProjectId};

use crate::{Error, Result, Workspace};

/// Projects that an unlinked folder could belong to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Candidates {
    /// What they have in common with the folder.
    pub signal: Option<Signal>,
    /// Their names.
    pub names: Vec<String>,
}

impl From<&Match> for Candidates {
    fn from(matched: &Match) -> Self {
        let (signal, projects) = match matched {
            Match::Candidate(signal, project) => (*signal, std::slice::from_ref(project)),
            Match::Ambiguous(signal, projects) => (*signal, projects.as_slice()),
            Match::Known(_) | Match::Unknown => return Self::default(),
        };
        let names = projects.iter().map(|project| project.data.name.clone());
        Self {
            signal: Some(signal),
            names: names.collect(),
        }
    }
}

/// A project folder and what is known about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Absolute path of the folder.
    pub folder: PathBuf,
    /// What the folder says about itself.
    pub signals: Signals,
    /// The project it belongs to.
    pub matched: Match,
}

impl Workspace {
    /// Looks at a folder without changing anything.
    pub fn detect(&mut self, folder: &Path) -> Result<Found> {
        let folder = absolute(folder)?;
        if !fs::metadata(&folder)?.is_dir() {
            return Err(Error::NotAProject(folder));
        }
        let signals = inspect(&folder)?;
        let matched = identify(&mut self.vault, &signals)?;
        Ok(Found {
            folder,
            signals,
            matched,
        })
    }

    /// Returns the linked project that contains a folder, and the folder of that project. Only
    /// the project id counts: a matching remote is not proof, because anyone can claim it, and
    /// secrets must not be handed to a folder the user has not linked.
    pub fn project_at(&mut self, folder: &Path) -> Result<(PathBuf, Project)> {
        let start = absolute(folder)?;
        let mut nearest = None;
        for folder in start.ancestors() {
            if let Some(id) = read_id(folder)?
                && let Some(project) = self.known(id)?
            {
                self.remember_location(folder, &project)?;
                return Ok((folder.to_owned(), project));
            }
            if nearest.is_none() && is_project(folder) {
                nearest = Some(folder.to_owned());
            }
            // A repository cloned inside a linked folder is not part of it, and must not get its
            // secrets.
            if exists(&folder.join(".git")) {
                break;
            }
        }
        let folder = nearest.ok_or(Error::NotAProject(start))?;
        let candidates = Candidates::from(&self.detect(&folder)?.matched);
        Err(Error::NotLinked(folder, candidates))
    }

    /// Adds a folder as a new project, unless it is linked to one or looks like one.
    pub fn add_project(&mut self, found: &Found, name: Option<&str>) -> Result<Project> {
        match &found.matched {
            Match::Unknown => self.create_project(found, name),
            Match::Known(project) => {
                // Fails with a better explanation if the folder is a copy.
                self.remember_location(&found.folder, project)?;
                let name = project.data.name.clone();
                Err(Error::AlreadyLinked(found.folder.clone(), name))
            }
            matched => {
                let candidates = Candidates::from(matched);
                Err(Error::LooksKnown(found.folder.clone(), candidates))
            }
        }
    }

    /// Adds a folder as a new project, whatever it looks like. With no name, it takes the name of the folder.
    pub fn create_project(&mut self, found: &Found, name: Option<&str>) -> Result<Project> {
        let folder_name = found.folder.file_name().and_then(|name| name.to_str());
        let name = name.or(folder_name).unwrap_or("project");
        let data = ProjectData {
            name: name.to_owned(),
            remote: found.signals.remote.clone(),
            root_commit: found.signals.root_commit.clone(),
            notes: None,
            delivery: Delivery::default(),
        };
        let path = path_text(&found.folder)?;
        let device = self.device;
        self.vault.atomically(|vault| {
            let project = vault.projects().create(data)?;
            vault.locations().set(project.id, device, path)?;
            // Last, so that a folder that cannot be written leaves no project behind.
            write_id(&found.folder, project.id)?;
            Ok(project)
        })
    }

    /// Links a folder to an existing project, replacing any previous link of the folder.
    pub fn link_project(&mut self, found: &Found, id: ProjectId) -> Result<Project> {
        let path = path_text(&found.folder)?;
        let device = self.device;
        self.vault.atomically(|vault| {
            let project = vault.projects().get(id)?;
            vault.locations().set(id, device, path)?;
            let project = learn_signals(vault, project, &found.signals)?;
            write_id(&found.folder, id)?;
            Ok(project)
        })
    }

    /// Stores the remote and first commit of a linked folder if they changed, for example after
    /// `git remote add`.
    pub fn refresh_project(&mut self, folder: &Path, project: Project) -> Result<Project> {
        let signals = inspect(folder)?;
        Ok(learn_signals(&mut self.vault, project, &signals)?)
    }

    /// Returns every project with its folder on this device.
    pub fn list_projects(&mut self) -> Result<Vec<(Project, Option<PathBuf>)>> {
        let projects = self.vault.projects().list()?;
        let locations = self.vault.locations().list(self.device)?;
        let folder = |id| {
            let location = locations.iter().find(|location| location.project_id == id);
            location.map(|location| PathBuf::from(&location.path))
        };
        Ok(projects
            .into_iter()
            .map(|project| {
                let folder = folder(project.id);
                (project, folder)
            })
            .collect())
    }

    /// Returns the deleted projects.
    pub fn list_deleted_projects(&mut self) -> Result<Vec<Project>> {
        Ok(self.vault.projects().list_deleted()?)
    }

    /// Finds a project by name, ignoring case, or by the start of its id.
    pub fn find_project(&mut self, query: &str) -> Result<Project> {
        let projects = self.vault.projects().list()?;
        pick(query, projects)
    }

    /// Deletes a project from the vault. Its folder is not touched.
    pub fn remove_project(&mut self, project: &Project) -> Result<()> {
        Ok(self.vault.projects().delete(project.id, project.rev)?)
    }

    /// Undoes the deletion of a project, found by name or id. Also returns the variables whose last
    /// value is not in this computer, because a server had forgotten it.
    pub fn restore_project(&mut self, query: &str) -> Result<(Project, Vec<String>)> {
        let deleted = self.vault.projects().list_deleted()?;
        let project = pick(query, deleted)?;
        Ok(self.vault.projects().restore(project.id, project.rev)?)
    }

    /// Watches a root folder, searching `depth` levels below it.
    pub fn add_root(&mut self, folder: &Path, depth: u32) -> Result<()> {
        let folder = absolute(folder)?;
        if !fs::metadata(&folder)?.is_dir() {
            return Err(Error::NotAProject(folder));
        }
        self.vault.scan_roots().set(path_text(&folder)?, depth)?;
        Ok(())
    }

    /// Searches the watched folders, updates the location of the linked projects that moved and
    /// returns every project found. Watched folders that no longer exist are skipped.
    pub fn scan_roots(&mut self) -> Result<Vec<Found>> {
        let folders = self.root_folders()?;
        self.identify_all(folders)
    }

    /// Like [`scan_roots`](Self::scan_roots), but returns only the folders that do not carry the
    /// id of a project. None of the others needs git, which takes most of the time.
    pub(crate) fn scan_unlinked(&mut self) -> Result<Vec<PathBuf>> {
        let mut unlinked = Vec::new();
        for folder in self.root_folders()? {
            let known = match read_id(&folder)? {
                Some(id) => self.known(id)?,
                None => None,
            };
            match known {
                Some(project) => self.follow(&folder, &project)?,
                None => unlinked.push(folder),
            }
        }
        Ok(unlinked)
    }

    pub(crate) fn identify_all(&mut self, folders: Vec<PathBuf>) -> Result<Vec<Found>> {
        let signals = inspect_all(&folders);
        let mut results = Vec::with_capacity(folders.len());
        for (folder, signals) in folders.into_iter().zip(signals) {
            let signals = signals?;
            let matched = identify(&mut self.vault, &signals)?;
            if let Match::Known(project) = &matched {
                self.follow(&folder, project)?;
            }
            results.push(Found {
                folder,
                signals,
                matched,
            });
        }
        Ok(results)
    }

    /// Returns every project folder below the watched ones, once each.
    fn root_folders(&mut self) -> Result<Vec<PathBuf>> {
        let mut seen = HashSet::new();
        let mut folders = Vec::new();
        for root in self.vault.scan_roots().list()? {
            let path = Path::new(&root.path);
            if path.is_dir() {
                let found = scan(path, root.depth)?.into_iter();
                folders.extend(found.filter(|folder| seen.insert(folder.clone())));
            }
        }
        Ok(folders)
    }

    /// Updates the location of a project found in a scan.
    fn follow(&mut self, folder: &Path, project: &Project) -> Result<()> {
        match self.remember_location(folder, project) {
            // Reported when the user works in one of them.
            Err(Error::CopiedFolder(..)) => Ok(()),
            result => result,
        }
    }

    fn known(&mut self, id: ProjectId) -> Result<Option<Project>> {
        match self.vault.projects().get(id) {
            Ok(project) => Ok(Some(project)),
            Err(kryv_vault::Error::NotFound) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Updates the location of a project that was moved or renamed.
    fn remember_location(&mut self, folder: &Path, project: &Project) -> Result<()> {
        let stored = self.vault.locations().get(project.id, self.device)?;
        if let Some(location) = stored {
            let previous = Path::new(&location.path);
            if same_path(previous, folder) {
                return Ok(());
            }
            if read_id(previous).ok().flatten() == Some(project.id) {
                // Worktrees of one repository share the id file; copies have one each.
                let shared = same_path(&id_file(previous)?, &id_file(folder)?);
                return if shared {
                    Ok(())
                } else {
                    Err(Error::CopiedFolder(previous.to_owned(), folder.to_owned()))
                };
            }
        }
        let path = path_text(folder)?;
        self.vault.locations().set(project.id, self.device, path)?;
        Ok(())
    }
}

fn learn_signals(
    vault: &mut kryv_vault::Vault,
    project: Project,
    signals: &Signals,
) -> kryv_vault::Result<Project> {
    let mut data = project.data.clone();
    if signals.remote.is_some() {
        data.remote.clone_from(&signals.remote);
    }
    if signals.root_commit.is_some() {
        data.root_commit.clone_from(&signals.root_commit);
    }
    if data == project.data {
        return Ok(project);
    }
    vault.projects().update(project.id, project.rev, data)
}

fn pick(query: &str, projects: Vec<Project>) -> Result<Project> {
    let by_name = |project: &&Project| project.data.name.to_lowercase() == query.to_lowercase();
    let by_id = |project: &&Project| {
        query.len() >= 4 && project.id.to_string().starts_with(&query.to_lowercase())
    };
    let mut found: Vec<&Project> = projects.iter().filter(by_name).collect();
    if found.is_empty() {
        found = projects.iter().filter(by_id).collect();
    }
    match found.as_slice() {
        [] => Err(Error::ProjectNotFound(query.to_owned())),
        [project] => Ok((*project).clone()),
        several => {
            let ids = several.iter().map(|project| project.id.to_string());
            Err(Error::AmbiguousProject(query.to_owned(), ids.collect()))
        }
    }
}

fn path_text(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| Error::NotUnicode(path.to_owned()))
}

fn absolute(path: &Path) -> Result<PathBuf> {
    Ok(std::path::absolute(path)?)
}

fn same_path(a: &Path, b: &Path) -> bool {
    a == b || matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}
