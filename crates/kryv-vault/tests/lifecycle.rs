#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::fs;

use common::{PASSWORD, TestVault, password, project, variable};
use kryv_vault::{Error, LockedVault};
use rusqlite::Connection;
use rusqlite::config::DbConfig;
use secrecy::{ExposeSecret, SecretString};

#[test]
fn data_survives_lock_and_reopen() {
    let (mut test, project, file) = TestVault::with_env_file();
    let stored = test
        .vault
        .variables()
        .create(file.id, variable("DB_PASSWORD", "fake-value"))
        .unwrap();
    let TestVault {
        vault,
        recovery,
        path,
        dir: _dir,
    } = test;
    drop(vault);

    let check = |vault: &mut kryv_vault::Vault| {
        assert_eq!(
            vault.projects().list().unwrap(),
            std::slice::from_ref(&project)
        );
        assert_eq!(
            vault.env_files().list(project.id).unwrap(),
            std::slice::from_ref(&file)
        );
        let variables = vault.variables().list(file.id).unwrap();
        assert_eq!(variables.len(), 1);
        assert_eq!(variables[0].id, stored.id);
        assert_eq!(variables[0].data.key, "DB_PASSWORD");
        assert_eq!(variables[0].data.value.expose_secret(), "fake-value");
        assert_eq!(
            variables[0].data.description,
            Some("Describes DB_PASSWORD".into())
        );
        assert!(variables[0].data.is_secret);
    };

    let mut vault = LockedVault::open(&path)
        .unwrap()
        .unlock(&password())
        .unwrap();
    check(&mut vault);
    let mut vault = vault.lock().unlock_with_recovery(&recovery).unwrap();
    check(&mut vault);
}

#[test]
fn failed_unlock_returns_the_vault() {
    let test = TestVault::new();
    let wrong = SecretString::from("also-not-a-real-password");
    let failure = test.vault.lock().unlock(&wrong).unwrap_err();
    assert!(matches!(failure.error, Error::InvalidCredentials));

    let other = TestVault::new();
    let failure = failure
        .vault
        .unlock_with_recovery(&other.recovery)
        .unwrap_err();
    assert!(matches!(failure.error, Error::InvalidCredentials));

    assert!(failure.vault.unlock(&password()).is_ok());
}

#[test]
fn changing_the_password_keeps_data_and_recovery_key() {
    let mut test = TestVault::new();
    test.vault.projects().create(project("Carrito")).unwrap();
    let new = SecretString::from("another-fake-password");
    test.vault.change_password(&new).unwrap();

    let failure = test.vault.lock().unlock(&password()).unwrap_err();
    assert!(matches!(failure.error, Error::InvalidCredentials));
    let mut vault = failure.vault.unlock(&new).unwrap();
    assert_eq!(vault.projects().list().unwrap().len(), 1);
    assert!(vault.lock().unlock_with_recovery(&test.recovery).is_ok());
}

#[test]
fn calibrated_vault_can_be_unlocked() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.kryvdb");
    let (vault, _) = LockedVault::create(&path, &password()).unwrap();
    assert!(vault.lock().unlock(&password()).is_ok());
}

#[test]
fn empty_passwords_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.kryvdb");
    let empty = SecretString::default();
    let params = kryv_crypto::KdfParams::floor().unwrap();
    let result = LockedVault::create_with_params(&path, &empty, &params);
    assert!(matches!(result, Err(Error::EmptyPassword)));
    assert!(!path.exists());

    let mut test = TestVault::new();
    assert!(matches!(
        test.vault.change_password(&empty),
        Err(Error::EmptyPassword)
    ));
}

#[test]
fn create_never_overwrites_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("existing");
    fs::write(&path, "keep me").unwrap();
    let params = kryv_crypto::KdfParams::floor().unwrap();
    let result = LockedVault::create_with_params(&path, &password(), &params);
    assert!(matches!(result, Err(Error::Io(_))));
    assert_eq!(fs::read_to_string(&path).unwrap(), "keep me");
}

#[test]
fn files_that_are_not_vaults_are_rejected_and_left_untouched() {
    let dir = tempfile::tempdir().unwrap();

    let missing = dir.path().join("missing");
    assert!(matches!(LockedVault::open(&missing), Err(Error::Io(_))));
    assert!(!missing.exists());

    let database = dir.path().join("database");
    Connection::open(&database)
        .unwrap()
        .execute_batch("CREATE TABLE t (x)")
        .unwrap();
    let text = dir.path().join("text");
    fs::write(&text, "not a database, just some longer text\n".repeat(50)).unwrap();
    let empty = dir.path().join("empty");
    fs::write(&empty, "").unwrap();

    for path in [database, text, empty] {
        let before = fs::read(&path).unwrap();
        assert!(matches!(LockedVault::open(&path), Err(Error::NotAVault)));
        assert_eq!(fs::read(&path).unwrap(), before);
    }
}

#[test]
fn newer_vault_formats_are_rejected_and_left_untouched() {
    for change in [
        "UPDATE vault_header SET format_version = 2",
        "PRAGMA user_version = 1000",
        // What another version might do to the parts that this one reads.
        "PRAGMA user_version = 1000; DROP TABLE vault_header",
        "PRAGMA user_version = 1000; PRAGMA journal_mode = DELETE",
        "PRAGMA user_version = -1",
    ] {
        for has_pending_log in [false, true] {
            let test = TestVault::new();
            let path = test.path.clone();
            let raw = test.raw();
            raw.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, has_pending_log)
                .unwrap();
            drop(test.vault);
            raw.execute_batch(change).unwrap();
            drop(raw);

            let log = path.with_extension("kryvdb-wal");
            let before = (fs::read(&path).unwrap(), fs::read(&log).unwrap_or_default());
            let opened = LockedVault::open(&path);
            assert!(matches!(opened, Err(Error::UnsupportedVersion)), "{change}");
            let after = (fs::read(&path).unwrap(), fs::read(&log).unwrap_or_default());
            assert!(before == after, "{change}");
        }
    }
}

#[test]
fn nothing_readable_reaches_the_disk() {
    let (mut test, _, file) = TestVault::with_env_file();
    let mut variables = test.vault.variables();
    let stored = variables
        .create(file.id, variable("DB_PASSWORD", "fake-value-one"))
        .unwrap();
    variables
        .update(stored.id, 1, variable("DB_PASSWORD", "fake-value-two"))
        .unwrap();
    variables.delete(stored.id, 2).unwrap();

    let mut scanned = 0;
    for entry in fs::read_dir(test.dir.path()).unwrap() {
        // The shared-memory index is locked by SQLite and only holds page numbers.
        let path = entry.unwrap().path();
        if path.to_string_lossy().ends_with("-shm") {
            continue;
        }
        let bytes = fs::read(&path).unwrap();
        scanned += bytes.len();
        for text in [
            "fake-value",
            "DB_PASSWORD",
            "Describes",
            "Carrito",
            "github.com",
            ".env",
            PASSWORD,
        ] {
            assert!(
                !bytes
                    .windows(text.len())
                    .any(|window| window.eq_ignore_ascii_case(text.as_bytes())),
                "{text:?} found in {}",
                path.display()
            );
        }
    }
    assert!(scanned > 0);
}
