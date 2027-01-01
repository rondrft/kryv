#![allow(clippy::unwrap_used, missing_docs)]
#![cfg(unix)]

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use common::{MemoryStore, password};
use kryv_core::{Credential, Kryv};

/// Everything in the data folder, also the log of the database and the session, and the copies.
#[test]
fn every_file_with_contents_is_only_for_the_user() {
    let dir = tempfile::tempdir().unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let password = password();
    let credential = Credential::Password(&password);
    let home = dir.path().join("first");
    let kryv = Kryv::new(home.clone(), Box::new(MemoryStore::default()));
    kryv.init(&password).unwrap();
    kryv.unlock(credential).unwrap();
    let backup = dir.path().join("backup.kryv");
    let mut workspace = kryv.open().unwrap();
    workspace.export(&backup).unwrap();
    // With the vault open, its log and its index are there.
    let folder = dir.path().join("shop");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("package.json"), "{}").unwrap();
    common::add(&mut workspace, &folder);
    let names = ["vault.db", "vault.db-wal", "vault.db-shm", "session"];
    for name in names {
        assert_eq!(mode(&home.join(name)), 0o600, "{name}");
    }
    assert_eq!(mode(&home), 0o700);
    assert_eq!(mode(&backup), 0o600);

    let other = dir.path().join("second");
    let second = Kryv::new(other.clone(), Box::new(MemoryStore::default()));
    second.import(&backup, credential, false).unwrap();
    assert_eq!(mode(&other), 0o700);
    assert_eq!(mode(&other.join("vault.db")), 0o600);
}
