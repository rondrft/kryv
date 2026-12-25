//! Vaults of several computers with the same account.

use std::collections::HashSet;

use kryv_crypto::KdfParams;
use kryv_vault::{
    Account, EnvFileId, LockedVault, Page, ProjectId, Received, Result, Session, VariableId, Vault,
};
use secrecy::{ExposeSecret, SecretString};
use tempfile::TempDir;

use super::server::Server;
use super::{env_file, password, project, variable};

pub struct Device {
    pub vault: Vault,
    pub dir: TempDir,
}

/// Several devices with the same vault key, as after joining the same account.
pub fn devices<const N: usize>() -> [Device; N] {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("first.db");
    let params = KdfParams::floor().unwrap();
    LockedVault::create_with_params(&path, &password(), &params).unwrap();
    std::array::from_fn(|number| {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("test.db");
        std::fs::copy(&path, &own).unwrap();
        let locked = LockedVault::open(&own).unwrap();
        let mut vault = locked.unlock(&password()).unwrap();
        vault.set_sync_account(&account(number as u8)).unwrap();
        Device { vault, dir }
    })
}

pub fn account(device: u8) -> Account {
    Account {
        server: "http://localhost:1".into(),
        id: [1; 16],
        login: "fake-ana".into(),
        session: Some(Session {
            device: [device; 16],
            protected_key: vec![1, 2, 3],
            access: SecretString::from("fake-access"),
            access_until: 5,
            refresh: SecretString::from("fake-refresh"),
        }),
        secret_key: None,
        keys_version: 1,
        is_key_unsaved: false,
        is_password_elsewhere: false,
        generation: 1,
        is_key_changed: false,
        is_rotation_due: false,
        pending_keys: None,
        seq: 0,
        head: [0; 32],
        last_sync: None,
        last_change: None,
        excluded: Vec::new(),
        limits: None,
    }
}

impl Device {
    pub fn path(&self) -> std::path::PathBuf {
        self.dir.path().join("test.db")
    }

    pub fn pull(&mut self, page: impl Fn(u64) -> Page) -> Result<Received> {
        let mut incoming = self.vault.begin_receiving()?;
        loop {
            let next = page(incoming.seq());
            if !self.vault.receive(&mut incoming, next)? {
                break;
            }
        }
        self.vault.finish_receiving(incoming)
    }

    pub fn sync(&mut self, server: &mut Server) -> Received {
        let received = self.pull(|after| server.page(after)).unwrap();
        while let Some(batch) = self.vault.next_batch(&HashSet::new()).unwrap() {
            self.vault.begin_sending(&batch).unwrap();
            assert!(server.push(&batch));
            self.vault.confirm_batch(batch).unwrap();
        }
        assert_eq!(self.vault.sync_overview().unwrap().pending, 0);
        received
    }

    pub fn project(&mut self, name: &str) -> (ProjectId, EnvFileId) {
        let project = self.vault.projects().create(project(name)).unwrap().id;
        let file = self.vault.env_files().create(project, env_file(".env"));
        (project, file.unwrap().id)
    }

    pub fn add(&mut self, file: EnvFileId, key: &str, value: &str) -> VariableId {
        let created = self.vault.variables().create(file, variable(key, value));
        created.unwrap().id
    }

    pub fn set(&mut self, id: VariableId, key: &str, value: &str) {
        let rev = self.vault.variables().get(id).unwrap().rev;
        let data = variable(key, value);
        self.vault.variables().update(id, rev, data).unwrap();
    }

    pub fn history(&mut self, id: VariableId) -> Vec<String> {
        let history = self.vault.variables().history(id).unwrap();
        let values = history.iter().map(|it| it.value.expose_secret().to_owned());
        values.collect()
    }

    /// Everything that the user sees, without ids.
    pub fn content(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        for project in self.vault.projects().list().unwrap() {
            for file in self.vault.env_files().list(project.id).unwrap() {
                for it in self.vault.variables().list(file.id).unwrap() {
                    lines.push(format!(
                        "{} {} {}={}",
                        project.data.name,
                        file.data.path,
                        it.data.key,
                        it.data.value.expose_secret()
                    ));
                }
            }
        }
        lines.sort();
        lines
    }
}
