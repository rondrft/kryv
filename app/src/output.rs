//! What the interface receives. Only [`crate::App::reveal_value`] and
//! [`crate::App::create_vault`] return secrets, and they return a single one.

use kryv_core::{Delivery, Detail, FileState, PushPlan, Signal, Status, Strength, Summary};
use serde::Serialize;

use crate::input::Mode;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultState {
    pub exists: bool,
    pub unlocked: bool,
    /// Seconds until the vault locks itself.
    pub remaining: u64,
    /// Whether the window has a translucent background.
    pub glass: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StrengthView {
    pub score: u8,
    pub is_long: bool,
    pub is_enough: bool,
    pub hint: Option<String>,
}

impl From<Strength> for StrengthView {
    fn from(strength: Strength) -> Self {
        Self {
            score: strength.score,
            is_long: strength.is_long,
            is_enough: strength.is_enough,
            hint: strength.hint,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectView {
    pub id: String,
    pub name: String,
    pub remote: Option<String>,
    pub folder: Option<String>,
    pub files: Vec<String>,
    pub variables: usize,
    /// One of `noFolder`, `empty`, `different`, `notWritten`, `notStored`, `missing`, `upToDate`.
    pub status: &'static str,
    /// Files or keys that the status is about.
    pub affected: Vec<String>,
    pub changed_at: i64,
    pub delivery: Mode,
}

impl From<Summary> for ProjectView {
    fn from(summary: Summary) -> Self {
        let (status, affected) = match summary.status {
            Status::NoFolder => ("noFolder", Vec::new()),
            Status::Empty => ("empty", Vec::new()),
            Status::Different(files) => ("different", files),
            Status::NotWritten(files) => ("notWritten", files),
            Status::NotStored(files) => ("notStored", files),
            Status::Missing(keys) => ("missing", keys),
            Status::UpToDate => ("upToDate", Vec::new()),
        };
        let data = summary.project.data;
        Self {
            id: summary.project.id.to_string(),
            name: data.name,
            remote: data.remote,
            folder: summary.folder.map(|folder| folder.display().to_string()),
            files: summary.files,
            variables: summary.variables,
            status,
            affected,
            changed_at: summary.changed_at,
            delivery: match data.delivery {
                Delivery::Files => Mode::Files,
                Delivery::Run => Mode::Run,
            },
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetailView {
    pub project: ProjectView,
    pub stack: Option<&'static str>,
    pub setting: Option<&'static str>,
    pub run_command: String,
    pub signal: Option<&'static str>,
    pub files: Vec<FileView>,
    pub last_change: Option<LastChange>,
}

#[derive(Debug, Serialize)]
pub struct LastChange {
    pub key: String,
    pub at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileView {
    pub name: String,
    /// One of `same`, `onlyInVault`, `diskChanged`, `vaultChanged`, or nothing without a folder.
    pub state: Option<&'static str>,
    pub changed_keys: Vec<String>,
    pub variables: Vec<VariableView>,
}

#[derive(Debug, Serialize)]
pub struct VariableView {
    pub id: String,
    pub key: String,
    pub description: Option<String>,
}

impl From<Detail> for DetailView {
    fn from(detail: Detail) -> Self {
        let files = detail.files.into_iter().map(|file| {
            let (state, changed_keys) = match file.state {
                None => (None, Vec::new()),
                Some(FileState::Same) => (Some("same"), Vec::new()),
                Some(FileState::OnlyOnDisk | FileState::OnlyInVault) => {
                    (Some("onlyInVault"), Vec::new())
                }
                Some(FileState::DiskChanged(keys)) => (Some("diskChanged"), keys),
                Some(FileState::VaultChanged(keys)) => (Some("vaultChanged"), keys),
            };
            let variables = file.variables.into_iter().map(|variable| VariableView {
                id: variable.id.to_string(),
                key: variable.key,
                description: variable.description,
            });
            FileView {
                name: file.name,
                state,
                changed_keys,
                variables: variables.collect(),
            }
        });
        Self {
            files: files.collect(),
            stack: detail.stack.map(|stack| stack.label),
            setting: detail.stack.and_then(|stack| stack.setting),
            run_command: run_command(detail.stack.map(|stack| stack.start)),
            signal: detail.signal.map(signal),
            last_change: detail.last_change.map(|(key, at)| LastChange { key, at }),
            project: detail.summary.into(),
        }
    }
}

pub fn run_command(start: Option<&str>) -> String {
    format!("kryv run -- {}", start.unwrap_or("<command>"))
}

pub fn signal(signal: Signal) -> &'static str {
    match signal {
        Signal::Remote => "remote",
        Signal::RootCommit => "rootCommit",
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeView {
    pub file: String,
    pub is_new: bool,
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
    pub duplicates: Vec<String>,
    pub tracked: bool,
    pub unchanged: bool,
}

pub fn changes(plan: &PushPlan) -> Vec<ChangeView> {
    let files = plan.files.iter().map(|file| ChangeView {
        file: file.file.clone(),
        is_new: file.is_new,
        added: file.added.clone(),
        changed: file.changed.clone(),
        removed: file.removed.clone(),
        duplicates: file.duplicates.iter().map(|key| key.key.clone()).collect(),
        tracked: file.tracked,
        unchanged: file.is_unchanged(),
    });
    files.collect()
}

/// A folder that the user can choose by its token. The interface never sends paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderView {
    pub token: u32,
    pub folder: String,
    pub remote: Option<String>,
    pub signal: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DetectionView {
    pub project: String,
    pub name: String,
    pub files: Vec<String>,
    pub folder: FolderView,
}

#[derive(Debug, Serialize)]
pub struct MatchView {
    pub project: String,
    pub name: String,
    pub remote: Option<String>,
    /// Folder already linked.
    pub linked: Option<String>,
    /// Folders that match. The user has to choose if there are several.
    pub folders: Vec<FolderView>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Added {
    /// The folder is a project now.
    Project { id: String },
    /// The folder looks like these projects.
    LooksKnown {
        token: u32,
        folder: String,
        projects: Vec<Named>,
    },
    /// The folder is not a project, but contains some.
    Container {
        token: u32,
        folder: String,
        count: usize,
    },
}

#[derive(Debug, Serialize)]
pub struct Named {
    pub id: String,
    pub name: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Loaded {
    pub token: u32,
    pub error: Option<String>,
}
