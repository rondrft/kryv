//! Encrypted SQLite storage for Kryv vaults.
//!
//! [`LockedVault`] is a file whose contents cannot be read. Unlocking it yields a [`Vault`],
//! which holds the keys and gives access to the records; locking it erases the keys.
//!
//! Record contents are encrypted. Ids, revisions, timestamps, deletion flags and blind indexes
//! are stored in clear but authenticated, so editing them makes the record unreadable.

#![forbid(unsafe_code)]

mod backup;
mod codec;
mod error;
mod id;
mod link;
mod repo;
mod rotation;
mod schema;
mod seal;
mod sync;
mod vault;

pub use error::{Error, Result, UnlockError};
pub use id::{DeviceId, EnvFileId, MalformedId, ProjectId, ScanRootId, VariableId, VersionId};
pub use repo::audit::{Audit, AuditAction, AuditEvent, AuditObject};
pub use repo::env_file::{EnvFile, EnvFileData, EnvFiles};
pub use repo::file_state::FileStates;
pub use repo::location::{Location, Locations};
pub use repo::project::{Delivery, Project, ProjectData, Projects};
pub use repo::scan_root::{ScanRoot, ScanRoots};
pub use repo::variable::{DeletedVariable, Variable, VariableData, VariableVersion, Variables};
pub use rotation::{Adoption, NewSecrets, Swap, Upload};
#[cfg(fuzzing)]
pub use sync::fuzz_link;
pub use sync::{
    Account, Batch, Distrust, Incoming, Limits, OutRecord, Overview, Page, PendingKeys,
    PreviousSync, ProjectSync, RawLink, RawRecord, Received, Session, SyncConflict,
};
#[cfg(fuzzing)]
pub use vault::fuzz_backup;
pub use vault::{LockedVault, OldKey, Vault};

/// Feeds arbitrary bytes to the payload decoder. Only exists in fuzzing builds, so that the
/// decoder itself can stay private.
#[cfg(fuzzing)]
pub fn fuzz_payload(bytes: &[u8]) {
    if let Ok(fields) = codec::decode::<4>(bytes) {
        let encoded = codec::encode(fields).ok();
        assert_eq!(encoded.as_deref().map(Vec::as_slice), Some(bytes));
    }
}
