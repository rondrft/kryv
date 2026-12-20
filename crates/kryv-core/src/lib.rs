//! Use cases shared by every Kryv interface. The CLI and the application talk only to this
//! crate.

#![forbid(unsafe_code)]

mod error;
mod home;
mod projects;
mod sync;
mod workspace;

pub use error::{Error, Result};
pub use home::{
    Credential, ImportReport, Kryv, SecretStore, Strength, SystemStore, check_password,
    password_strength,
};
pub use kryv_crypto::RecoveryKey;
pub use kryv_inject::{Duplicate, Guard, ParseError, run};
pub use kryv_project::{Match, Signal, Signals};
pub use kryv_vault::{Error as VaultError, Project, ProjectId};
pub use projects::{Candidates, Found};
pub use sync::{Drift, FilePlan, FileState, PullReport, Pulled, PushPlan};
pub use workspace::Workspace;
