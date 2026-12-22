#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::fs;
use std::time::Duration;

use common::{add, locked, password, push, unlocked};
use kryv_core::{Credential, Error, Kryv, OldKey, password_strength};
use kryv_crypto::SessionKey;
use kryv_vault::LockedVault;
use secrecy::{ExposeSecret, SecretString};

#[test]
fn unlocking_is_explicit_and_locking_erases_both_halves() {
    let machine = locked();
    assert!(matches!(machine.kryv.open(), Err(Error::Locked)));

    let wrong = SecretString::from("not the password");
    let result = machine.kryv.unlock(Credential::Password(&wrong));
    assert!(matches!(
        result,
        Err(Error::Vault(kryv_vault::Error::InvalidCredentials))
    ));
    assert!(!machine.session().exists());

    let recovery = Credential::Recovery(&machine.recovery);
    machine.kryv.unlock(recovery).unwrap();
    machine.open();
    machine.open();
    assert_eq!(machine.store.0.lock().unwrap().len(), 1);

    machine.kryv.lock().unwrap();
    assert!(!machine.session().exists());
    assert!(machine.store.0.lock().unwrap().is_empty());
    assert!(matches!(machine.kryv.open(), Err(Error::Locked)));
    machine.kryv.lock().unwrap();
}

#[test]
fn a_session_needs_both_halves_intact() {
    let machine = unlocked();
    let sealed = fs::read(machine.session()).unwrap();
    let secrets = machine.store.0.lock().unwrap().clone();

    machine.store.0.lock().unwrap().clear();
    assert!(matches!(machine.kryv.open(), Err(Error::Locked)));
    assert!(!machine.session().exists());

    let mut tampered = sealed.clone();
    *tampered.last_mut().unwrap() ^= 1;
    fs::write(machine.session(), tampered).unwrap();
    machine.store.0.lock().unwrap().extend(secrets.clone());
    assert!(matches!(machine.kryv.open(), Err(Error::Locked)));
    assert!(machine.store.0.lock().unwrap().is_empty());

    fs::write(machine.session(), sealed).unwrap();
    machine.store.0.lock().unwrap().extend(secrets);
    machine.open();
}

#[test]
fn an_expired_session_locks_the_vault() {
    let machine = unlocked();
    let path = machine.dir.path().join("home/vault.db");
    let vault = LockedVault::open(&path).unwrap();
    let vault = vault.unlock(&password()).unwrap();
    let name = machine
        .store
        .0
        .lock()
        .unwrap()
        .keys()
        .next()
        .unwrap()
        .clone();
    let key = SessionKey::generate().unwrap();
    let sealed = vault.seal_session(&key, Duration::ZERO).unwrap();
    drop(vault);
    fs::write(machine.session(), sealed).unwrap();
    let mut secrets = machine.store.0.lock().unwrap();
    secrets.insert(name, key.expose().to_vec());
    drop(secrets);

    std::thread::sleep(Duration::from_millis(5));
    assert!(matches!(machine.kryv.open(), Err(Error::SessionExpired)));
    assert!(!machine.session().exists());
    assert!(machine.store.0.lock().unwrap().is_empty());
}

#[test]
fn weak_passwords_and_second_vaults_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let kryv = Kryv::new(home.clone(), Box::new(common::MemoryStore::default()));
    for weak in ["", "password1", "kryvkryv", "qwerty12345"] {
        let result = kryv.init(&SecretString::from(weak));
        assert!(matches!(result, Err(Error::WeakPassword(_))), "{weak:?}");
    }
    assert!(!home.exists());
    assert!(matches!(kryv.open(), Err(Error::NoVault)));
    kryv.lock().unwrap();

    let machine = locked();
    let result = machine.kryv.init(&password());
    assert!(matches!(result, Err(Error::VaultExists)));
}

#[test]
fn everything_comes_back_from_a_backup() {
    let machine = unlocked();
    let folder = machine.repository("shop");
    let source = "# Database\r\nDB='a b' # main\r\nexport TOKEN=\"x\\ny\"\r\n";
    fs::write(folder.join(".env"), source).unwrap();
    let mut workspace = machine.open();
    let project = add(&mut workspace, &folder);
    push(&mut workspace, &folder, &project);
    let backup = machine.dir.path().join("backup.kryv");
    workspace.export(&backup).unwrap();
    assert!(workspace.export(&backup).is_err());
    drop(workspace);

    fs::remove_dir_all(machine.dir.path().join("home")).unwrap();
    machine.store.0.lock().unwrap().clear();
    fs::remove_file(folder.join(".env")).unwrap();

    let wrong = SecretString::from("not the password");
    let result = machine
        .kryv
        .import(&backup, Credential::Password(&wrong), false);
    assert!(result.is_err());
    let left: Vec<_> = fs::read_dir(machine.dir.path().join("home"))
        .unwrap()
        .collect();
    assert!(left.is_empty(), "{left:?}");

    let password = password();
    let credential = Credential::Password(&password);
    let report = machine.kryv.import(&backup, credential, false).unwrap();
    assert_eq!((report.projects, report.previous), (1, None));
    assert!(matches!(machine.kryv.open(), Err(Error::Locked)));

    machine.kryv.unlock(credential).unwrap();
    let mut workspace = machine.open();
    let (root, found) = workspace.project_at(&folder).unwrap();
    assert_eq!((&root, found.id), (&folder, project.id));
    workspace.pull(&folder, found.id, &[], false).unwrap();
    assert_eq!(fs::read_to_string(folder.join(".env")).unwrap(), source);
}

/// A whole vault passes for a backup, and could bring folders that somebody else chose, even on
/// another computer of the network.
#[test]
fn a_backup_brings_no_folders_to_watch() {
    let other = unlocked();
    let folder = other.repository("shop");
    let mut workspace = other.open();
    add(&mut workspace, &folder);
    workspace.add_root(other.dir.path(), 3).unwrap();
    assert!(!workspace.watched_folders().unwrap().is_empty());
    drop(workspace);
    let backup = other.dir.path().join("backup.kryv");
    fs::copy(other.dir.path().join("home/vault.db"), &backup).unwrap();

    let machine = locked();
    let password = password();
    let credential = Credential::Password(&password);
    let report = machine.kryv.import(&backup, credential, true).unwrap();
    assert_eq!(report.projects, 1);
    machine.kryv.unlock(credential).unwrap();
    let mut workspace = machine.open();
    assert_eq!(workspace.list_projects().unwrap().len(), 1);
    assert!(workspace.watched_folders().unwrap().is_empty());
    assert!(workspace.scan_roots().unwrap().is_empty());
}

#[test]
fn replacing_a_vault_keeps_the_old_one() {
    let machine = unlocked();
    let folder = machine.repository("shop");
    let backup = machine.dir.path().join("backup.kryv");
    let mut workspace = machine.open();
    workspace.export(&backup).unwrap();
    add(&mut workspace, &folder);
    drop(workspace);

    let password = password();
    let credential = Credential::Password(&password);
    let refused = machine.kryv.import(&backup, credential, false);
    assert!(matches!(refused, Err(Error::VaultExists)));
    assert_eq!(machine.open().list_projects().unwrap().len(), 1);

    let report = machine.kryv.import(&backup, credential, true).unwrap();
    assert_eq!(report.projects, 0);
    assert!(matches!(machine.kryv.open(), Err(Error::Locked)));
    let previous = LockedVault::open(&report.previous.unwrap()).unwrap();
    let mut previous = previous.unlock(&password).unwrap();
    assert_eq!(previous.projects().list().unwrap().len(), 1);
}

#[test]
fn damaged_backups_are_rejected() {
    let machine = unlocked();
    let backup = machine.dir.path().join("backup.kryv");
    machine.open().export(&backup).unwrap();
    let mut bytes = fs::read(&backup).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle..].fill(0xff);
    fs::write(&backup, bytes).unwrap();
    let password = password();
    let credential = Credential::Password(&password);
    assert!(machine.kryv.import(&backup, credential, true).is_err());
    fs::write(&backup, password.expose_secret()).unwrap();
    assert!(machine.kryv.import(&backup, credential, true).is_err());
    machine.open();
}

#[test]
fn the_password_changes_with_either_credential() {
    let machine = unlocked();
    let (old, new) = (password(), SecretString::from("fake cedar lantern orbit"));
    let recovery = Credential::Recovery(&machine.recovery);

    let wrong = SecretString::from("not the password");
    let result = machine
        .kryv
        .change_password(Credential::Password(&wrong), &new);
    assert!(matches!(
        result,
        Err(Error::Vault(kryv_vault::Error::InvalidCredentials))
    ));
    let weak = SecretString::from("fake$Kq!2");
    let result = machine.kryv.change_password(recovery, &weak);
    assert!(matches!(result, Err(Error::WeakPassword(Some(hint))) if hint.contains("12")));
    let strength = password_strength(&"fake#Q2!mZ7".into());
    assert!(!strength.is_long && !strength.is_enough);
    assert!(strength.score <= 1, "eleven random characters look good");
    machine.open();

    let old_key = machine.kryv.change_password(recovery, &new).unwrap();
    assert_eq!(old_key, OldKey::Erased);
    machine.open();
    machine.kryv.lock().unwrap();
    assert!(machine.kryv.unlock(Credential::Password(&old)).is_err());
    let credential = Credential::Password(&new);
    let old_key = machine.kryv.change_password(credential, &old).unwrap();
    assert_eq!(old_key, OldKey::Erased);
    assert!(matches!(machine.kryv.open(), Err(Error::Locked)));
    machine.kryv.unlock(recovery).unwrap();
    machine.kryv.unlock(Credential::Password(&old)).unwrap();
}

#[test]
fn background_work_does_not_renew_the_session() {
    let machine = unlocked();
    let sealed = fs::read(machine.session()).unwrap();
    let (_, remaining) = machine.kryv.peek().unwrap();
    assert!(remaining <= Duration::from_secs(15 * 60));
    assert!(remaining > Duration::from_secs(14 * 60));
    assert_eq!(fs::read(machine.session()).unwrap(), sealed);
    machine.open();
    assert_ne!(fs::read(machine.session()).unwrap(), sealed);
}
