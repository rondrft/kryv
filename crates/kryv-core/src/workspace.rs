use std::path::Path;

use kryv_vault::{DeviceId, Vault};

use crate::Result;

/// An unlocked vault together with the device it is used on.
#[derive(Debug)]
pub struct Workspace {
    pub(crate) vault: Vault,
    pub(crate) device: DeviceId,
}

impl Workspace {
    pub(crate) fn new(vault: Vault, device: DeviceId) -> Self {
        Self { vault, device }
    }

    /// Decrypts and authenticates every record of the vault.
    pub fn verify(&self) -> Result<()> {
        Ok(self.vault.verify()?)
    }

    /// Writes an encrypted backup to `path`, which must not exist. It opens with the same
    /// password and recovery key.
    pub fn export(&self, path: &Path) -> Result<()> {
        Ok(self.vault.export(path)?)
    }
}
