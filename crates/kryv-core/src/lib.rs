//! Use cases shared by every Kryv interface. The CLI and the application talk only to this
//! crate.

#![forbid(unsafe_code)]

mod compare;
mod doctor;
mod edit;
mod error;
mod example;
mod history;
mod home;
mod leaks;
mod panics;
mod plan;
mod projects;
mod sync;
mod text;
mod views;
mod workspace;

pub use compare::{Comparison, Difference, Environment};
pub use doctor::{Check, Level};
pub use edit::{Edit, EditKind};
pub use error::{Error, Result};
pub use example::{ExampleReport, Invalid};
pub use history::{FoundVariable, Version};
pub use home::{
    Credential, ImportReport, Kryv, SecretStore, Strength, SystemStore, check_password,
    password_strength,
};
pub use kryv_crypto::RecoveryKey;
pub use kryv_inject::{
    Duplicate, Error as InjectError, Format, Guard, Issue, Kind, ParseError, format, is_env_name,
    run,
};
#[cfg(feature = "watch")]
pub use kryv_project::Watcher;
pub use kryv_project::{Match, Signal, Signals, Stack, is_project, scan};
pub use kryv_vault::{
    Delivery, EnvFileId, Error as VaultError, MalformedId, OldKey, Project, ProjectId, VariableId,
    VersionId,
};
pub use leaks::{Leak, LeakReport, LeakSearch};
pub use panics::hide_panic_messages;
pub use plan::{Entitlements, Limit, Plan};
pub use projects::{Candidates, Found};
pub use sync::{Drift, FilePlan, FileState, PullReport, Pulled, PushPlan, Review};
pub use text::display_text;
pub use views::{Detail, FileDetail, Status, Suggestion, Summary, VariableDetail};
pub use workspace::Workspace;
