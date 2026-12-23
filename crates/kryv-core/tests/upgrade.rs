//! A vault of an earlier format, seen from the operations that use it.

#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::fs;
use std::path::Path;

use common::{MemoryStore, password, unlocked};
use kryv_core::{Credential, Kryv};

#[test]
fn a_vault_that_a_backup_replaces_is_also_kept_as_it_was() {
    let machine = unlocked();
    let backup = machine.dir.path().join("fake.kryv");
    machine.open().export(&backup).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let old = Path::new(env!("CARGO_MANIFEST_DIR")).join("../kryv-vault/tests/fixtures/phase-3");
    for file in ["vault.db", "vault.db-wal"] {
        fs::copy(old.join(file), dir.path().join(file)).unwrap();
    }
    let kryv = Kryv::new(dir.path().to_owned(), Box::new(MemoryStore::default()));
    kryv.import(&backup, Credential::Password(&password()), true)
        .unwrap();
    let names: Vec<String> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    let has = |prefix: &str| names.iter().any(|name| name.starts_with(prefix));
    assert!(has("replaced-") && has("before-format-4-"), "{names:?}");
}
