#![allow(dead_code)]

pub mod device;
pub mod server;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use kryv_crypto::{KdfParams, RecoveryKey};
use kryv_vault::{EnvFile, EnvFileData, LockedVault, Project, ProjectData, VariableData, Vault};
use rusqlite::Connection;
use secrecy::SecretString;
use tempfile::TempDir;

pub const PASSWORD: &str = "not-a-real-password";

pub struct TestVault {
    pub vault: Vault,
    pub recovery: RecoveryKey,
    pub path: PathBuf,
    // Last, so the database is closed before its folder is removed.
    pub dir: TempDir,
}

impl TestVault {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.kryvdb");
        let params = KdfParams::floor().unwrap();
        let (vault, recovery) =
            LockedVault::create_with_params(&path, &password(), &params).unwrap();
        Self {
            vault,
            recovery,
            path,
            dir,
        }
    }

    pub fn with_env_file() -> (Self, Project, EnvFile) {
        let mut test = Self::new();
        let project = test.vault.projects().create(project("Carrito")).unwrap();
        let file = test
            .vault
            .env_files()
            .create(project.id, env_file(".env"))
            .unwrap();
        (test, project, file)
    }

    /// A second connection, as an attacker with access to the file would have.
    pub fn raw(&self) -> Connection {
        Connection::open(&self.path).unwrap()
    }
}

/// Every file of a folder with its content.
pub fn files(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let entries = fs::read_dir(folder).unwrap().map(|entry| {
        let path = entry.unwrap().path();
        let content = fs::read(&path).unwrap();
        (path, content)
    });
    entries.collect()
}

pub fn password() -> SecretString {
    SecretString::from(PASSWORD)
}

pub fn project(name: &str) -> ProjectData {
    ProjectData {
        name: name.into(),
        remote: Some(format!("github.com/acme/{}", name.to_lowercase())),
        root_commit: Some("0000000000000000000000000000000000000001".into()),
        notes: None,
        delivery: Default::default(),
    }
}

pub fn env_file(path: &str) -> EnvFileData {
    EnvFileData {
        path: path.into(),
        environment: "local".into(),
        layout: None,
    }
}

pub fn variable(key: &str, value: &str) -> VariableData {
    VariableData {
        key: key.into(),
        value: SecretString::from(value),
        description: Some(format!("Describes {key}")),
        is_secret: true,
    }
}
