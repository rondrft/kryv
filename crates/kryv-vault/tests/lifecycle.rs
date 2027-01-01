#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{PASSWORD, TestVault, files, password, project, variable};
use kryv_vault::{DeviceId, Error, LockedVault, OldKey};
use rusqlite::Connection;
use rusqlite::config::DbConfig;
use secrecy::{ExposeSecret, SecretString};
use tempfile::TempDir;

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
    let old_key = test.vault.change_password(&new).unwrap();
    assert_eq!(old_key, OldKey::Erased);

    let failure = test.vault.lock().unlock(&password()).unwrap_err();
    assert!(matches!(failure.error, Error::InvalidCredentials));
    let mut vault = failure.vault.unlock(&new).unwrap();
    assert_eq!(vault.projects().list().unwrap().len(), 1);
    assert!(vault.lock().unlock_with_recovery(&test.recovery).is_ok());
}

/// Another program that is reading the vault keeps the write-ahead log from being emptied.
#[test]
fn an_old_key_that_stays_in_the_log_is_reported() {
    let mut test = TestVault::new();
    let header = "SELECT wrapped_vk FROM vault_header";
    let old: Vec<u8> = test.raw().query_row(header, [], |row| row.get(0)).unwrap();
    let log = test.path.with_extension("kryvdb-wal");
    let is_in = |path: &Path| {
        let content = fs::read(path).unwrap_or_default();
        content.windows(old.len()).any(|bytes| bytes == old)
    };
    let reader = test.raw();
    reader.execute_batch("BEGIN").unwrap();
    reader.query_row(header, [], |_| Ok(())).unwrap();

    let new = SecretString::from("another-fake-password");
    let old_key = test.vault.change_password(&new).unwrap();
    assert!(is_in(&log), "nothing stayed, so this test proves nothing");
    assert_eq!(old_key, OldKey::InLog);

    drop(reader);
    drop(test.vault);
    assert!(!is_in(&log) && !is_in(&test.path));
    LockedVault::open(&test.path).unwrap().unlock(&new).unwrap();
}

/// A reader that ends soon is waited for.
#[test]
fn changing_the_password_waits_for_other_readers() {
    let mut test = TestVault::new();
    let reader = test.raw();
    reader.execute_batch("BEGIN").unwrap();
    let count = "SELECT count(*) FROM vault_header";
    reader.query_row(count, [], |_| Ok(())).unwrap();
    let reading = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(2));
        drop(reader);
    });
    let new = SecretString::from("another-fake-password");
    let old_key = test.vault.change_password(&new).unwrap();
    assert_eq!(old_key, OldKey::Erased);
    reading.join().unwrap();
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

    let test = TestVault::new();
    drop(test.vault);
    let vault = fs::read(&test.path).unwrap();
    let with = |at: usize, number: u32| {
        let mut changed = vault.clone();
        changed[at..at + 4].copy_from_slice(&number.to_be_bytes());
        changed
    };
    let database = |sql: &str| {
        let path = dir.path().join("database");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(sql).unwrap();
        conn.close().unwrap();
        let content = fs::read(&path).unwrap();
        fs::remove_file(path).unwrap();
        content
    };
    let mut wrong_magic = vault.clone();
    wrong_magic[0] = b's';

    let not_vaults = [
        ("empty", Vec::new()),
        ("short text", b"fake vault.db".to_vec()),
        ("long text", b"not a database, only text\n".repeat(50)),
        ("cut header", vault[..99].to_vec()),
        ("wrong magic", wrong_magic),
        ("database", database("CREATE TABLE t (x)")),
        (
            "wal database",
            database("PRAGMA journal_mode = WAL; CREATE TABLE t (x)"),
        ),
        ("other application", with(68, 0x1234_5678)),
        ("unfinished vault", with(60, 0)),
    ];
    for (name, content) in not_vaults {
        // What a crash, or another program, may have left next to the file.
        for suffixes in [&[][..], &["-wal"], &["-wal", "-shm"], &["-journal"]] {
            // The version of an unfinished vault may be in its log, so SQLite has to read it.
            if name == "unfinished vault" && suffixes.contains(&"-wal") {
                continue;
            }
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("vault.db");
            fs::write(&path, &content).unwrap();
            for suffix in suffixes {
                fs::write(folder.path().join(format!("vault.db{suffix}")), "leftover").unwrap();
            }
            let before = files(folder.path());
            let opened = LockedVault::open(&path);
            assert!(
                matches!(opened, Err(Error::NotAVault)),
                "{name} {suffixes:?}"
            );
            assert!(files(folder.path()) == before, "{name} {suffixes:?}");
        }
    }
}

/// Vaults that earlier builds left without closing them: the last commit of phase 1, the last of
/// phase 2 and the first one that was installed. Each has two variables with fake values.
const UNCLOSED_VAULTS: [&str; 3] = ["phase-1", "phase-2", "phase-3"];

/// Also the last one before the vault key could change, which was synchronized and closed.
const OLD_VAULTS: [&str; 4] = ["phase-1", "phase-2", "phase-3", "phase-4"];

fn old_vault(name: &str) -> (TempDir, PathBuf) {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let folder = tempfile::tempdir().unwrap();
    for file in ["vault.db", "vault.db-wal"] {
        if fixture.join(file).exists() {
            fs::copy(fixture.join(file), folder.path().join(file)).unwrap();
        }
    }
    let path = folder.path().join("vault.db");
    (folder, path)
}

fn application_id(path: &Path) -> [u8; 4] {
    fs::read(path).unwrap()[68..72].try_into().unwrap()
}

fn old_values(path: &Path) -> Vec<String> {
    let mut vault = LockedVault::open(path)
        .unwrap()
        .unlock(&password())
        .unwrap();
    let project = vault.projects().list().unwrap().remove(0);
    assert_eq!(project.data.name, "shop");
    let file = vault.env_files().list(project.id).unwrap().remove(0);
    let variables = vault.variables().list(file.id).unwrap();
    let mut values: Vec<String> = variables
        .into_iter()
        .map(|it| format!("{}={}", it.data.key, it.data.value.expose_secret()))
        .collect();
    values.sort();
    values
}

#[test]
fn vaults_of_earlier_builds_open_and_gain_the_identifier() {
    for name in UNCLOSED_VAULTS {
        for was_closed in [false, true] {
            let (_folder, path) = old_vault(name);
            assert_eq!(application_id(&path), [0; 4]);
            if was_closed {
                // What closing them did.
                Connection::open(&path)
                    .unwrap()
                    .query_row("SELECT count(*) FROM vault_header", [], |_| Ok(()))
                    .unwrap();
                assert_eq!(&application_id(&path), b"KRYV");
            }
            for _ in 0..2 {
                assert_eq!(
                    old_values(&path),
                    ["KEY_0=fake-value-0", "KEY_1=fake-value-1"],
                    "{name}"
                );
                assert_eq!(&application_id(&path), b"KRYV", "{name}");
            }
        }
    }
}

#[test]
fn a_vault_that_was_synchronized_goes_on_where_it_was() {
    let (_folder, path) = old_vault("phase-4");
    let locked = LockedVault::open(&path).unwrap();
    let vault = locked.unlock(&password()).unwrap();
    let account = vault.sync_account().unwrap().unwrap();
    assert_eq!((account.generation, account.seq), (1, 1));
    assert!(!account.is_key_changed && !account.is_rotation_due);
    assert!(vault.rotation().unwrap().is_none());
    // What changed after the last time, and the value that it had.
    assert_eq!(vault.sync_overview().unwrap().pending, 2);
    vault.verify().unwrap();
}

#[test]
fn vaults_without_the_later_tables_gain_them() {
    let (_folder, path) = old_vault("phase-1");
    let open = || LockedVault::open(&path).unwrap();
    let mut vault = open().unlock(&password()).unwrap();
    let project = vault.projects().list().unwrap().remove(0);
    let file = vault.env_files().list(project.id).unwrap().remove(0);
    let device = DeviceId::generate().unwrap();

    assert_eq!(vault.file_states().get(file.id, device).unwrap(), None);
    vault.file_states().set(file.id, device, &[7; 32]).unwrap();
    assert!(vault.scan_roots().list().unwrap().is_empty());
    vault.verify().unwrap();

    let copy = path.with_file_name("copy.kryv");
    vault.export(&copy).unwrap();
    let copy = LockedVault::open(&copy).unwrap();
    copy.unlock(&password()).unwrap().verify().unwrap();

    drop(vault);
    let vault = open().unlock(&password()).unwrap();
    vault.verify().unwrap();
}

#[test]
fn files_that_only_resemble_an_old_vault_are_rejected_and_left_untouched() {
    type Change = fn(&mut Vec<u8>);
    let changes: [(&str, &str, Change); 8] = [
        ("longer file", "vault.db", |file| file.push(0)),
        ("shorter file", "vault.db", |file| file.truncate(4095)),
        ("page in use", "vault.db", |file| file[4000] = 1),
        ("other header", "vault.db", |file| file[63] = 1),
        ("no id in the log", "vault.db-wal", |log| {
            log[56 + 68..56 + 72].fill(0)
        }),
        ("other page first", "vault.db-wal", |log| log[35] = 2),
        ("page of an older log", "vault.db-wal", |log| log[40] ^= 1),
        ("empty log", "vault.db-wal", Vec::clear),
    ];
    for (name, file, change) in changes {
        let (folder, path) = old_vault("phase-3");
        let target = folder.path().join(file);
        let mut content = fs::read(&target).unwrap();
        change(&mut content);
        fs::write(&target, content).unwrap();
        let before = files(folder.path());
        assert!(
            matches!(LockedVault::open(&path), Err(Error::NotAVault)),
            "{name}"
        );
        assert!(files(folder.path()) == before, "{name}");
    }
}

#[test]
fn an_old_vault_with_another_schema_is_rejected_and_left_untouched() {
    for name in UNCLOSED_VAULTS {
        for change in [
            "CREATE TABLE extra (x)",
            "CREATE TRIGGER t AFTER INSERT ON project BEGIN SELECT 1; END",
            "DROP TABLE project_location",
        ] {
            let (_folder, path) = old_vault(name);
            let raw = Connection::open(&path).unwrap();
            raw.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
                .unwrap();
            raw.execute_batch(change).unwrap();
            drop(raw);
            assert_eq!(application_id(&path), [0; 4]);
            let log = path.with_extension("db-wal");
            let before = (fs::read(&path).unwrap(), fs::read(&log).unwrap());
            assert!(
                matches!(LockedVault::open(&path), Err(Error::NotAVault)),
                "{name} {change}"
            );
            assert!(
                (fs::read(&path).unwrap(), fs::read(&log).unwrap()) == before,
                "{name} {change}"
            );
        }
    }
}

#[test]
fn a_vault_interrupted_right_after_its_creation_still_opens() {
    let test = TestVault::new();
    // While it is open, everything but the first page is only in the log.
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("vault.db");
    fs::copy(&test.path, &path).unwrap();
    let log = test.path.with_extension("kryvdb-wal");
    fs::copy(log, folder.path().join("vault.db-wal")).unwrap();
    assert_eq!(fs::read(&path).unwrap()[60..64], [0; 4]);
    let locked = LockedVault::open(&path).unwrap();
    locked.unlock(&password()).unwrap();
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

            let content = || {
                let mut files = files(test.dir.path());
                // An index of the log, which SQLite may build again.
                if let Some(index) = files.get_mut(&path.with_extension("kryvdb-shm")) {
                    index.clear();
                }
                files
            };
            let before = content();
            let opened = LockedVault::open(&path);
            assert!(matches!(opened, Err(Error::UnsupportedVersion)), "{change}");
            assert!(content() == before, "{change} {has_pending_log}");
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

#[test]
fn an_upgrade_cut_at_any_point_loses_nothing() {
    for name in OLD_VAULTS {
        let (folder, path) = old_vault(name);
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
            .unwrap();
        drop(conn);
        let closed = fs::read(&path).unwrap();

        // The same upgrade, without moving the log into the file at the end.
        let keeper = Connection::open(&path).unwrap();
        keeper
            .query_row("SELECT count(*) FROM vault_header", [], |_| Ok(()))
            .unwrap();
        drop(LockedVault::open(&path).unwrap());
        let log = fs::read(folder.path().join("vault.db-wal")).unwrap();
        assert!(!log.is_empty(), "{name}");
        assert!(fs::read(&path).unwrap() == closed, "{name}");
        drop(keeper);

        // Around the end of every page of the log, and in the middle.
        let ends = (0..).map(|page| 32 + page * 4120);
        let ends = ends.take_while(|end| *end <= log.len());
        let cuts = ends.flat_map(|end| [end.saturating_sub(1), end, end + 2000]);
        for cut in cuts.chain([0, 31]).filter(|cut| *cut <= log.len()) {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("vault.db");
            fs::write(&path, &closed).unwrap();
            fs::write(folder.path().join("vault.db-wal"), &log[..cut]).unwrap();
            assert_eq!(
                old_values(&path),
                ["KEY_0=fake-value-0", "KEY_1=fake-value-1"],
                "{name} {cut}"
            );
            let raw = Connection::open(&path).unwrap();
            let version: i64 = raw
                .pragma_query_value(None, "user_version", |row| row.get(0))
                .unwrap();
            assert_eq!(version, 5, "{name} {cut}");
        }
    }
}

#[test]
fn an_upgrade_that_fails_changes_nothing() {
    // A full disk, or anything else that stops it after some of the statements.
    for name in OLD_VAULTS {
        let (_folder, path) = old_vault(name);
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
            .unwrap();
        let dump = |conn: &Connection| -> (i64, String) {
            let version = conn
                .pragma_query_value(None, "user_version", |row| row.get(0))
                .unwrap();
            let schema = conn
                .query_row(
                    "SELECT group_concat(name || sql) FROM sqlite_schema",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            (version, schema)
        };
        let before = dump(&conn);
        // Another program that is writing.
        conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(LockedVault::open(&path).is_err(), "{name}");
        conn.execute_batch("ROLLBACK").unwrap();
        assert_eq!(dump(&conn), before, "{name}");
        drop(conn);

        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions.clone()).unwrap();
        let content = fs::read(&path).unwrap();
        assert!(LockedVault::open(&path).is_err(), "{name}");
        assert!(fs::read(&path).unwrap() == content, "{name}");
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        // Outside Windows, SQLite gives the permissions of the vault to the files that it creates next to it.
        for suffix in ["", "-wal", "-shm"] {
            let file = path.with_file_name(format!("vault.db{suffix}"));
            if file.exists() {
                fs::set_permissions(file, permissions.clone()).unwrap();
            }
        }
        assert_eq!(old_values(&path).len(), 2, "{name}");
    }
}

#[test]
fn a_partly_upgraded_vault_is_finished_and_a_forged_one_is_refused() {
    let closed = |name: &str, change: &str| {
        let (folder, path) = old_vault(name);
        Connection::open(&path)
            .unwrap()
            .execute_batch(change)
            .unwrap();
        (folder, path)
    };
    let table = "CREATE TABLE scan_root (\n    id BLOB PRIMARY KEY,\n    payload BLOB NOT NULL\n)";
    let (_folder, path) = closed("phase-1", table);
    assert_eq!(old_values(&path).len(), 2);

    for change in [
        "CREATE VIEW scan_root AS SELECT 1 AS id, 2 AS payload",
        "CREATE TABLE scan_root (id, payload, extra)",
        "CREATE TRIGGER x AFTER INSERT ON project BEGIN DELETE FROM variable; END",
    ] {
        let (_folder, path) = closed("phase-1", change);
        let before = fs::read(&path).unwrap();
        assert!(LockedVault::open(&path).is_err(), "{change}");
        assert!(fs::read(&path).unwrap() == before, "{change}");
    }

    // Saying that it is older makes the upgrades run again, unless it has what it should not have.
    for version in [1, 2, 3, 4] {
        let (_folder, path) = old_vault("phase-3");
        let raw = Connection::open(&path).unwrap();
        raw.pragma_update(None, "user_version", version).unwrap();
        drop(raw);
        assert_eq!(old_values(&path).len(), 2, "{version}");
        let raw = Connection::open(&path).unwrap();
        raw.pragma_update(None, "user_version", version).unwrap();
        raw.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
            .unwrap();
        drop(raw);
        let before = fs::read(&path).unwrap();
        assert!(LockedVault::open(&path).is_err(), "{version}");
        assert!(fs::read(&path).unwrap() == before, "{version}");
    }
}

fn has_partial(folder: &TempDir) -> bool {
    let mut files = fs::read_dir(folder.path()).unwrap();
    files.any(|file| {
        let name = file.unwrap().file_name();
        name.to_string_lossy().contains(".partial")
    })
}

#[test]
fn an_upgrade_that_fails_leaves_no_copy() {
    let (folder, path) = old_vault("phase-3");
    let copy = folder.path().join("before.db");
    // Another program that is writing.
    let other = Connection::open(&path).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(LockedVault::open_keeping_copy(&path, |_| copy.clone()).is_err());
    assert!(!copy.exists() && !has_partial(&folder));
    drop(other);
    drop(LockedVault::open_keeping_copy(&path, |_| copy.clone()).unwrap());
    assert!(copy.exists());
}

#[test]
fn programs_that_upgrade_at_the_same_time_do_not_collide() {
    // The first one was never closed, so that everything is in its log, and the second one was.
    for name in ["phase-3", "phase-4"].repeat(5) {
        let (folder, path) = old_vault(name);
        let start = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for i in 0..8 {
                let (start, path) = (&start, &path);
                let copy = folder.path().join(format!("before-{i}.db"));
                scope.spawn(move || {
                    start.wait();
                    drop(LockedVault::open_keeping_copy(path, |_| copy).unwrap());
                });
            }
        });
        assert!(!has_partial(&folder));
    }
}

#[test]
fn an_upgrade_keeps_a_copy_of_the_vault_as_it_was() {
    for name in OLD_VAULTS {
        let (folder, path) = old_vault(name);
        let copy = folder.path().join("before.db");
        let name_copy = |version| {
            assert_eq!(version, 5);
            copy.clone()
        };
        drop(LockedVault::open_keeping_copy(&path, name_copy).unwrap());
        assert!(!has_partial(&folder));
        let version = |path: &Path| -> i64 {
            let raw = Connection::open(path).unwrap();
            raw.pragma_query_value(None, "user_version", |row| row.get(0))
                .unwrap()
        };
        assert!(version(&copy) < 5, "{name}");
        assert_eq!(version(&path), 5, "{name}");
        assert_eq!(old_values(&copy), old_values(&path), "{name}");
        // The next time there is nothing to keep.
        drop(LockedVault::open_keeping_copy(&path, |_| panic!("a second copy")).unwrap());

        // Without the copy there is no upgrade.
        let (_folder, path) = old_vault(name);
        let nowhere = path.with_file_name("missing").join("before.db");
        assert!(LockedVault::open_keeping_copy(&path, |_| nowhere).is_err());
        let raw = Connection::open(&path).unwrap();
        let version: i64 = raw
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert!(version < 5, "{name}");
    }
}
