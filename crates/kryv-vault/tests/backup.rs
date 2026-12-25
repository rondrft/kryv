#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::fs;
use std::time::Duration;

use common::{TestVault, env_file, password, project, variable};
use kryv_crypto::SessionKey;
use kryv_vault::{Delivery, DeviceId, Error, LockedVault, OldKey, ProjectData, ProjectId, Vault};
use secrecy::{ExposeSecret, SecretString};

const MINUTE: Duration = Duration::from_secs(60);

fn values(vault: &mut Vault, project_id: ProjectId) -> Vec<(String, String)> {
    let mut values = Vec::new();
    for file in vault.env_files().list(project_id).unwrap() {
        for variable in vault.variables().list(file.id).unwrap() {
            let value = variable.data.value.expose_secret().to_owned();
            values.push((variable.data.key, value));
        }
    }
    values
}

#[test]
fn an_exported_vault_restores_everything_but_local_data() {
    let (mut test, project, file) = TestVault::with_env_file();
    let device = DeviceId::generate().unwrap();
    test.vault
        .variables()
        .create(file.id, variable("KEY", "fake"))
        .unwrap();
    test.vault
        .locations()
        .set(project.id, device, r"C:\Projects\carrito")
        .unwrap();
    test.vault
        .file_states()
        .set(file.id, device, &[7; 32])
        .unwrap();
    test.vault.scan_roots().set(r"C:\Projects", 3).unwrap();

    let path = test.dir.path().join("backup.kryv");
    test.vault.export(&path).unwrap();
    let leftovers = fs::read_dir(test.dir.path()).unwrap();
    assert!(leftovers.into_iter().all(|entry| {
        let name = entry.unwrap().file_name();
        !name.to_string_lossy().contains("partial")
    }));

    let mut copy = LockedVault::open(&path)
        .unwrap()
        .unlock(&password())
        .unwrap();
    copy.verify().unwrap();
    assert_eq!(
        copy.projects().list().unwrap(),
        std::slice::from_ref(&project)
    );
    assert_eq!(
        values(&mut copy, project.id),
        [("KEY".into(), "fake".into())]
    );
    assert!(copy.locations().list(device).unwrap().is_empty());
    assert_eq!(copy.file_states().get(file.id, device).unwrap(), None);
    assert!(copy.scan_roots().list().unwrap().is_empty());
    assert!(copy.audit().recent(10).unwrap().is_empty());
    assert!(copy.lock().unlock_with_recovery(&test.recovery).is_ok());

    assert!(matches!(test.vault.export(&path), Err(Error::Io(_))));
}

#[test]
fn verify_detects_foreign_objects_and_modified_records() {
    for change in [
        "CREATE TRIGGER t AFTER INSERT ON variable BEGIN DELETE FROM project; END",
        "CREATE VIEW v AS SELECT 1",
        "UPDATE variable_version SET changed_at = changed_at + 1",
        "UPDATE env_file SET deleted = 1",
        "PRAGMA foreign_keys = OFF; DELETE FROM project",
    ] {
        let (mut test, _, file) = TestVault::with_env_file();
        let mut variables = test.vault.variables();
        let id = variables.create(file.id, variable("KEY", "a")).unwrap().id;
        variables.delete(id, 1).unwrap();
        test.vault.verify().unwrap();
        test.raw().execute_batch(change).unwrap();
        assert!(
            matches!(test.vault.verify(), Err(Error::Integrity { .. })),
            "not detected: {change}"
        );
    }
}

#[test]
fn restoring_a_project_undoes_only_its_own_deletion() {
    let (mut test, project, file) = TestVault::with_env_file();
    let gone = test
        .vault
        .env_files()
        .create(project.id, env_file(".env.test"))
        .unwrap();
    test.vault.env_files().delete(gone.id, 1).unwrap();
    let mut variables = test.vault.variables();
    let kept = variables.create(file.id, variable("KEPT", "a")).unwrap().id;
    variables.update(kept, 1, variable("KEPT", "b")).unwrap();
    let old = variables.create(file.id, variable("OLD", "c")).unwrap().id;
    variables.delete(old, 1).unwrap();

    assert!(matches!(
        test.vault.projects().restore(project.id, 1),
        Err(Error::NotFound)
    ));
    test.vault.projects().delete(project.id, 1).unwrap();
    let deleted = test.vault.projects().list_deleted().unwrap();
    assert_eq!(deleted.len(), 1);
    assert!(matches!(
        test.vault.projects().restore(project.id, 1),
        Err(Error::Conflict { .. })
    ));
    let (restored, unsure) = test.vault.projects().restore(project.id, 2).unwrap();
    assert!(unsure.is_empty());

    assert_eq!((restored.rev, &restored.data), (3, &project.data));
    assert!(test.vault.projects().list_deleted().unwrap().is_empty());
    let files = test.vault.env_files().list(project.id).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(
        values(&mut test.vault, project.id),
        [("KEPT".into(), "b".into())]
    );
    let removed = test.vault.variables().list_deleted(file.id).unwrap();
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].key, "OLD");
    test.vault.verify().unwrap();

    test.vault.projects().delete(project.id, 3).unwrap();
    let _ = test.vault.projects().restore(project.id, 4).unwrap();
    assert_eq!(
        values(&mut test.vault, project.id),
        [("KEPT".into(), "b".into())]
    );
}

#[test]
fn a_batch_is_saved_entirely_or_not_at_all() {
    let mut test = TestVault::new();
    let failed: Result<(), Error> = test.vault.atomically(|vault| {
        vault.projects().create(project("Carrito"))?;
        vault.projects().get(ProjectId::generate()?)?;
        Ok(())
    });
    assert!(matches!(failed, Err(Error::NotFound)));
    assert!(test.vault.projects().list().unwrap().is_empty());

    test.vault
        .atomically(|vault| {
            let first = vault.projects().create(project("Carrito"))?;
            vault.atomically(|vault| vault.env_files().create(first.id, env_file(".env")))
        })
        .unwrap();
    assert_eq!(test.vault.projects().list().unwrap().len(), 1);
}

#[test]
fn sessions_expire_and_end_with_the_password() {
    let mut test = TestVault::new();
    let key = SessionKey::generate().unwrap();
    let session = test.vault.seal_session(&key, MINUTE).unwrap();
    let expired = test.vault.seal_session(&key, Duration::ZERO).unwrap();

    let vault = test.vault.lock();
    let failure = vault.unlock_with_session(&expired, &key).unwrap_err();
    assert!(matches!(failure.error, Error::SessionExpired));
    test.vault = failure.vault.unlock_with_session(&session, &key).unwrap().0;

    let other = TestVault::new();
    let failure = other.vault.lock().unlock_with_session(&session, &key);
    assert!(matches!(
        failure.unwrap_err().error,
        Error::InvalidCredentials
    ));

    let old_key = test.vault.change_password(&password()).unwrap();
    assert_eq!(old_key, OldKey::Erased);
    let failure = test.vault.lock().unlock_with_session(&session, &key);
    assert!(matches!(
        failure.unwrap_err().error,
        Error::InvalidCredentials
    ));
}

#[test]
fn scan_roots_are_unique_by_path() {
    let mut test = TestVault::new();
    let mut roots = test.vault.scan_roots();
    roots.set(r"C:\a", 3).unwrap();
    let root = roots.set(r"C:\a", 5).unwrap();
    assert_eq!(roots.list().unwrap(), std::slice::from_ref(&root));
    roots.remove(root.id).unwrap();
    assert!(roots.list().unwrap().is_empty());
}

#[test]
fn vaults_from_before_delivery_modes_still_open() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.kryvdb");
    let password = SecretString::from("not-a-real-password");
    let params = kryv_crypto::KdfParams::floor().unwrap();
    let (mut vault, _) = LockedVault::create_with_params(&path, &password, &params).unwrap();
    let data = ProjectData {
        name: "shop".into(),
        remote: None,
        root_commit: None,
        notes: None,
        delivery: Delivery::Files,
    };
    let project = vault.projects().create(data.clone()).unwrap();
    drop(vault);
    // A project with the default mode is stored exactly as before the mode existed.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(
        "DROP TABLE sync_account; DROP TABLE sync_state; DROP TABLE sync_conflict;
         DROP TABLE sync_sending; DROP TABLE sync_rotation;
         ALTER TABLE vault_header DROP COLUMN key_generation;
         PRAGMA user_version = 1",
    )
    .unwrap();
    drop(conn);

    let mut vault = LockedVault::open(&path).unwrap().unlock(&password).unwrap();
    vault.verify().unwrap();
    assert_eq!(vault.projects().get(project.id).unwrap(), project);
    let data = ProjectData {
        delivery: Delivery::Run,
        ..data
    };
    vault.projects().update(project.id, 1, data).unwrap();
    let project = vault.projects().get(project.id).unwrap();
    assert_eq!(project.data.delivery, Delivery::Run);
}

#[test]
fn ids_have_one_text_form_and_reject_anything_else() {
    let id = ProjectId::generate().unwrap();
    assert_eq!(id.to_string().parse(), Ok(id));
    for text in ["", "1", "+0000000000000000000000000000001", "zz", "é"] {
        assert!(text.parse::<ProjectId>().is_err(), "{text:?}");
    }
    assert!(format!("{id}0").parse::<ProjectId>().is_err());
}
