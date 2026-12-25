//! What the interface receives. Secrets travel only as [`Revealed`], one at a time, when the user
//! asks to see one or a new key has to be shown.

use kryv_core::{
    AccountStatus, Comparison, Conflict, Delivery, Detail, Device, Edit, EditKind, ExampleReport,
    FileState, Joined, KeyChange, LeakReport, Limit, NewSecrets, Plan, ProjectSync, PushPlan,
    Signal, Status, Strength, Summary, SyncReport, WaysIn, display_text,
};
use secrecy::{ExposeSecret, SecretString};
use serde::{Serialize, Serializer};

use crate::error::Failure;
use crate::input::Mode;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultState {
    pub exists: bool,
    pub unlocked: bool,
    /// Seconds until the vault locks itself.
    pub remaining: u64,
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
            name: display_text(&data.name),
            remote: data.remote.as_deref().map(display_text),
            folder: summary
                .folder
                .map(|folder| display_text(&folder.display().to_string())),
            files: shown(&summary.files),
            variables: summary.variables,
            status,
            affected: shown(&affected),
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
    /// What the example files of the folder say about the variables.
    pub examples: Vec<ExampleView>,
    pub last_change: Option<LastChange>,
    /// The edit that can be undone.
    pub last_edit: Option<EditView>,
}

#[derive(Debug, Serialize)]
pub struct EditView {
    pub key: String,
    /// One of `added`, `changed`, `deleted`.
    pub kind: &'static str,
}

impl From<&Edit> for EditView {
    fn from(edit: &Edit) -> Self {
        Self {
            key: display_text(&edit.key),
            kind: match edit.kind {
                EditKind::Added => "added",
                EditKind::Changed(_) => "changed",
                EditKind::Deleted(_) => "deleted",
            },
        }
    }
}

#[derive(Debug, Serialize)]
pub struct LastChange {
    pub key: String,
    pub at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileView {
    pub id: String,
    pub name: String,
    /// One of `same`, `onlyInVault`, `diskChanged`, `vaultChanged`, or nothing without a folder.
    pub state: Option<&'static str>,
    pub changed_keys: Vec<String>,
    pub variables: Vec<VariableView>,
}

#[derive(Debug, Serialize)]
pub struct VariableView {
    pub id: String,
    pub rev: u32,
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
                rev: variable.rev,
                key: display_text(&variable.key),
                description: variable.description,
            });
            FileView {
                id: file.id.to_string(),
                name: display_text(&file.name),
                state,
                changed_keys: shown(&changed_keys),
                variables: variables.collect(),
            }
        });
        Self {
            files: files.collect(),
            examples: detail
                .examples
                .iter()
                .filter(|report| !report.is_empty())
                .map(Into::into)
                .collect(),
            stack: detail.stack.map(|stack| stack.label),
            setting: detail.stack.and_then(|stack| stack.setting),
            run_command: run_command(detail.stack.map(|stack| stack.start)),
            signal: detail.signal.map(signal),
            last_change: detail.last_change.map(|(key, at)| LastChange {
                key: display_text(&key),
                at,
            }),
            last_edit: None,
            project: detail.summary.into(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ExampleView {
    /// The example file, from the folder of the project.
    pub example: String,
    pub missing: Vec<String>,
    pub extra: Vec<String>,
    pub undocumented: Vec<String>,
    pub invalid: Vec<InvalidView>,
}

#[derive(Debug, Serialize)]
pub struct InvalidView {
    pub key: String,
    pub file: Option<String>,
    /// What is wrong, to follow the name.
    pub issue: String,
}

impl From<&ExampleReport> for ExampleView {
    fn from(report: &ExampleReport) -> Self {
        let example = match report.folder.as_str() {
            "" => ".env.example".to_owned(),
            folder => format!("{folder}/.env.example"),
        };
        let invalid = report.invalid.iter().map(|invalid| InvalidView {
            key: display_text(&invalid.key),
            file: invalid.file.as_deref().map(display_text),
            issue: display_text(&invalid.issue.to_string()),
        });
        Self {
            example: display_text(&example),
            missing: shown(&report.missing),
            extra: shown(&report.extra),
            undocumented: shown(&report.undocumented),
            invalid: invalid.collect(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ComparisonView {
    /// Names with the same value in both files.
    pub same: Vec<String>,
    pub differences: Vec<DifferenceView>,
}

/// A variable that is not the same in both files, with its id in each one that has it.
#[derive(Debug, Serialize)]
pub struct DifferenceView {
    pub key: String,
    pub left: Option<String>,
    pub right: Option<String>,
}

impl From<Comparison> for ComparisonView {
    fn from(comparison: Comparison) -> Self {
        let differences = comparison.differences.iter().map(|it| DifferenceView {
            key: display_text(&it.key),
            left: it.left.map(|id| id.to_string()),
            right: it.right.map(|id| id.to_string()),
        });
        Self {
            same: shown(&comparison.same),
            differences: differences.collect(),
        }
    }
}

/// A value that a variable had.
#[derive(Debug, Serialize)]
pub struct VersionView {
    pub id: String,
    /// Until when it had it, in Unix milliseconds.
    pub until: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeaksView {
    pub leaks: Vec<LeakView>,
    pub skipped: Vec<String>,
    pub versions: usize,
    pub is_incomplete: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeakView {
    pub key: String,
    pub file: String,
    pub path: String,
    pub is_tracked: bool,
    /// The first commit that has it, with its date.
    pub commit: Option<String>,
}

impl From<LeakReport> for LeaksView {
    fn from(report: LeakReport) -> Self {
        let leaks = report.leaks.iter().map(|leak| LeakView {
            key: display_text(&leak.key),
            file: display_text(&leak.file),
            path: display_text(&leak.path),
            is_tracked: leak.is_tracked,
            commit: leak
                .commit
                .as_ref()
                .map(|(id, date)| display_text(&format!("{id} of {date}"))),
        });
        Self {
            leaks: leaks.collect(),
            skipped: shown(&report.skipped),
            versions: report.versions,
            is_incomplete: report.is_incomplete,
        }
    }
}

/// Names as the interface shows them. It never sends them back: it refers to things by id.
pub fn shown(names: &[String]) -> Vec<String> {
    names.iter().map(|name| display_text(name)).collect()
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
        file: display_text(&file.file),
        is_new: file.is_new,
        added: shown(&file.added),
        changed: shown(&file.changed),
        removed: shown(&file.removed),
        duplicates: file
            .duplicates
            .iter()
            .map(|it| display_text(&it.key))
            .collect(),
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

#[cfg(test)]
mod tests {
    use super::shown;

    #[test]
    fn names_are_cleaned_before_they_reach_the_page() {
        let names = ["KEY".to_owned(), "a\u{202e}\nb".to_owned()];
        assert_eq!(shown(&names), ["KEY", "a\u{fffd}\u{fffd}b"]);
    }
}

/// The account of the vault, as this computer knows it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    pub server: String,
    pub login: String,
    pub is_signed_in: bool,
    pub has_secret_key: bool,
    /// Whether the user has not said yet that the Secret Key is saved.
    pub is_key_unsaved: bool,
    pub is_password_pending: bool,
    /// Whether another computer changed the password first, so the one of here is not the one of the
    /// account.
    pub is_password_elsewhere: bool,
    /// Whether another computer changed the vault key, which this one needs to go on.
    pub is_key_changed: bool,
    /// Whether a computer was removed and still has the vault key.
    pub is_rotation_due: bool,
    /// One of `prepared`, `saved`, `sent`, if a change of the vault key has not ended.
    pub key_change: Option<&'static str>,
    pub last_sync: Option<i64>,
    pub last_change: Option<LastSyncedChange>,
    pub is_free: bool,
    /// Missing if there is no limit.
    pub most_projects: Option<u32>,
    pub most_devices: Option<u32>,
    pub history_days: Option<u32>,
    pub projects: Vec<SyncedProject>,
    pub pending: usize,
    pub conflicts: usize,
    /// Projects that the plan has no room for.
    pub left_out: Vec<String>,
    /// Names or settings of here that another computer had changed too, and replaced.
    pub replaced: usize,
    /// Variables that stay deleted although their project or file came back.
    pub not_restored: Vec<String>,
    /// Whether the account has no space left.
    pub is_full: bool,
    /// What does not fit in one record.
    pub too_large: Vec<TooLarge>,
    /// Why the last synchronization failed.
    pub problem: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LastSyncedChange {
    pub at: i64,
    pub is_here: bool,
}

#[derive(Debug, Serialize)]
pub struct TooLarge {
    pub project: String,
    pub what: String,
}

#[derive(Debug, Serialize)]
pub struct SyncedProject {
    pub id: String,
    pub name: String,
    /// One of `synced`, `pending`, `new`, `excluded`.
    pub state: &'static str,
}

impl AccountView {
    pub fn new(
        status: AccountStatus,
        report: Option<&SyncReport>,
        problem: Option<String>,
    ) -> Self {
        let most = |limit| match limit {
            Limit::Unlimited => None,
            Limit::AtMost(most) => Some(most),
        };
        let plan = status.entitlements;
        let left_out = report.map(|it| it.left_out.as_slice()).unwrap_or_default();
        let projects = status.projects.into_iter().map(|(id, name, state)| {
            let state = match state {
                ProjectSync::Synced => "synced",
                ProjectSync::Pending => "pending",
                ProjectSync::New => "new",
                ProjectSync::Excluded => "excluded",
            };
            SyncedProject {
                id: id.to_string(),
                name: display_text(&name),
                state,
            }
        });
        let too_large = status.too_large.iter().map(|(project, what)| TooLarge {
            project: display_text(project),
            what: display_text(what),
        });
        Self {
            server: display_text(&status.server),
            login: display_text(&status.login),
            is_signed_in: status.is_signed_in,
            has_secret_key: status.has_secret_key,
            is_key_unsaved: status.is_key_unsaved,
            is_password_pending: status.is_password_pending,
            is_password_elsewhere: status.is_password_elsewhere,
            is_key_changed: status.is_key_changed,
            is_rotation_due: status.is_rotation_due,
            key_change: status.key_change.map(|change| match change {
                KeyChange::Prepared => "prepared",
                KeyChange::Saved => "saved",
                KeyChange::Sent => "sent",
            }),
            last_sync: status.last_sync,
            last_change: status
                .last_change
                .map(|(at, is_here)| LastSyncedChange { at, is_here }),
            is_free: plan.plan == Plan::Free,
            most_projects: most(plan.projects),
            most_devices: most(plan.devices),
            history_days: most(plan.history_days),
            projects: projects.collect(),
            pending: status.pending,
            conflicts: status.conflicts,
            left_out: left_out.iter().map(|name| display_text(name)).collect(),
            replaced: report.map_or(0, |report| report.replaced),
            not_restored: report
                .map(|it| it.not_restored.as_slice())
                .unwrap_or_default()
                .iter()
                .map(|name| display_text(name))
                .collect(),
            is_full: report.is_some_and(|it| it.is_full),
            too_large: too_large.collect(),
            problem,
        }
    }
}

/// What the user has to do after signing in.
#[derive(Debug, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum NextView {
    /// Nothing: this vault continues with its account.
    Connected,
    /// The plan has no room for this computer unless another one leaves.
    Full { most: u32, devices: Vec<DeviceView> },
    /// The account has no vault, so it would keep this one.
    TurnOn { server: String, login: String },
    /// The account has a vault, to bring here.
    Join {
        server: String,
        login: String,
        needs_secret_key: bool,
        replaces: bool,
    },
}

impl NextView {
    pub fn full(most: u32, devices: Vec<Device>) -> Self {
        let devices = devices.into_iter().map(|device| DeviceView {
            id: device_id(&device.id),
            name: display_text(&device.name),
            seen: device.seen,
            is_current: false,
        });
        Self::Full {
            most,
            devices: devices.collect(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    pub seen: i64,
    pub is_current: bool,
}

/// How the user can sign in to the account.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaysInView {
    pub has_github: bool,
    pub recovery_codes: u32,
    pub passkeys: Vec<Named>,
}

impl From<WaysIn> for WaysInView {
    fn from(ways: WaysIn) -> Self {
        let passkeys = ways.passkeys.into_iter().map(|passkey| Named {
            id: device_id(&passkey.id),
            name: display_text(&passkey.name),
        });
        Self {
            has_github: ways.has_github,
            recovery_codes: ways.recovery_codes,
            passkeys: passkeys.collect(),
        }
    }
}

/// The vault of the account is here.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinedView {
    /// Where the vault that was here is now.
    pub previous: Option<String>,
    /// A new Secret Key, if the user came with the recovery key.
    pub secret_key: Option<Revealed>,
}

impl JoinedView {
    pub fn new(joined: Joined) -> Self {
        let previous = joined.previous;
        Self {
            previous: previous.map(|path| display_text(&path.display().to_string())),
            secret_key: joined.secret_key.map(Revealed),
        }
    }
}

/// What the user has to save before the vault key changes.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewKeyView {
    pub secret_key: Revealed,
    pub recovery_key: Revealed,
}

impl From<NewSecrets> for NewKeyView {
    fn from(secrets: NewSecrets) -> Self {
        Self {
            secret_key: Revealed(secrets.secret_key),
            recovery_key: Revealed(secrets.recovery_key),
        }
    }
}

/// A variable that changed here and in another computer. The values are asked for apart.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictView {
    pub id: String,
    pub project: String,
    pub file: String,
    pub key: String,
    /// Its name here, if it is another one.
    pub other_key: Option<String>,
    pub found_at: i64,
}

impl From<Conflict> for ConflictView {
    fn from(conflict: Conflict) -> Self {
        let (mine, theirs) = (conflict.mine.key, conflict.theirs.key);
        Self {
            id: conflict.id.to_string(),
            project: display_text(&conflict.project),
            file: display_text(&conflict.file),
            other_key: (mine != theirs).then(|| display_text(&mine)),
            key: display_text(&theirs),
            found_at: conflict.found_at,
        }
    }
}

pub fn device_id(id: &[u8; 16]) -> String {
    format!("{:032x}", u128::from_be_bytes(*id))
}

pub fn parse_device_id(text: &str) -> Result<[u8; 16], Failure> {
    let is_id = text.len() == 32 && text.bytes().all(|byte| byte.is_ascii_hexdigit());
    let id = u128::from_str_radix(text, 16).ok().filter(|_| is_id);
    id.map(u128::to_be_bytes)
        .ok_or_else(|| Failure::invalid("id"))
}

/// A secret on its way to the interface.
pub struct Revealed(pub SecretString);

impl Serialize for Revealed {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.expose_secret())
    }
}
