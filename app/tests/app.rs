#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::fs;
use std::time::{Duration, Instant};

use common::{PASSWORD, machine, password, unlocked};
use kryv_app::input::{Mode, Proof, Secret};
use kryv_app::{Event, Kind};
use secrecy::ExposeSecret;

const LONG: Duration = Duration::from_secs(600);

#[test]
fn the_vault_locks_itself_without_any_window() {
    let machine = unlocked(Duration::from_secs(2));
    let start = Instant::now();
    assert!(!machine.store.is_empty());
    // Refreshing the screen is not activity.
    assert!(machine.app.list_projects().unwrap().is_empty());
    let event = machine.events.recv_timeout(Duration::from_secs(10));
    assert_eq!(event.unwrap(), Event::Locked);
    assert!(start.elapsed() >= Duration::from_secs(1));
    assert!(machine.store.is_empty(), "the session key is still there");
    assert!(!machine.dir.path().join("home/session").exists());
    let error = machine.app.list_projects().unwrap_err();
    assert_eq!(error.kind, Kind::Locked);
}

#[test]
fn activity_postpones_the_lock() {
    let machine = unlocked(Duration::from_secs(3));
    for _ in 0..4 {
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(machine.app.touch().unwrap(), 3);
    }
    assert!(machine.events.try_recv().is_err());
    let event = machine.events.recv_timeout(Duration::from_secs(10));
    assert_eq!(event.unwrap(), Event::Locked);
}

#[test]
fn the_recovery_key_allows_one_password_change_without_asking_again() {
    let machine = machine(LONG);
    let key = machine.app.create_vault(&PASSWORD.into()).unwrap();
    let new = "fake walnut harbour violin".into();
    let recent = || machine.app.change_password(Proof::RecentRecovery, &new);
    assert_eq!(recent().unwrap_err().kind, Kind::Invalid);

    let wrong = machine
        .app
        .unlock(Proof::Recovery(Secret("nonsense".into())));
    assert_eq!(wrong.unwrap_err().kind, Kind::Credentials);
    machine.app.unlock(Proof::Recovery(Secret(key))).unwrap();
    assert!(recent().unwrap());
    assert_eq!(recent().unwrap_err().kind, Kind::Invalid);
    machine.app.lock().unwrap();
    let old = machine.app.unlock(password(PASSWORD));
    assert_eq!(old.unwrap_err().kind, Kind::Credentials);
    machine.app.unlock(password(new.expose_secret())).unwrap();
}

#[test]
fn saving_stores_only_what_was_reviewed() {
    let machine = unlocked(LONG);
    let folder = machine.clone_to("shop");
    fs::write(folder.join(".env"), "A=fake-1\n").unwrap();
    machine.app.add_folder(&folder).unwrap();
    let id = machine.app.list_projects().unwrap().remove(0).id;
    assert_eq!(
        machine.app.save_to_vault(&id).unwrap_err().kind,
        Kind::Stale
    );

    let changes = machine.app.preview_save(&id, false).unwrap();
    assert_eq!(changes[0].added, ["A"]);
    fs::write(folder.join(".env"), "A=fake-2\n").unwrap();
    assert_eq!(
        machine.app.save_to_vault(&id).unwrap_err().kind,
        Kind::Stale
    );
    machine.app.preview_save(&id, false).unwrap();
    machine.app.save_to_vault(&id).unwrap();

    let detail = machine.app.project_detail(&id).unwrap();
    assert!(!format!("{detail:?}").contains("fake-2"));
    let value = machine.app.reveal_value(&detail.files[0].variables[0].id);
    assert_eq!(value.unwrap().expose_secret(), "fake-2");

    fs::write(folder.join(".env"), "A=fake-3\n").unwrap();
    let error = machine.app.write_files(&id, false).unwrap_err();
    assert_eq!(error.kind, Kind::DiskChanged);
    assert_eq!(error.details, [".env: A"]);
    assert_eq!(machine.app.write_files(&id, true).unwrap(), 1);
    machine.app.set_delivery(&id, Mode::Run).unwrap();
}

#[test]
fn a_clone_is_announced_once_and_written_only_when_accepted() {
    let machine = unlocked(LONG);
    let old = machine.clone_to("old/shop");
    fs::write(old.join(".env"), "A=1\n").unwrap();
    machine.app.add_folder(&old).unwrap();
    let id = machine.app.list_projects().unwrap().remove(0).id;
    machine.app.preview_save(&id, false).unwrap();
    machine.app.save_to_vault(&id).unwrap();
    let work = machine.dir.path().join("work");
    fs::create_dir(&work).unwrap();
    machine.app.watch_folder(&work).unwrap();

    fs::remove_dir_all(&old).unwrap();
    let clone = machine.clone_to("work/shop");
    let detected = |wait| {
        let until = Instant::now() + wait;
        while let Ok(event) = machine.events.recv_timeout(until - Instant::now()) {
            if let Event::Detected(names) = event {
                return Some(names);
            }
        }
        None
    };
    assert_eq!(detected(Duration::from_secs(10)).unwrap(), ["shop"]);
    let detection = machine.app.detections().unwrap().remove(0);
    assert_eq!(detection.files, [".env"]);
    assert!(!clone.join(".env").exists(), "written without asking");
    fs::write(clone.join("package.json"), "{}").unwrap();
    assert!(detected(Duration::from_secs(2)).is_none());

    let token = detection.folder.token;
    assert_eq!(machine.app.accept_detection(&id, token).unwrap(), 1);
    assert!(clone.join(".env").exists());
    assert!(machine.app.detections().unwrap().is_empty());
}

#[test]
fn a_backup_is_restored_on_another_machine() {
    let first = unlocked(LONG);
    let folder = first.clone_to("shop");
    fs::write(folder.join(".env"), "A=1\n").unwrap();
    first.app.add_folder(&folder).unwrap();
    let id = first.app.list_projects().unwrap().remove(0).id;
    first.app.preview_save(&id, false).unwrap();
    first.app.save_to_vault(&id).unwrap();
    let backup = first.dir.path().join("backup.kryv");
    first.app.export_backup(&backup).unwrap();

    let second = machine(LONG);
    let proof = password(PASSWORD);
    let error = second.app.restore_backup(&proof, false).unwrap_err();
    assert_eq!(error.kind, Kind::Invalid);
    assert_eq!(second.app.choose_backup(backup), "backup.kryv");
    let error = second.app.restore_backup(&password("fake wrong"), false);
    assert_eq!(error.unwrap_err().kind, Kind::Credentials);
    assert_eq!(second.app.restore_backup(&proof, false).unwrap(), 1);
    assert!(second.app.restore_matches().unwrap()[0].folders.is_empty());

    let clone = second.clone_to("work/shop");
    second.app.watch_folder(clone.parent().unwrap()).unwrap();
    let matches = second.app.restore_matches().unwrap();
    let [found] = matches[0].folders.as_slice() else {
        panic!("{matches:?}");
    };
    assert_eq!(found.signal, "remote");
    let loaded = second.app.load_projects(&[(id, found.token)]).unwrap();
    assert_eq!(loaded[0].error, None);
    assert!(clone.join(".env").exists());
}

#[test]
fn a_vault_from_a_newer_version_is_reported_and_left_untouched() {
    let machine = unlocked(LONG);
    machine.app.lock().unwrap();
    let path = machine.dir.path().join("home/vault.db");
    let mut vault = fs::read(&path).unwrap();
    // The schema version, as every SQLite file stores it.
    vault[60..64].copy_from_slice(&1000u32.to_be_bytes());
    fs::write(&path, &vault).unwrap();

    let errors = [
        machine.app.vault_state().unwrap_err(),
        machine.app.unlock(password(PASSWORD)).unwrap_err(),
    ];
    for error in errors {
        assert_eq!(error.kind, Kind::NewerVault);
        assert!(error.message.contains("newer version of Kryv"));
    }
    assert!(fs::read(&path).unwrap() == vault);
}

#[test]
fn a_file_that_is_not_a_vault_is_reported_and_nothing_is_created() {
    let machine = machine(LONG);
    let home = machine.dir.path().join("home");
    fs::create_dir(&home).unwrap();
    let files = [
        ("vault.db", "fake vault.db"),
        ("vault.db-wal", "fake log"),
        ("session", "fake session"),
    ];
    for (name, text) in files {
        fs::write(home.join(name), text).unwrap();
    }

    let errors = [
        machine.app.vault_state().unwrap_err(),
        machine.app.unlock(password(PASSWORD)).unwrap_err(),
    ];
    for error in errors {
        assert_eq!(error.kind, Kind::NotAVault);
        assert!(error.message.contains("not a Kryv vault"));
    }
    for (name, text) in files {
        assert_eq!(fs::read_to_string(home.join(name)).unwrap(), text);
    }
    assert_eq!(fs::read_dir(&home).unwrap().count(), files.len());
}
