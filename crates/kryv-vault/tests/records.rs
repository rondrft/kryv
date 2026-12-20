#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use common::{TestVault, env_file, password, project, variable};
use kryv_vault::{AuditAction, AuditObject, DeviceId, Error, LockedVault, ProjectId, VariableData};
use proptest::prelude::*;
use secrecy::{ExposeSecret, SecretString};

#[test]
fn projects_are_found_by_remote_and_root_commit() {
    let mut test = TestVault::new();
    let mut projects = test.vault.projects();
    let carrito = projects.create(project("Carrito")).unwrap();
    let fork = projects.create(project("Fork")).unwrap();
    let root = carrito.data.root_commit.clone().unwrap();

    let found = projects.find_by_remote("github.com/acme/carrito").unwrap();
    assert_eq!(found, std::slice::from_ref(&carrito));
    assert_eq!(
        projects.find_by_root_commit(&root).unwrap(),
        [carrito.clone(), fork]
    );
    assert!(projects.find_by_remote(&root).unwrap().is_empty());

    let mut data = carrito.data.clone();
    data.remote = Some("github.com/acme/renamed".into());
    let updated = projects.update(carrito.id, carrito.rev, data).unwrap();
    assert_eq!(updated.rev, 2);
    assert_eq!(projects.get(carrito.id).unwrap(), updated);
    assert!(
        projects
            .find_by_remote("github.com/acme/carrito")
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        projects.find_by_remote("github.com/acme/renamed").unwrap(),
        [updated]
    );
}

#[test]
fn stale_revisions_are_rejected() {
    let (test, project, file) = TestVault::with_env_file();
    let mut first = test.vault;
    let mut second = LockedVault::open(&test.path)
        .unwrap()
        .unlock(&password())
        .unwrap();

    let stored = first
        .variables()
        .create(file.id, variable("KEY", "a"))
        .unwrap();
    second
        .variables()
        .update(stored.id, 1, variable("KEY", "b"))
        .unwrap();

    let conflict = |error| {
        matches!(
            error,
            Error::Conflict {
                expected: 1,
                current: 2
            }
        )
    };
    let update = first.variables().update(stored.id, 1, variable("KEY", "c"));
    assert!(conflict(update.unwrap_err()));
    assert!(conflict(
        first.variables().delete(stored.id, 1).unwrap_err()
    ));
    let current = first.variables().get(stored.id).unwrap();
    assert_eq!(current.data.value.expose_secret(), "b");

    assert!(matches!(
        first.projects().delete(project.id, 9),
        Err(Error::Conflict { .. })
    ));
    assert!(matches!(
        first.env_files().update(file.id, 9, env_file(".env")),
        Err(Error::Conflict { .. })
    ));
}

#[test]
fn history_keeps_every_previous_value() {
    let (mut test, _, file) = TestVault::with_env_file();
    let mut variables = test.vault.variables();
    let id = variables.create(file.id, variable("KEY", "a")).unwrap().id;
    variables.update(id, 1, variable("KEY", "b")).unwrap();
    variables.update(id, 2, variable("RENAMED", "b")).unwrap();
    variables.update(id, 3, variable("RENAMED", "c")).unwrap();

    let history = variables.history(id).unwrap();
    let values: Vec<_> = history.iter().map(|v| v.value.expose_secret()).collect();
    assert_eq!(values, ["b", "a"]);

    let restored = variables.restore(id, 4, history[1].id).unwrap();
    assert_eq!(restored.data.value.expose_secret(), "a");
    assert_eq!(restored.data.key, "RENAMED");
    assert_eq!(variables.history(id).unwrap()[0].value.expose_secret(), "c");
}

#[test]
fn a_version_cannot_be_restored_into_another_variable() {
    let (mut test, _, file) = TestVault::with_env_file();
    let mut variables = test.vault.variables();
    let a = variables.create(file.id, variable("A", "1")).unwrap().id;
    let b = variables.create(file.id, variable("B", "2")).unwrap().id;
    variables.update(a, 1, variable("A", "3")).unwrap();
    let version = variables.history(a).unwrap()[0].id;
    assert!(matches!(
        variables.restore(b, 1, version),
        Err(Error::NotFound)
    ));
}

#[test]
fn deleted_variable_keeps_its_value_only_in_history() {
    let (mut test, _, file) = TestVault::with_env_file();
    let value = "x".repeat(1000);
    let id = test
        .vault
        .variables()
        .create(file.id, variable("KEY", &value))
        .unwrap()
        .id;
    test.vault.variables().delete(id, 1).unwrap();

    let payload: i64 = test
        .raw()
        .query_row("SELECT length(payload) FROM variable", [], |row| row.get(0))
        .unwrap();
    assert!(payload < 1000, "the tombstone still holds the value");

    let mut variables = test.vault.variables();
    assert!(matches!(variables.get(id), Err(Error::NotFound)));
    assert!(matches!(variables.delete(id, 2), Err(Error::NotFound)));
    assert!(variables.list(file.id).unwrap().is_empty());
    let deleted = variables.list_deleted(file.id).unwrap();
    assert_eq!(deleted.len(), 1);
    assert_eq!((deleted[0].rev, deleted[0].key.as_str()), (2, "KEY"));

    let history = variables.history(id).unwrap();
    assert_eq!(history.len(), 1);
    let restored = variables.restore(id, 2, history[0].id).unwrap();
    assert_eq!(restored.rev, 3);
    assert_eq!(restored.data.value.expose_secret(), value);
    assert_eq!(variables.list(file.id).unwrap().len(), 1);
    assert_eq!(variables.history(id).unwrap().len(), 1);
}

#[test]
fn deleting_a_project_leaves_tombstones_for_everything_in_it() {
    let (mut test, project, file) = TestVault::with_env_file();
    let device = DeviceId::generate().unwrap();
    let id = test
        .vault
        .variables()
        .create(file.id, variable("KEY", "a"))
        .unwrap()
        .id;
    test.vault
        .locations()
        .set(project.id, device, r"C:\Projects\carrito")
        .unwrap();

    test.vault.projects().delete(project.id, 1).unwrap();

    assert!(test.vault.projects().list().unwrap().is_empty());
    assert!(matches!(
        test.vault.projects().get(project.id),
        Err(Error::NotFound)
    ));
    let remote = project.data.remote.as_deref().unwrap();
    assert!(
        test.vault
            .projects()
            .find_by_remote(remote)
            .unwrap()
            .is_empty()
    );
    assert!(test.vault.env_files().list(project.id).unwrap().is_empty());
    assert!(matches!(
        test.vault.variables().get(id),
        Err(Error::NotFound)
    ));
    assert!(test.vault.locations().list(device).unwrap().is_empty());
    for table in ["project", "env_file", "variable"] {
        let row: (i64, i64) = test
            .raw()
            .query_row(&format!("SELECT deleted, rev FROM {table}"), [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(row, (1, 2), "{table}");
    }

    let version = test.vault.variables().history(id).unwrap()[0].id;
    assert!(matches!(
        test.vault.variables().restore(id, 2, version),
        Err(Error::NotFound)
    ));
}

#[test]
fn children_need_a_live_parent() {
    let (mut test, project, file) = TestVault::with_env_file();
    let unknown = ProjectId::generate().unwrap();
    assert!(matches!(
        test.vault.env_files().create(unknown, env_file(".env")),
        Err(Error::NotFound)
    ));
    test.vault.env_files().delete(file.id, 1).unwrap();
    assert!(matches!(
        test.vault.variables().create(file.id, variable("K", "v")),
        Err(Error::NotFound)
    ));
    assert!(test.vault.projects().get(project.id).is_ok());
}

#[test]
fn locations_are_kept_per_device() {
    let (mut test, project, _) = TestVault::with_env_file();
    let (here, there) = (DeviceId::generate().unwrap(), DeviceId::generate().unwrap());
    let mut locations = test.vault.locations();
    locations.set(project.id, here, r"C:\old").unwrap();
    let current = locations.set(project.id, here, r"C:\new").unwrap();
    locations.set(project.id, there, r"D:\work").unwrap();

    assert_eq!(
        locations.list(here).unwrap(),
        std::slice::from_ref(&current)
    );
    assert_eq!(locations.get(project.id, here).unwrap(), Some(current));
    locations.remove(project.id, here).unwrap();
    assert_eq!(locations.get(project.id, here).unwrap(), None);
    assert!(locations.get(project.id, there).unwrap().is_some());
}

#[test]
fn every_change_is_audited_newest_first() {
    let (mut test, project, file) = TestVault::with_env_file();
    let id = test
        .vault
        .variables()
        .create(file.id, variable("KEY", "a"))
        .unwrap()
        .id;
    test.vault.variables().delete(id, 1).unwrap();
    let failed = test.vault.variables().delete(id, 2);
    assert!(failed.is_err());

    let events = test.vault.audit().recent(10).unwrap();
    let summary: Vec<_> = events.iter().map(|e| (e.action, e.object)).collect();
    assert_eq!(
        summary,
        [
            (AuditAction::Deleted, AuditObject::Variable(id)),
            (AuditAction::Created, AuditObject::Variable(id)),
            (AuditAction::Created, AuditObject::EnvFile(file.id)),
            (AuditAction::Created, AuditObject::Project(project.id)),
            (AuditAction::Created, AuditObject::Vault),
        ]
    );
    assert_eq!(test.vault.audit().recent(2).unwrap(), events[..2]);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(8))]

    #[test]
    fn any_variable_survives_a_reopen(
        rows in prop::collection::vec(
            (any::<String>(), any::<String>(), any::<Option<String>>(), any::<bool>()),
            1..8,
        ),
    ) {
        let (mut test, _, file) = TestVault::with_env_file();
        for (key, value, description, is_secret) in rows.clone() {
            test.vault
                .variables()
                .create(file.id, VariableData {
                    key,
                    value: SecretString::from(value),
                    description,
                    is_secret,
                })
                .unwrap();
        }
        let mut vault = test.vault.lock().unlock_with_recovery(&test.recovery).unwrap();
        let stored: Vec<_> = vault
            .variables()
            .list(file.id)
            .unwrap()
            .into_iter()
            .map(|v| (
                v.data.key,
                v.data.value.expose_secret().to_owned(),
                v.data.description,
                v.data.is_secret,
            ))
            .collect();
        prop_assert_eq!(stored, rows);
    }
}
