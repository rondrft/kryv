#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use common::{TestVault, env_file, password, project, variable};
use kryv_vault::{DeviceId, Error, LockedVault, Result, Vault};

fn assert_integrity<T>(result: Result<T>, table: &str, change: &str) {
    match result {
        Err(Error::Integrity { table: reported }) => assert_eq!(reported, table, "{change}"),
        Err(error) => panic!("unexpected error after {change}: {error}"),
        Ok(_) => panic!("not detected: {change}"),
    }
}

/// Reads every record of the given table the way the application would.
fn read(vault: &mut Vault, table: &str, device: DeviceId, ids: &Ids) -> Result<()> {
    match table {
        "project" => vault.projects().list().map(drop),
        "env_file" => vault.env_files().get(ids.file).map(drop),
        "variable" => vault.variables().get(ids.variable).map(drop),
        "variable_version" => vault.variables().history(ids.variable).map(drop),
        "project_location" => vault.locations().get(ids.project, device).map(drop),
        "env_file_state" => vault.file_states().get(ids.file, device).map(drop),
        "scan_root" => vault.scan_roots().list().map(drop),
        "audit_event" => vault.audit().recent(100).map(drop),
        _ => unreachable!(),
    }
}

struct Ids {
    project: kryv_vault::ProjectId,
    file: kryv_vault::EnvFileId,
    variable: kryv_vault::VariableId,
}

#[test]
fn every_stored_column_is_authenticated() {
    let (mut test, project, file) = TestVault::with_env_file();
    let device = DeviceId::generate().unwrap();
    let variable_id = test
        .vault
        .variables()
        .create(file.id, variable("KEY", "a"))
        .unwrap()
        .id;
    test.vault
        .variables()
        .update(variable_id, 1, variable("KEY", "b"))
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
    let ids = Ids {
        project: project.id,
        file: file.id,
        variable: variable_id,
    };

    // Overwrites part of the nonce, the ciphertext and the tag respectively.
    let flip_nonce = "payload = CAST(x'00000000' || substr(payload, 5) AS BLOB)";
    let flip_body =
        "payload = CAST(substr(payload, 1, 24) || x'00000000' || substr(payload, 29) AS BLOB)";
    let flip_tag = "payload = CAST(substr(payload, 1, length(payload) - 4) || x'00000000' AS BLOB)";
    let truncate = "payload = substr(payload, 1, length(payload) - 1)";
    let payload = [flip_nonce, flip_body, flip_tag, truncate, "payload = x''"];

    let columns: [(&str, &[&str]); 8] = [
        (
            "project",
            &[
                "remote_idx = NULL",
                "remote_idx = root_commit_idx",
                "root_commit_idx = NULL",
                "rev = rev + 1",
                "updated_at = updated_at + 1",
                "deleted = 1",
                "deleted = 2",
            ],
        ),
        (
            "env_file",
            &[
                "rev = rev + 1",
                "updated_at = updated_at + 1",
                "deleted = 1",
            ],
        ),
        (
            "variable",
            &[
                "rev = rev - 1",
                "updated_at = updated_at + 1",
                "deleted = 1",
            ],
        ),
        ("variable_version", &["changed_at = changed_at + 1"]),
        ("project_location", &["last_seen = last_seen + 1"]),
        ("env_file_state", &["written_at = written_at + 1"]),
        ("scan_root", &["id = randomblob(16)"]),
        ("audit_event", &["at = at + 1", "id = id + 100"]),
    ];

    let raw = test.raw();
    for (table, changes) in columns {
        read(&mut test.vault, table, device, &ids).unwrap();
        for change in payload.iter().chain(changes) {
            raw.execute_batch(&format!(
                "CREATE TEMP TABLE backup AS SELECT * FROM main.{table};
                 UPDATE main.{table} SET {change};"
            ))
            .unwrap();
            let result = read(&mut test.vault, table, device, &ids);
            assert_integrity(result, table, &format!("{table}: {change}"));
            raw.execute_batch(&format!(
                "PRAGMA foreign_keys = OFF;
                 DELETE FROM main.{table};
                 INSERT INTO main.{table} SELECT * FROM backup;
                 DROP TABLE backup;"
            ))
            .unwrap();
        }
        read(&mut test.vault, table, device, &ids).unwrap();
    }
}

#[test]
fn records_cannot_be_moved_or_swapped() {
    let (mut test, project, file) = TestVault::with_env_file();
    let other = test
        .vault
        .env_files()
        .create(project.id, env_file(".env.production"))
        .unwrap();
    let mut variables = test.vault.variables();
    let a = variables.create(file.id, variable("A", "1")).unwrap();
    let b = variables.create(file.id, variable("B", "2")).unwrap();

    let raw = test.raw();
    raw.execute(
        "UPDATE variable SET env_file_id = ?1 WHERE id = ?2",
        (other.id, a.id),
    )
    .unwrap();
    let result = test.vault.variables().list(other.id);
    assert_integrity(result, "variable", "moving to another env file");
    raw.execute(
        "UPDATE variable SET env_file_id = ?1 WHERE id = ?2",
        (file.id, a.id),
    )
    .unwrap();
    assert!(test.vault.variables().get(a.id).is_ok());

    raw.execute(
        "UPDATE variable SET payload = (SELECT payload FROM variable WHERE id = ?1),
                             updated_at = (SELECT updated_at FROM variable WHERE id = ?1)
         WHERE id = ?2",
        (a.id, b.id),
    )
    .unwrap();
    assert!(test.vault.variables().get(a.id).is_ok());
    assert_integrity(
        test.vault.variables().get(b.id),
        "variable",
        "copying a payload",
    );
}

#[test]
fn a_deleted_record_cannot_be_revived() {
    let mut test = TestVault::new();
    let stored = test.vault.projects().create(project("Carrito")).unwrap();
    test.vault.projects().delete(stored.id, 1).unwrap();
    test.raw()
        .execute_batch("UPDATE project SET deleted = 0")
        .unwrap();
    assert_integrity(test.vault.projects().list(), "project", "reviving");
}

#[test]
fn header_changes_prevent_unlocking() {
    for change in [
        // One more Argon2 pass, or another salt: both valid on their own.
        "kdf_params = CAST(substr(kdf_params, 1, 6) || x'04' || substr(kdf_params, 8) AS BLOB)",
        "kdf_params = CAST(substr(kdf_params, 1, 14) || zeroblob(16) AS BLOB)",
        // Below the accepted floor.
        "kdf_params = CAST(substr(kdf_params, 1, 6) || x'01' || substr(kdf_params, 8) AS BLOB)",
        "wrapped_vk = recovery_wrapped_vk",
        "wrapped_vk = CAST(substr(wrapped_vk, 1, 69) || x'00000000' AS BLOB)",
        "wrapped_vk = x''",
    ] {
        let test = TestVault::new();
        let TestVault {
            vault,
            path,
            recovery,
            dir: _dir,
        } = test;
        drop(vault);
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute_batch(&format!("UPDATE vault_header SET {change}"))
            .unwrap();
        let locked = LockedVault::open(&path).unwrap();
        let failure = locked.unlock(&password()).err();
        let failure = failure.unwrap_or_else(|| panic!("unlocked after {change}"));
        // The recovery wrap is independent of the password one.
        assert!(failure.vault.unlock_with_recovery(&recovery).is_ok());
    }
}

#[test]
fn a_vault_with_added_objects_is_rejected_and_left_untouched() {
    for change in [
        // The old password would still open the vault after changing it.
        "CREATE TRIGGER t BEFORE UPDATE ON vault_header BEGIN SELECT RAISE(IGNORE); END",
        // New values would be lost without any error.
        "CREATE TRIGGER t BEFORE INSERT ON variable BEGIN SELECT RAISE(IGNORE); END",
        "CREATE VIEW v AS SELECT 1",
        "CREATE TABLE extra (x)",
        // Reading the header would never end.
        "ALTER TABLE vault_header RENAME TO old_header;
         CREATE VIEW vault_header AS
         WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c)
         SELECT x AS id, 1 AS format_version, x'' AS kdf_params, x'' AS wrapped_vk,
                x'' AS recovery_wrapped_vk FROM c WHERE x < 0",
    ] {
        let TestVault {
            vault,
            path,
            dir: _dir,
            ..
        } = TestVault::new();
        drop(vault);
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute_batch(change).unwrap();
        drop(raw);
        let before = std::fs::read(&path).unwrap();
        assert_integrity(LockedVault::open(&path), "schema", change);
        assert!(std::fs::read(&path).unwrap() == before, "{change}");
    }
}
