#![allow(clippy::unwrap_used, dead_code, missing_docs)]

pub mod browser;

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use kryv_core::{Credential, Kryv, Project, RecoveryKey, SecretStore, Workspace};
use secrecy::SecretString;
use tempfile::TempDir;
use zeroize::Zeroizing;

#[derive(Clone, Default)]
pub struct MemoryStore(pub Arc<Mutex<HashMap<String, Vec<u8>>>>);

impl SecretStore for MemoryStore {
    fn store(&self, name: &str, secret: &[u8]) -> io::Result<()> {
        let mut secrets = self.0.lock().unwrap();
        secrets.insert(name.to_owned(), secret.to_vec());
        Ok(())
    }

    fn load(&self, name: &str) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .get(name)
            .cloned()
            .map(Zeroizing::new))
    }

    fn delete(&self, name: &str) -> io::Result<()> {
        self.0.lock().unwrap().remove(name);
        Ok(())
    }

    fn protect(&self, purpose: &str, secret: &[u8]) -> io::Result<Vec<u8>> {
        let name = format!("{purpose} {}", self.0.lock().unwrap().len());
        self.store(&name, secret)?;
        Ok(name.into_bytes())
    }

    fn unprotect(&self, purpose: &str, protected: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
        let name = String::from_utf8(protected.to_vec()).unwrap();
        assert!(name.starts_with(purpose));
        self.load(&name)?
            .ok_or(io::ErrorKind::PermissionDenied.into())
    }
}

pub struct Machine {
    pub dir: TempDir,
    pub store: MemoryStore,
    pub kryv: Kryv,
    pub recovery: RecoveryKey,
}

pub fn password() -> SecretString {
    SecretString::from("fake plum tractor umbrella")
}

/// A machine with a vault, which is locked.
pub fn locked() -> Machine {
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let kryv = Kryv::new(dir.path().join("home"), Box::new(store.clone()));
    let recovery = kryv.init(&password()).unwrap();
    Machine {
        dir,
        store,
        kryv,
        recovery,
    }
}

pub fn unlocked() -> Machine {
    let machine = locked();
    let password = password();
    machine
        .kryv
        .unlock(Credential::Password(&password))
        .unwrap();
    machine
}

impl Machine {
    pub fn session(&self) -> PathBuf {
        self.dir.path().join("home/session")
    }

    pub fn open(&self) -> Workspace {
        self.kryv.open().unwrap()
    }

    pub fn folder(&self, name: &str) -> PathBuf {
        let folder = self.dir.path().join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// A git repository, so that it counts as a project.
    pub fn repository(&self, name: &str) -> PathBuf {
        let folder = self.folder(name);
        git(&folder, &["init", "-q"]);
        folder
    }
}

pub fn add(workspace: &mut Workspace, folder: &Path) -> Project {
    let found = workspace.detect(folder).unwrap();
    workspace.create_project(&found, None).unwrap()
}

pub fn push(workspace: &mut Workspace, folder: &Path, project: &Project) {
    let plan = workspace
        .plan_push(folder, project.id, &[], false, false)
        .unwrap();
    workspace.push(&plan).unwrap();
}

pub fn git(folder: &Path, arguments: &[&str]) {
    let status = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(arguments)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
}
