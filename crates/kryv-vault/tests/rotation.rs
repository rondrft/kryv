//! Changing the vault key: whoever has the previous one cannot read what comes next, and nobody loses
//! anything on the way.

#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::collections::HashSet;

use common::device::{Device, account, devices};
use common::server::Server;
use common::{password, project, variable};
use kryv_crypto::{KdfParams, RecoveryKey, SecretKey, ServerKeys};
use kryv_vault::{
    Adoption, Distrust, Error, LockedVault, NewSecrets, ProjectId, Received, Result, Swap,
};
use proptest::prelude::*;
use secrecy::{ExposeSecret, SecretString};

fn floor() -> KdfParams {
    KdfParams::floor().unwrap()
}

fn next_password() -> SecretString {
    SecretString::from("not-a-real-password-either")
}

/// Sends everything again under the next key.
fn upload(device: &mut Device) -> (Server, Swap) {
    let mut staged = Server::default();
    let mut upload = device.vault.begin_upload().unwrap();
    while let Some(batch) = device.vault.next_upload(&mut upload).unwrap() {
        assert!(staged.push(&batch));
        upload.accept(batch);
    }
    (staged, device.vault.finish_upload(upload).unwrap())
}

fn receive(device: &mut Device, mut adoption: Adoption, server: &Server) -> Result<Received> {
    loop {
        let page = server.page(adoption.incoming.seq());
        if !device.vault.receive(&mut adoption.incoming, page)? {
            break;
        }
    }
    let account = device.vault.sync_account()?.unwrap();
    let (generation, version) = (account.generation + 1, account.keys_version + 1);
    let (received, _) = device
        .vault
        .finish_adoption(adoption, generation, version)?;
    Ok(received)
}

/// The whole change, in the device that starts it.
fn rotate(device: &mut Device, server: &mut Server) -> NewSecrets {
    device.sync(server);
    let secrets = device
        .vault
        .prepare_rotation_with_params(&password(), &floor())
        .unwrap();
    device.vault.confirm_rotation().unwrap();
    let (staged, swap) = upload(device);
    assert!(server.swap(staged, &swap));
    let adoption = device.vault.adopt_own().unwrap();
    receive(device, adoption, server).unwrap();
    secrets
}

fn adopt(device: &mut Device, server: &Server, secrets: &NewSecrets) -> Result<Received> {
    let keys = ServerKeys::from_bytes(&server.contents).unwrap();
    let secret_key = SecretKey::parse(secrets.secret_key.expose_secret()).unwrap();
    let adoption =
        device
            .vault
            .adopt_with_params(&keys, &password(), Some(&secret_key), &floor())?;
    receive(device, adoption, server)
}

/// Everything that the vault holds, with what the user does not see.
fn everything(device: &mut Device) -> Vec<String> {
    let mut lines = Vec::new();
    let vault = &mut device.vault;
    let mut projects = vault.projects().list().unwrap();
    projects.extend(vault.projects().list_deleted().unwrap());
    for project in projects {
        lines.push(format!("{project:?}"));
        for file in vault.env_files().list(project.id).unwrap() {
            lines.push(format!("{file:?}"));
            for it in vault.variables().list(file.id).unwrap() {
                let value = it.data.value.expose_secret();
                lines.push(format!("{} {} {} {value}", it.id, it.rev, it.updated_at));
                for old in vault.variables().history(it.id).unwrap() {
                    let value = old.value.expose_secret();
                    lines.push(format!("{} {} {value}", old.id, old.changed_at));
                }
            }
        }
    }
    lines
}

fn with_history(device: &mut Device) -> (ProjectId, kryv_vault::EnvFileId) {
    let (id, file) = device.project("Carrito");
    let variable = device.add(file, "KEY", "fake-1");
    device.set(variable, "KEY", "fake-2");
    device.add(file, "OTHER", "fake-3");
    let gone = device.vault.projects().create(project("Gone")).unwrap();
    device.vault.projects().delete(gone.id, gone.rev).unwrap();
    (id, file)
}

#[test]
fn the_device_that_was_left_out_reads_nothing_new() {
    let [mut one, mut two, mut stolen] = devices();
    let mut server = Server::default();
    let (_, file) = with_history(&mut one);
    one.sync(&mut server);
    two.sync(&mut server);
    stolen.sync(&mut server);
    let secrets = rotate(&mut one, &mut server);
    one.add(file, "NEW", "fake-after");
    one.sync(&mut server);

    // It has everything that the server has, the previous key, the password and what it could guess.
    let keys = ServerKeys::from_bytes(&server.contents).unwrap();
    for key in [None, Some(SecretKey::generate().unwrap())] {
        assert!(keys.open(&password(), key.as_ref(), &[1; 16]).is_err());
    }
    assert!(
        keys.open_with_recovery(&RecoveryKey::generate().unwrap())
            .is_err()
    );
    let mut incoming = stolen.vault.begin_receiving().unwrap();
    let mut page = server.page(0);
    page.seq = 100;
    assert!(stolen.vault.receive(&mut incoming, page).is_err());
    let raw = rusqlite::Connection::open(stolen.path()).unwrap();
    let old: Vec<u8> = raw
        .query_row("SELECT payload FROM variable LIMIT 1", [], |row| row.get(0))
        .unwrap();
    assert!(
        !server
            .records
            .values()
            .any(|it| it.payload.as_ref() == Some(&old))
    );

    // Nothing says that they are the same records.
    let before = stolen.vault.next_batch(&HashSet::new()).unwrap();
    assert!(before.is_none());

    adopt(&mut two, &server, &secrets).unwrap();
    assert_eq!(two.content(), one.content());
    assert_eq!(two.content().len(), 3);
}

/// The key that the stolen device has does not open the file of the others either.
#[test]
fn the_previous_key_does_not_open_the_file_any_more() {
    let [mut one, stolen] = devices();
    let mut server = Server::default();
    with_history(&mut one);
    let secrets = rotate(&mut one, &mut server);
    // The header of the stolen vault, which its owner can open, in the file of the other one.
    let raw = rusqlite::Connection::open(one.path()).unwrap();
    raw.execute("ATTACH ?1 AS stolen", [stolen.path().to_str().unwrap()])
        .unwrap();
    let locked = LockedVault::open(&one.path()).unwrap();
    let recovery = RecoveryKey::parse(secrets.recovery_key.expose_secret()).unwrap();
    locked.unlock_with_recovery(&recovery).unwrap();
    raw.execute_batch(
        "UPDATE vault_header SET
             kdf_params = (SELECT kdf_params FROM stolen.vault_header),
             wrapped_vk = (SELECT wrapped_vk FROM stolen.vault_header)",
    )
    .unwrap();
    let locked = LockedVault::open(&one.path()).unwrap();
    let mut opened = locked.unlock(&password()).unwrap();
    assert!(matches!(opened.verify(), Err(Error::Integrity { .. })));
    assert!(opened.projects().list().is_err());
    assert!(opened.audit().recent(100).is_err());
    assert!(opened.sync_account().is_err());
}

#[test]
fn nothing_is_lost_and_everything_can_be_found() {
    let [mut one] = devices();
    let mut server = Server::default();
    let (id, _) = with_history(&mut one);
    let device = kryv_vault::DeviceId::generate().unwrap();
    one.vault.locations().set(id, device, "C:/code").unwrap();
    one.vault.scan_roots().set("C:/code", 2).unwrap();
    let mut data = one.vault.projects().get(id).unwrap().data;
    data.remote = Some("git.example/acme/shop".into());
    one.vault.projects().update(id, 1, data).unwrap();
    one.sync(&mut server);
    let before = everything(&mut one);
    let events = one.vault.audit().recent(1000).unwrap();
    rotate(&mut one, &mut server);
    assert_eq!(everything(&mut one), before);
    assert_eq!(one.vault.audit().recent(1000).unwrap()[1..], events);
    let location = one.vault.locations().get(id, device).unwrap().unwrap();
    assert_eq!(location.path, "C:/code");
    assert_eq!(one.vault.scan_roots().list().unwrap().len(), 1);
    let found = one.vault.projects().find_by_remote("git.example/acme/shop");
    assert_eq!(found.unwrap().len(), 1);
    // There is nothing to send, and it goes on as always.
    assert_eq!(one.vault.sync_overview().unwrap().pending, 0);
    let links = server.links.len();
    one.sync(&mut server);
    assert_eq!(server.links.len(), links);
    // And it can be done again.
    rotate(&mut one, &mut server);
    assert_eq!(everything(&mut one), before);
}

#[test]
fn what_changed_in_the_meantime_is_neither_lost_nor_a_conflict() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    let (_, file) = one.project("Carrito");
    let id = one.add(file, "KEY", "before");
    let kept = one.add(file, "OTHER", "before");
    let removed = one.add(file, "REMOVED", "before");
    one.sync(&mut server);
    two.sync(&mut server);
    let secrets = one
        .vault
        .prepare_rotation_with_params(&password(), &floor())
        .unwrap();
    one.vault.confirm_rotation().unwrap();
    let (staged, swap) = upload(&mut one);
    one.set(id, "KEY", "while it was being sent");
    one.add(file, "ANOTHER", "one");
    assert!(server.swap(staged, &swap));
    two.set(kept, "OTHER", "there");
    let gone = two.vault.variables().get(removed).unwrap();
    two.vault.variables().delete(removed, gone.rev).unwrap();
    let added = two.project("Only there").1;
    two.add(added, "THEIRS", "two");
    let adoption = one.vault.adopt_own().unwrap();
    let received = receive(&mut one, adoption, &server).unwrap();
    assert_eq!(received, Received::default());
    one.sync(&mut server);
    assert_eq!(adopt(&mut two, &server, &secrets).unwrap().conflicts, 0);
    two.sync(&mut server);
    one.sync(&mut server);
    let expected = [
        "Carrito .env ANOTHER=one",
        "Carrito .env KEY=while it was being sent",
        "Carrito .env OTHER=there",
        "Only there .env THEIRS=two",
    ];
    assert_eq!(one.content(), expected);
    assert_eq!(two.content(), expected);
}

#[test]
fn a_change_that_another_device_sent_stops_it_and_then_it_starts_again() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    let (_, file) = one.project("Carrito");
    one.sync(&mut server);
    two.sync(&mut server);
    one.vault
        .prepare_rotation_with_params(&password(), &floor())
        .unwrap();
    one.vault.confirm_rotation().unwrap();
    let (staged, swap) = upload(&mut one);
    two.add(file, "THEIRS", "fake");
    two.sync(&mut server);
    assert!(!server.swap(staged, &swap));
    one.vault.reopen_rotation().unwrap();
    one.sync(&mut server);
    let (staged, swap) = upload(&mut one);
    assert!(server.swap(staged, &swap));
    let adoption = one.vault.adopt_own().unwrap();
    receive(&mut one, adoption, &server).unwrap();
    assert_eq!(one.content(), ["Carrito .env THEIRS=fake"]);
}

#[test]
fn a_change_that_lost_against_another_one_can_be_left() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    let (_, file) = one.project("Carrito");
    let id = one.add(file, "KEY", "before");
    one.sync(&mut server);
    two.sync(&mut server);
    one.vault
        .prepare_rotation_with_params(&password(), &floor())
        .unwrap();
    one.vault.confirm_rotation().unwrap();
    // It never arrives, and the other device changes the key.
    upload(&mut one);
    let secrets = rotate(&mut two, &mut server);
    one.set(id, "KEY", "without network");
    assert!(!one.vault.is_next_key(&server.contents).unwrap());
    one.vault.lose_rotation().unwrap();
    assert!(one.vault.rotation().unwrap().is_none());
    assert!(one.vault.sync_account().unwrap().unwrap().is_key_changed);
    assert_eq!(adopt(&mut one, &server, &secrets).unwrap().conflicts, 0);
    assert!(!one.vault.sync_account().unwrap().unwrap().is_key_changed);
    one.sync(&mut server);
    two.sync(&mut server);
    assert_eq!(one.content(), ["Carrito .env KEY=without network"]);
    assert_eq!(two.content(), one.content());
}

#[test]
fn only_its_own_change_ends_the_reminder() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    one.project("Carrito");
    one.sync(&mut server);
    two.sync(&mut server);
    let is_due = |device: &Device| {
        device
            .vault
            .sync_account()
            .unwrap()
            .unwrap()
            .is_rotation_due
    };
    for device in [&mut one, &mut two] {
        device
            .vault
            .update_sync_account(|account| account.is_rotation_due = true)
            .unwrap();
    }
    let secrets = rotate(&mut one, &mut server);
    adopt(&mut two, &server, &secrets).unwrap();
    // The device that was left out may have received this one.
    assert!(!is_due(&one) && is_due(&two));
    rotate(&mut two, &mut server);
    assert!(!is_due(&two));
}

/// The server says how many times the key changed, so it can hide one to pass a real conflict for none.
#[test]
fn a_hidden_change_of_key_does_not_hide_a_conflict() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    let (_, file) = one.project("Carrito");
    let id = one.add(file, "KEY", "1");
    one.sync(&mut server);
    one.set(id, "KEY", "2");
    one.sync(&mut server);
    two.sync(&mut server);
    rotate(&mut one, &mut server);
    // It has the same revision that the other device had seen, with another content.
    one.set(id, "KEY", "theirs");
    one.sync(&mut server);
    let secrets = rotate(&mut one, &mut server);
    two.set(id, "KEY", "mine");
    // `adopt` counts one change.
    assert_eq!(adopt(&mut two, &server, &secrets).unwrap().conflicts, 1);
}

#[test]
fn the_new_key_opens_only_with_the_password_of_the_vault() {
    let [mut one] = devices();
    let mut server = Server::default();
    one.project("Carrito");
    one.sync(&mut server);
    let mut other = LockedVault::open(&one.path())
        .unwrap()
        .unlock(&password())
        .unwrap();
    for is_pending in [false, true] {
        if is_pending {
            one.vault.prepare_rotation(&password()).unwrap();
        }
        let result = one.vault.prepare_rotation(&next_password());
        assert!(matches!(result, Err(Error::InvalidCredentials)));
    }
    let _ = other.change_password(&next_password()).unwrap();
    let result = one.vault.prepare_rotation(&password());
    assert!(matches!(result, Err(Error::InvalidCredentials)));
    one.vault.prepare_rotation(&next_password()).unwrap();
}

/// If it ended between both, the next change of password would send the vault key without a Secret Key.
#[test]
fn the_recovery_key_gives_the_account_other_secrets_at_once() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    one.project("Carrito");
    one.sync(&mut server);
    two.sync(&mut server);
    let secrets = rotate(&mut one, &mut server);
    let keys = ServerKeys::from_bytes(&server.contents).unwrap();
    let recovery = kryv_crypto::RecoveryKey::parse(secrets.recovery_key.expose_secret()).unwrap();
    let adoption = two
        .vault
        .adopt_with_recovery(&keys, &recovery, &next_password())
        .unwrap();
    receive(&mut two, adoption, &server).unwrap();
    let account = two.vault.sync_account().unwrap().unwrap();
    // What waits for the server never goes without a Secret Key.
    let pending = ServerKeys::from_bytes(&account.pending_keys.as_ref().unwrap().contents).unwrap();
    assert!(pending.needs_secret_key() && account.is_key_unsaved);
    let key = SecretKey::parse(account.secret_key.unwrap().expose_secret()).unwrap();
    pending
        .open(&next_password(), Some(&key), &account.id)
        .unwrap();
}

/// Closes the program after each step, as when the computer turns off, and goes on with what is stored.
#[test]
fn it_continues_from_wherever_it_stopped() {
    let reopen = |mut device: Device, password: &SecretString| {
        let path = device.path();
        device.vault = {
            let copy = device.dir.path().join("other.db");
            let other = LockedVault::create_with_params(&copy, password, &floor());
            // Closes the previous one before opening it again.
            drop(std::mem::replace(&mut device.vault, other.unwrap().0));
            std::fs::remove_file(&copy).ok();
            LockedVault::open(&path).unwrap().unlock(password).unwrap()
        };
        device.vault.verify().unwrap();
        device
    };
    for stop in 0..5 {
        let [mut one, mut two] = devices();
        let mut server = Server::default();
        with_history(&mut one);
        one.sync(&mut server);
        two.sync(&mut server);
        let before = everything(&mut one);
        let restart = |device: Device, step: usize| match step == stop {
            true => reopen(device, &password()),
            false => device,
        };
        let secrets = one
            .vault
            .prepare_rotation_with_params(&password(), &floor())
            .unwrap();
        one = restart(one, 0);
        // The same secrets, which the user may have written down already.
        let again = one
            .vault
            .prepare_rotation_with_params(&password(), &floor())
            .unwrap();
        assert_eq!(
            again.secret_key.expose_secret(),
            secrets.secret_key.expose_secret()
        );
        one.vault.confirm_rotation().unwrap();
        one = restart(one, 1);
        let (staged, swap) = upload(&mut one);
        one = restart(one, 2);
        assert!(one.vault.rotation().unwrap().unwrap().is_sent);
        assert!(one.vault.is_next_key(&swap.contents).unwrap());
        assert!(server.swap(staged, &swap));
        one = restart(one, 3);
        let adoption = one.vault.adopt_own().unwrap();
        receive(&mut one, adoption, &server).unwrap();
        one = restart(one, 4);
        assert_eq!(everything(&mut one), before, "{stop}");
        assert!(one.vault.rotation().unwrap().is_none());
        adopt(&mut two, &server, &secrets).unwrap();
        assert_eq!(two.content(), one.content(), "{stop}");
    }
}

#[test]
fn an_answer_that_is_not_whole_changes_nothing() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    let (_, file) = one.project("Carrito");
    one.add(file, "KEY", "before");
    one.sync(&mut server);
    two.sync(&mut server);
    let secrets = one
        .vault
        .prepare_rotation_with_params(&password(), &floor())
        .unwrap();
    one.vault.confirm_rotation().unwrap();
    let (staged, swap) = upload(&mut one);
    let mut shorter = Server::default();
    shorter.contents.clone_from(&swap.contents);
    assert!(server.swap(staged, &swap));
    let mut missing = server.clone();
    missing.records.pop_first();
    let mut changed = server.clone();
    if let Some(payload) = &mut changed.records.first_entry().unwrap().get_mut().payload {
        payload[40] ^= 1;
    }
    let before = (everything(&mut one), everything(&mut two));
    for (bad, expected) in [
        (&shorter, Distrust::Rollback),
        (&missing, Distrust::Missing),
        (&changed, Distrust::Forged),
    ] {
        let adoption = one.vault.adopt_own().unwrap();
        let result = receive(&mut one, adoption, bad);
        assert!(matches!(result, Err(Error::Untrusted(it)) if it == expected));
        assert!(one.vault.rotation().unwrap().unwrap().is_sent);
        assert_eq!(everything(&mut one), before.0);
        one.vault.verify().unwrap();
        // The device that did not make the change has no way to know that something else was sent.
        if expected != Distrust::Rollback {
            assert!(adopt(&mut two, bad, &secrets).is_err());
            assert_eq!(everything(&mut two), before.1);
        }
    }
    let adoption = one.vault.adopt_own().unwrap();
    receive(&mut one, adoption, &server).unwrap();
}

#[test]
fn a_program_with_the_previous_key_cannot_write() {
    let [mut one] = devices();
    let mut server = Server::default();
    let (_, file) = one.project("Carrito");
    one.sync(&mut server);
    let locked = LockedVault::open(&one.path()).unwrap();
    let mut other = locked.unlock(&password()).unwrap();
    assert!(!other.is_outdated());
    rotate(&mut one, &mut server);
    assert!(other.is_outdated());
    let written = other.variables().create(file, variable("KEY", "lost"));
    assert!(matches!(written, Err(Error::KeyChanged)));
    let written = other.atomically(|vault| vault.projects().create(project("Lost")));
    assert!(matches!(written, Err(Error::KeyChanged)));
    let key = kryv_crypto::SessionKey::generate().unwrap();
    let session = other.seal_session(&key, std::time::Duration::from_secs(60));
    assert!(matches!(session, Err(Error::KeyChanged)));
    one.vault.verify().unwrap();
}

#[test]
fn a_project_that_is_not_synchronized_stays_out() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    let (kept, _) = one.project("Kept");
    let (private, file) = one.project("Private");
    one.add(file, "KEY", "fake");
    one.sync(&mut server);
    two.sync(&mut server);
    // The other device does not know yet.
    one.vault.set_project_synced(private, false).unwrap();
    let secrets = rotate(&mut one, &mut server);
    adopt(&mut two, &server, &secrets).unwrap();
    two.sync(&mut server);
    one.sync(&mut server);
    assert_eq!(server.records.len(), 2);
    assert_eq!(two.content().len(), 1);
    assert_eq!(
        two.vault.sync_account().unwrap().unwrap().excluded,
        [private]
    );
    for device in [&mut one, &mut two] {
        device.vault.projects().get(kept).unwrap();
    }
    // Including it again sends it whole.
    one.vault.set_project_synced(private, true).unwrap();
    one.sync(&mut server);
    two.sync(&mut server);
    assert_eq!(server.records.len(), 5);
    assert!(
        two.vault
            .sync_account()
            .unwrap()
            .unwrap()
            .excluded
            .is_empty()
    );
}

#[test]
fn previous_values_that_do_not_fit_stay_here() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    let (_, file) = one.project("Carrito");
    let id = one.add(file, "KEY", "1");
    for value in ["2", "3"] {
        one.set(id, "KEY", value);
    }
    one.sync(&mut server);
    two.sync(&mut server);
    let secrets = one
        .vault
        .prepare_rotation_with_params(&password(), &floor())
        .unwrap();
    one.vault.confirm_rotation().unwrap();
    let mut upload = one.vault.begin_upload().unwrap();
    let batch = one.vault.next_upload(&mut upload).unwrap().unwrap();
    assert!(upload.leave_out_history(batch));
    let mut staged = Server::default();
    let batch = one.vault.next_upload(&mut upload).unwrap().unwrap();
    assert!(staged.push(&batch));
    upload.accept(batch);
    assert!(one.vault.next_upload(&mut upload).unwrap().is_none());
    let swap = one.vault.finish_upload(upload).unwrap();
    assert!(server.swap(staged, &swap));
    let adoption = one.vault.adopt_own().unwrap();
    receive(&mut one, adoption, &server).unwrap();
    adopt(&mut two, &server, &secrets).unwrap();
    for device in [&mut one, &mut two] {
        assert_eq!(device.history(id), ["2", "1"]);
        // They would be refused again and again.
        assert_eq!(device.vault.sync_overview().unwrap().pending, 0);
    }
}

#[test]
fn the_password_cannot_change_halfway() {
    let [mut one] = devices();
    one.project("Carrito");
    let mut server = Server::default();
    one.sync(&mut server);
    // The user never said that they had the new secrets, so they are forgotten.
    let first = one
        .vault
        .prepare_rotation_with_params(&password(), &floor())
        .unwrap();
    let _ = one.vault.change_password(&password()).unwrap();
    assert!(one.vault.rotation().unwrap().is_none());
    assert!(matches!(one.vault.confirm_rotation(), Err(Error::NotFound)));
    let second = one
        .vault
        .prepare_rotation_with_params(&password(), &floor())
        .unwrap();
    assert_ne!(
        first.secret_key.expose_secret(),
        second.secret_key.expose_secret()
    );
    assert!(matches!(
        one.vault.begin_upload(),
        Err(Error::RotationPending)
    ));
    one.vault.confirm_rotation().unwrap();
    let refused = one.vault.change_password(&next_password());
    assert!(matches!(refused, Err(Error::RotationPending)));
    upload(&mut one);
    assert!(matches!(
        one.vault.cancel_rotation(),
        Err(Error::RotationPending)
    ));
    one.vault.reopen_rotation().unwrap();
    one.vault.cancel_rotation().unwrap();
    let _ = one.vault.change_password(&next_password()).unwrap();
    // Without a session it may never end, and that is no reason to keep a password forever.
    one.vault
        .prepare_rotation_with_params(&next_password(), &floor())
        .unwrap();
    one.vault.confirm_rotation().unwrap();
    upload(&mut one);
    one.vault
        .update_sync_account(|account| account.session = None)
        .unwrap();
    let _ = one.vault.change_password(&password()).unwrap();
    assert!(one.vault.rotation().unwrap().is_none());
}

#[test]
fn the_same_key_is_not_a_new_one() {
    let [one] = devices();
    let secret_key = SecretKey::generate().unwrap();
    let keys = one
        .vault
        .server_keys(&password(), Some(&secret_key), &[1; 16])
        .unwrap();
    let adoption = one
        .vault
        .adopt_with_params(&keys, &password(), Some(&secret_key), &floor());
    assert!(matches!(
        adoption,
        Err(Error::Untrusted(Distrust::Rollback))
    ));
    let other = SecretKey::generate().unwrap();
    assert!(
        one.vault
            .adopt_with_params(&keys, &password(), Some(&other), &floor())
            .is_err()
    );
}

#[test]
fn an_account_from_before_is_not_mixed_with_the_change() {
    let [mut one] = devices();
    one.project("Carrito");
    let mut server = Server::default();
    one.sync(&mut server);
    one.vault
        .prepare_rotation_with_params(&password(), &floor())
        .unwrap();
    let previous = one.vault.set_sync_account(&account(7)).unwrap();
    assert!(one.vault.rotation().unwrap().is_none());
    one.vault.restore_sync(previous).unwrap();
    assert!(one.vault.rotation().unwrap().is_some());
    let copy = one.dir.path().join("copy.kryv");
    one.vault.export(&copy).unwrap();
    let raw = rusqlite::Connection::open(&copy).unwrap();
    let sql = "SELECT count(*) FROM sync_rotation";
    let count: u32 = raw.query_row(sql, [], |row| row.get(0)).unwrap();
    assert_eq!(count, 0);
}

#[derive(Debug, Clone)]
enum Step {
    Set(u8, u8, u8),
    Delete(u8, u8),
    Sync(u8),
    /// The change of the key, and whether another device sends something in the middle.
    Rotate(u8, bool),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        5 => (0..3u8, 0..4u8, any::<u8>()).prop_map(|(who, key, value)| Step::Set(who, key, value)),
        2 => (0..3u8, 0..4u8).prop_map(|(who, key)| Step::Delete(who, key)),
        3 => (0..3u8).prop_map(Step::Sync),
        2 => (0..3u8, any::<bool>()).prop_map(|(who, is_late)| Step::Rotate(who, is_late)),
    ]
}

/// The devices, the server and the secrets of its last key.
struct World {
    all: [Device; 3],
    server: Server,
    secrets: Option<NewSecrets>,
    generation: u64,
}

impl World {
    fn sync(&mut self, who: usize) {
        let device = &mut self.all[who];
        let account = device.vault.sync_account().unwrap().unwrap();
        if account.generation < self.generation {
            // Changes that it missed are not a problem, because it receives only the last one.
            device
                .vault
                .update_sync_account(|account| account.generation = self.generation - 1)
                .unwrap();
            adopt(device, &self.server, self.secrets.as_ref().unwrap()).unwrap();
        }
        device.sync(&mut self.server);
    }

    fn rotate(&mut self, who: usize, is_late: bool) {
        self.sync(who);
        let secrets = self.all[who]
            .vault
            .prepare_rotation_with_params(&password(), &floor())
            .unwrap();
        self.all[who].vault.confirm_rotation().unwrap();
        let (mut staged, mut swap) = upload(&mut self.all[who]);
        if is_late {
            self.sync((who + 1) % 3);
            if self.server.head != swap.replaced {
                assert!(!self.server.swap(staged, &swap));
                self.all[who].vault.reopen_rotation().unwrap();
                self.sync(who);
                (staged, swap) = upload(&mut self.all[who]);
            }
        }
        assert!(self.server.swap(staged, &swap));
        let adoption = self.all[who].vault.adopt_own().unwrap();
        receive(&mut self.all[who], adoption, &self.server).unwrap();
        self.secrets = Some(secrets);
        self.generation += 1;
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    /// Whatever each device does before, during and after changing the key, they end up the same.
    #[test]
    fn devices_agree_after_changing_the_key(steps in prop::collection::vec(step(), 1..16)) {
        let mut world = World {
            all: devices(),
            server: Server::default(),
            secrets: None,
            generation: 1,
        };
        let (_, file) = world.all[0].project("Carrito");
        for who in 0..3 {
            world.sync(who);
        }
        for step in steps {
            match step {
                Step::Set(who, key, value) => {
                    let device = &mut world.all[usize::from(who)];
                    let (key, value) = (format!("KEY_{key}"), value.to_string());
                    let live = device.vault.variables().list(file).unwrap();
                    match live.iter().find(|it| it.data.key == key) {
                        Some(it) => device.set(it.id, &key, &value),
                        None => drop(device.add(file, &key, &value)),
                    }
                }
                Step::Delete(who, key) => {
                    let mut variables = world.all[usize::from(who)].vault.variables();
                    let live = variables.list(file).unwrap();
                    if let Some(it) = live.iter().find(|it| it.data.key == format!("KEY_{key}")) {
                        variables.delete(it.id, it.rev).unwrap();
                    }
                }
                Step::Sync(who) => world.sync(usize::from(who)),
                Step::Rotate(who, is_late) => {
                    let who = usize::from(who);
                    world.sync(who);
                    let before = everything(&mut world.all[who]);
                    world.rotate(who, is_late);
                    if !is_late {
                        prop_assert_eq!(everything(&mut world.all[who]), before);
                    }
                }
            }
        }
        for _ in 0..3 {
            for who in 0..3 {
                world.sync(who);
            }
        }
        let links = world.server.links.len();
        let expected = world.all[0].content();
        for who in 0..3 {
            world.sync(who);
            prop_assert_eq!(&world.all[who].content(), &expected);
            world.all[who].vault.verify().unwrap();
        }
        prop_assert_eq!(world.server.links.len(), links, "they never settle");
    }
}
