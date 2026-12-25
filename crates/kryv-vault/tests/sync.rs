#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::collections::HashSet;

use common::server::Server;
use common::{env_file, password, project, variable};
use kryv_crypto::KdfParams;
use kryv_vault::{
    Account, Delivery, Distrust, EnvFileId, Error, LockedVault, Page, ProjectData, ProjectId,
    ProjectSync, Received, Result, Session, VariableId, Vault,
};
use proptest::prelude::*;
use secrecy::{ExposeSecret, SecretString};
use tempfile::TempDir;

struct Device {
    vault: Vault,
    dir: TempDir,
}

/// Several devices with the same vault key, as after joining the same account.
fn devices<const N: usize>() -> [Device; N] {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("first.db");
    let params = KdfParams::floor().unwrap();
    LockedVault::create_with_params(&path, &password(), &params).unwrap();
    std::array::from_fn(|number| {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("test.db");
        std::fs::copy(&path, &own).unwrap();
        let locked = LockedVault::open(&own).unwrap();
        let mut vault = locked.unlock(&password()).unwrap();
        vault.set_sync_account(&account(number as u8)).unwrap();
        Device { vault, dir }
    })
}

fn account(device: u8) -> Account {
    Account {
        server: "http://localhost:1".into(),
        id: [1; 16],
        login: "fake-ana".into(),
        session: Some(Session {
            device: [device; 16],
            protected_key: vec![1, 2, 3],
            access: SecretString::from("fake-access"),
            access_until: 5,
            refresh: SecretString::from("fake-refresh"),
        }),
        secret_key: None,
        keys_version: 1,
        is_key_unsaved: false,
        is_password_elsewhere: false,
        pending_keys: None,
        seq: 0,
        head: [0; 32],
        last_sync: None,
        last_change: None,
        excluded: Vec::new(),
        limits: None,
    }
}

impl Device {
    fn path(&self) -> std::path::PathBuf {
        self.dir.path().join("test.db")
    }

    fn pull(&mut self, page: impl Fn(u64) -> Page) -> Result<Received> {
        let mut incoming = self.vault.begin_receiving()?;
        loop {
            let next = page(incoming.seq());
            if !self.vault.receive(&mut incoming, next)? {
                break;
            }
        }
        self.vault.finish_receiving(incoming)
    }

    fn sync(&mut self, server: &mut Server) -> Received {
        let received = self.pull(|after| server.page(after)).unwrap();
        while let Some(batch) = self.vault.next_batch(&HashSet::new()).unwrap() {
            self.vault.begin_sending(&batch).unwrap();
            assert!(server.push(&batch));
            self.vault.confirm_batch(batch).unwrap();
        }
        assert_eq!(self.vault.sync_overview().unwrap().pending, 0);
        received
    }

    fn project(&mut self, name: &str) -> (ProjectId, EnvFileId) {
        let project = self.vault.projects().create(project(name)).unwrap().id;
        let file = self.vault.env_files().create(project, env_file(".env"));
        (project, file.unwrap().id)
    }

    fn add(&mut self, file: EnvFileId, key: &str, value: &str) -> VariableId {
        let created = self.vault.variables().create(file, variable(key, value));
        created.unwrap().id
    }

    fn set(&mut self, id: VariableId, key: &str, value: &str) {
        let rev = self.vault.variables().get(id).unwrap().rev;
        let data = variable(key, value);
        self.vault.variables().update(id, rev, data).unwrap();
    }

    fn history(&mut self, id: VariableId) -> Vec<String> {
        let history = self.vault.variables().history(id).unwrap();
        let values = history.iter().map(|it| it.value.expose_secret().to_owned());
        values.collect()
    }

    /// Everything that the user sees, without ids.
    fn content(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        for project in self.vault.projects().list().unwrap() {
            for file in self.vault.env_files().list(project.id).unwrap() {
                for it in self.vault.variables().list(file.id).unwrap() {
                    lines.push(format!(
                        "{} {} {}={}",
                        project.data.name,
                        file.data.path,
                        it.data.key,
                        it.data.value.expose_secret()
                    ));
                }
            }
        }
        lines.sort();
        lines
    }
}

fn settle(devices: &mut [&mut Device], server: &mut Server) {
    for _ in 0..2 {
        for device in devices.iter_mut() {
            device.sync(server);
        }
    }
}

#[test]
fn everything_reaches_another_device() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    let (id, file) = one.project("Carrito");
    let variable = one.add(file, "KEY", "first");
    one.set(variable, "KEY", "second");
    one.sync(&mut server);

    two.sync(&mut server);
    assert_eq!(two.content(), ["Carrito .env KEY=second"]);
    assert_eq!(two.history(variable), ["first"]);
    assert_eq!(
        two.vault.projects().get(id).unwrap().data,
        one.vault.projects().get(id).unwrap().data
    );
    // What was received is not sent back.
    assert_eq!(server.links.len(), 1);
    assert_eq!(two.sync(&mut server), Received::default());

    one.vault.projects().delete(id, 1).unwrap();
    one.sync(&mut server);
    two.sync(&mut server);
    assert!(two.content().is_empty());
    let deleted = two.vault.projects().list_deleted().unwrap();
    assert_eq!(deleted.len(), 1);
    two.vault.projects().restore(id, deleted[0].rev).unwrap();
    settle(&mut [&mut two, &mut one], &mut server);
    assert_eq!(one.content(), ["Carrito .env KEY=second"]);
}

#[test]
fn both_values_of_a_conflict_are_kept() {
    for keep_mine in [true, false] {
        let [mut one, mut two] = devices();
        let mut server = Server::default();
        let (_, file) = one.project("Carrito");
        let id = one.add(file, "KEY", "old");
        settle(&mut [&mut one, &mut two], &mut server);

        one.set(id, "KEY", "from one");
        two.set(id, "KEY", "from two");
        one.sync(&mut server);
        assert_eq!(two.sync(&mut server).conflicts, 1);
        assert_eq!(two.content(), ["Carrito .env KEY=from one"]);
        assert!(two.history(id).contains(&"from two".to_owned()));
        let conflicts = two.vault.sync_conflicts().unwrap();
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].mine.value.expose_secret(), "from two");
        assert_eq!(conflicts[0].theirs.data.value.expose_secret(), "from one");

        two.vault.resolve_sync_conflict(id, keep_mine).unwrap();
        assert!(two.vault.sync_conflicts().unwrap().is_empty());
        let again = two.vault.resolve_sync_conflict(id, keep_mine);
        assert!(matches!(again, Err(Error::NotFound)));
        settle(&mut [&mut two, &mut one], &mut server);
        let expected = if keep_mine { "from two" } else { "from one" };
        for device in [&mut one, &mut two] {
            assert_eq!(device.content(), [format!("Carrito .env KEY={expected}")]);
            let mut values = device.history(id);
            values.push(expected.to_owned());
            for value in ["old", "from one", "from two"] {
                assert!(values.contains(&value.to_owned()), "lost {value:?}");
            }
        }
    }
}

#[test]
fn a_change_wins_over_a_deletion() {
    for deletes_project in [true, false] {
        for changes_first in [true, false] {
            let [mut one, mut two] = devices();
            let mut server = Server::default();
            let (project, file) = one.project("Carrito");
            let id = one.add(file, "KEY", "old");
            one.add(file, "OTHER", "other");
            settle(&mut [&mut one, &mut two], &mut server);

            if deletes_project {
                one.vault.projects().delete(project, 1).unwrap();
            } else {
                one.vault.env_files().delete(file, 1).unwrap();
            }
            two.set(id, "KEY", "new");
            let mut both = [&mut one, &mut two];
            if changes_first {
                both.reverse();
            }
            settle(&mut both, &mut server);
            for device in [&mut one, &mut two] {
                let expected = ["Carrito .env KEY=new", "Carrito .env OTHER=other"];
                assert_eq!(
                    device.content(),
                    expected,
                    "{deletes_project} {changes_first}"
                );
            }
        }
    }
}

#[test]
fn the_same_file_and_variable_added_twice_become_one() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    let id = one.vault.projects().create(project("Carrito")).unwrap().id;
    settle(&mut [&mut one, &mut two], &mut server);
    for (device, value) in [(&mut one, "1"), (&mut two, "2")] {
        let file = device.vault.env_files().create(id, env_file(".env"));
        let file = file.unwrap().id;
        device.add(file, "KEY", value);
        device.add(file, "SAME", "same");
        device.add(file, &format!("ONLY_{value}"), value);
    }
    settle(&mut [&mut one, &mut two], &mut server);
    let expected = [
        "Carrito .env KEY=1",
        "Carrito .env ONLY_1=1",
        "Carrito .env ONLY_2=2",
        "Carrito .env SAME=same",
    ];
    assert_eq!(one.content(), expected);
    assert_eq!(two.content(), expected);
    let conflicts = two.vault.sync_conflicts().unwrap();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].mine.value.expose_secret(), "2");
}

#[test]
fn notes_written_in_two_devices_are_joined() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    let (id, _) = one.project("Carrito");
    settle(&mut [&mut one, &mut two], &mut server);
    for (device, notes) in [(&mut one, "from one"), (&mut two, "from two")] {
        let mut data = project("Carrito");
        data.notes = Some(notes.into());
        device.vault.projects().update(id, 1, data).unwrap();
    }
    settle(&mut [&mut one, &mut two], &mut server);
    for device in [&mut one, &mut two] {
        let notes = device.vault.projects().get(id).unwrap().data.notes;
        assert_eq!(notes.as_deref(), Some("from one\n\nfrom two"));
    }
}

#[test]
fn a_project_can_stop_being_synchronized() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    let (id, file) = one.project("Carrito");
    let variable = one.add(file, "KEY", "old");
    one.set(variable, "KEY", "value");
    settle(&mut [&mut one, &mut two], &mut server);

    one.vault.set_project_synced(id, false).unwrap();
    settle(&mut [&mut one, &mut two], &mut server);
    assert!(
        server
            .records
            .values()
            .all(|record| record.payload.is_none())
    );
    for device in [&mut one, &mut two] {
        assert_eq!(device.content(), ["Carrito .env KEY=value"]);
        let overview = device.vault.sync_overview().unwrap();
        assert_eq!(overview.projects, [(id, ProjectSync::Excluded)]);
    }
    two.set(variable, "KEY", "only here");
    settle(&mut [&mut two, &mut one], &mut server);
    assert_eq!(one.content(), ["Carrito .env KEY=value"]);

    two.vault.set_project_synced(id, true).unwrap();
    settle(&mut [&mut two, &mut one], &mut server);
    assert_eq!(one.content(), ["Carrito .env KEY=only here"]);
    let overview = one.vault.sync_overview().unwrap();
    assert_eq!(overview.projects, [(id, ProjectSync::Synced)]);
}

#[test]
fn what_is_too_large_stays_here_and_is_reported() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    let (id, file) = one.project("Carrito");
    one.add(file, "SMALL", "small");
    one.add(file, "LARGE", &"x".repeat(300_000));
    let mut large = env_file("large.env");
    large.layout = Some("#".repeat(300_000).into());
    let large = one.vault.env_files().create(id, large).unwrap().id;
    one.add(large, "INSIDE", "value");

    let received = one.pull(|after| server.page(after)).unwrap();
    assert_eq!(received, Received::default());
    while let Some(batch) = one.vault.next_batch(&HashSet::new()).unwrap() {
        assert!(server.push(&batch));
        one.vault.confirm_batch(batch).unwrap();
    }
    two.sync(&mut server);
    assert_eq!(two.content(), ["Carrito .env SMALL=small"]);
    let mut large = one.vault.sync_overview().unwrap().too_large;
    large.sort();
    assert_eq!(large, [(id, "LARGE".into()), (id, "large.env".into())]);
}

#[test]
fn many_changes_are_split_into_groups() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    let (_, file) = one.project("Carrito");
    let variables = (0..1200).map(|at| variable(&format!("KEY_{at}"), "value"));
    for data in variables {
        one.vault.variables().create(file, data).unwrap();
    }
    one.sync(&mut server);
    assert_eq!(server.links.len(), 3);
    two.sync(&mut server);
    assert_eq!(two.content(), one.content());
}

#[test]
fn a_change_made_while_sending_is_sent_later() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    let (_, file) = one.project("Carrito");
    let id = one.add(file, "KEY", "old");
    let batch = one.vault.next_batch(&HashSet::new()).unwrap().unwrap();
    one.set(id, "KEY", "new");
    assert!(server.push(&batch));
    one.vault.confirm_batch(batch).unwrap();
    assert!(one.vault.sync_overview().unwrap().pending > 0);
    settle(&mut [&mut one, &mut two], &mut server);
    assert_eq!(two.content(), ["Carrito .env KEY=new"]);
}

/// The server accepted a group, but the answer never arrived.
#[test]
fn a_lost_answer_does_not_duplicate_anything() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    let (_, file) = one.project("Carrito");
    let id = one.add(file, "KEY", "value");
    let batch = one.vault.next_batch(&HashSet::new()).unwrap().unwrap();
    assert!(server.push(&batch));
    drop(batch);
    assert_eq!(one.sync(&mut server).conflicts, 0);
    assert_eq!(server.links.len(), 1);
    assert_eq!(one.history(id), Vec::<String>::new());
    two.sync(&mut server);
    assert_eq!(two.content(), one.content());
}

/// And the user went on working before the next synchronization.
#[test]
fn a_lost_answer_does_not_undo_what_was_done_after_it() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    let (_, file) = one.project("Carrito");
    let id = one.add(file, "KEY", "v1");
    let gone = one.add(file, "GONE", "x");
    let batch = one.vault.next_batch(&HashSet::new()).unwrap().unwrap();
    one.vault.begin_sending(&batch).unwrap();
    assert!(server.push(&batch));
    drop(batch);
    one.set(id, "KEY", "v2");
    one.vault.variables().delete(gone, 1).unwrap();
    assert_eq!(one.sync(&mut server), Received::default());
    assert_eq!(one.content(), ["Carrito .env KEY=v2"]);
    two.sync(&mut server);
    assert_eq!(two.content(), one.content());
}

/// A server that says that it forgot the previous values must not be a way to lose the ones that this
/// device had, nor to bring back others as if they were the last ones.
#[test]
fn a_server_without_history_does_not_lose_values() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    let (project, file) = one.project("Carrito");
    let id = one.add(file, "KEY", "v1");
    one.add(file, "ONLY", "x1");
    one.sync(&mut server);
    one.set(id, "KEY", "v2");
    one.sync(&mut server);
    two.sync(&mut server);
    // Long enough not to be the same moment.
    std::thread::sleep(std::time::Duration::from_millis(100));
    one.vault.projects().delete(project, 1).unwrap();
    one.sync(&mut server);
    for record in server.records.values_mut().filter(|it| it.is_history) {
        record.payload = None;
    }
    two.sync(&mut server);
    assert_eq!(two.history(id)[0], "v2");
    let rev = two.vault.projects().list_deleted().unwrap()[0].rev;
    let (_, mut unsure) = two.vault.projects().restore(project, rev).unwrap();
    unsure.sort();
    assert_eq!(unsure, ["KEY", "ONLY"]);
    assert_eq!(
        two.content(),
        ["Carrito .env KEY=v2", "Carrito .env ONLY=x1"]
    );
}

/// Restoring a backup forgets what the server has.
#[test]
fn a_vault_that_forgot_the_server_can_continue() {
    let [mut one] = devices();
    let mut server = Server::default();
    let (kept, file) = one.project("Carrito");
    let id = one.add(file, "KEY", "old");
    let (left, other) = one.project("Blog");
    one.add(other, "KEY", "value");
    one.sync(&mut server);
    one.set(id, "KEY", "new");
    one.vault.set_project_synced(left, false).unwrap();
    one.sync(&mut server);
    for record in server.records.values_mut().filter(|it| it.is_history) {
        record.payload = None;
    }
    let before = one.content();
    one.vault.set_sync_account(&account(0)).unwrap();
    one.sync(&mut server);
    assert_eq!(one.content(), before);
    let projects = one.vault.sync_overview().unwrap().projects;
    assert_eq!(
        projects,
        [(kept, ProjectSync::Synced), (left, ProjectSync::Excluded)]
    );
}

#[test]
fn a_replaced_name_is_reported_and_values_are_not_written_to_files() {
    let [mut one, mut two] = devices();
    let mut server = Server::default();
    let (id, _) = one.project("Carrito");
    settle(&mut [&mut one, &mut two], &mut server);
    for (device, name, delivery) in [
        (&mut one, "Cart", Delivery::Files),
        (&mut two, "Basket", Delivery::Run),
    ] {
        let data = device.vault.projects().get(id).unwrap().data;
        let data = ProjectData {
            name: name.into(),
            delivery,
            ..data
        };
        device.vault.projects().update(id, 1, data).unwrap();
    }
    one.sync(&mut server);
    assert_eq!(two.sync(&mut server).replaced, 1);
    settle(&mut [&mut one, &mut two], &mut server);
    for device in [&mut one, &mut two] {
        let data = device.vault.projects().get(id).unwrap().data;
        assert_eq!((data.name.as_str(), data.delivery), ("Cart", Delivery::Run));
    }
}

fn assert_distrust(result: Result<Received>, expected: &[Distrust], case: &str) {
    match result {
        Err(Error::Untrusted(found)) => {
            assert!(expected.contains(&found), "{case}: {found:?}");
        }
        other => panic!("{case}: {other:?}"),
    }
}

/// A server with several links, a device that has seen the first two, and a new one.
fn history() -> (Server, Server, Device, Device) {
    let [mut one, mut seen, new] = devices();
    let mut server = Server::default();
    let (_, file) = one.project("Carrito");
    let first = one.add(file, "FIRST", "1");
    one.sync(&mut server);
    let second = one.add(file, "SECOND", "2");
    one.sync(&mut server);
    seen.sync(&mut server);
    let older = server.clone();
    one.set(first, "FIRST", "11");
    one.sync(&mut server);
    one.set(second, "SECOND", "22");
    one.sync(&mut server);
    (server, older, seen, new)
}

/// Every lie is noticed before anything is stored, whether the device is new or not.
#[test]
fn a_server_that_lies_is_noticed() {
    use Distrust::*;
    type Lie = fn(&mut Server, &Server);
    let lies: &[(&str, Lie, &[Distrust])] = &[
        (
            "a changed record",
            |it, _| {
                let record = it.records.values_mut().find(|it| it.seq == 4).unwrap();
                record.payload.as_mut().unwrap()[30] ^= 1;
            },
            &[Forged],
        ),
        (
            "two swapped records",
            |it, _| {
                let ids: Vec<_> = it
                    .records
                    .iter()
                    .filter(|(_, it)| it.seq == 4)
                    .map(|it| *it.0)
                    .collect();
                let first = it.records[&ids[0]].payload.clone();
                let second = it.records[&ids[1]].payload.clone();
                it.records.get_mut(&ids[0]).unwrap().payload = second;
                it.records.get_mut(&ids[1]).unwrap().payload = first;
            },
            &[Forged],
        ),
        (
            "a dropped record",
            |it, _| {
                let record = it
                    .records
                    .values_mut()
                    .find(|it| it.seq == 4 && !it.is_history);
                record.unwrap().payload = None;
            },
            &[Missing],
        ),
        (
            "an older record",
            |it, older| {
                let id = it
                    .records
                    .iter()
                    .find(|(_, it)| it.seq == 4 && !it.is_history)
                    .unwrap()
                    .0;
                let old = older.records[id].payload.clone();
                it.records.get_mut(&id.clone()).unwrap().payload = old;
            },
            &[Forged],
        ),
        (
            "an older record with its older revision",
            |it, older| {
                let id = *it
                    .records
                    .iter()
                    .find(|(_, it)| it.seq == 4 && !it.is_history)
                    .unwrap()
                    .0;
                let old = older.records[&id].clone();
                it.records
                    .insert(id, common::server::Stored { seq: 4, ..old });
            },
            &[Forged],
        ),
        (
            "an invented record",
            |it, _| {
                let record = it.records.values().next().unwrap().clone();
                it.records
                    .insert([9; 16], common::server::Stored { seq: 4, ..record });
            },
            &[Forged],
        ),
        (
            "a changed link",
            |it, _| it.links[2].link[100] ^= 1,
            &[Forged],
        ),
        (
            "a changed code",
            |it, _| it.links[2].code[0] ^= 1,
            &[Forged],
        ),
        ("reordered links", |it, _| it.links.swap(2, 3), &[Fork]),
        (
            "a repeated link",
            |it, _| it.links[3] = it.links[2].clone(),
            &[Fork],
        ),
        (
            "a renumbered link",
            |it, _| {
                it.links.remove(2);
                it.links[2].seq = 3;
            },
            &[Fork],
        ),
        (
            "no last link",
            |it, _| {
                it.links.pop();
            },
            &[Fork],
        ),
        (
            "no links, but the end of the chain",
            |it, _| it.links.truncate(2),
            &[Fork],
        ),
        ("another end of the chain", |it, _| it.head[0] ^= 1, &[Fork]),
    ];
    for (case, lie, expected) in lies {
        let (honest, older, mut seen, mut new) = history();
        let mut server = honest.clone();
        lie(&mut server, &older);
        for device in [&mut seen, &mut new] {
            let before = device.content();
            let result = device.pull(|after| server.page(after));
            assert_distrust(result, expected, case);
            assert_eq!(device.content(), before, "{case}");
            // And the honest server still works afterwards.
            device.pull(|after| honest.page(after)).unwrap();
            assert_eq!(device.content().len(), 2);
        }
    }
}

#[test]
fn a_server_that_goes_back_or_splits_is_noticed() {
    let (mut server, older, mut seen, mut new) = history();
    new.sync(&mut server);
    let result = new.pull(|after| older.page(after));
    assert_distrust(result, &[Distrust::Rollback], "older state");
    let empty = Server::default();
    let result = new.pull(|after| empty.page(after));
    assert_distrust(result, &[Distrust::Rollback], "empty server");

    // Each device sees its own changes, but not the ones of the other.
    let mut split = older.clone();
    let project = seen.vault.projects().list().unwrap()[0].id;
    let file = seen.vault.env_files().list(project).unwrap()[0].id;
    seen.add(file, "THIRD", "3");
    let batch = seen.vault.next_batch(&HashSet::new()).unwrap().unwrap();
    assert!(split.push(&batch));
    seen.vault.confirm_batch(batch).unwrap();
    let result = seen.pull(|after| server.page(after));
    assert_distrust(result, &[Distrust::Fork], "a split history");
}

#[test]
fn an_endless_answer_is_refused() {
    let [mut one] = devices();
    let result = one.pull(|_| Page {
        links: Vec::new(),
        records: Vec::new(),
        seq: 5,
        head: [1; 32],
        more: true,
    });
    assert_distrust(result, &[Distrust::Missing], "endless");
}

#[test]
fn another_account_is_refused() {
    let (server, ..) = history();
    let [mut stranger] = devices();
    let result = stranger.pull(|after| server.page(after));
    assert_distrust(result, &[Distrust::Forged], "another vault");
}

/// The server forgets previous values after the time of the plan.
#[test]
fn forgotten_history_is_not_a_lie() {
    let (mut server, _, mut seen, mut new) = history();
    for record in server.records.values_mut().filter(|it| it.is_history) {
        record.payload = None;
    }
    for device in [&mut seen, &mut new] {
        device.sync(&mut server);
        assert_eq!(
            device.content(),
            ["Carrito .env FIRST=11", "Carrito .env SECOND=22"]
        );
    }
}

#[test]
fn the_account_is_kept_and_forgotten() {
    let [mut one] = devices();
    let mut server = Server::default();
    one.project("Carrito");
    one.sync(&mut server);
    let account = one.vault.sync_account().unwrap().unwrap();
    assert_eq!((account.seq, account.head), (1, server.head));
    assert_eq!(account.last_change.unwrap().1, [0; 16]);
    assert_eq!(
        account.session.unwrap().refresh.expose_secret(),
        "fake-refresh"
    );

    let changed = SecretString::from("another-fake-password");
    let _ = one.vault.change_password(&changed).unwrap();
    let account = one.vault.sync_account().unwrap().unwrap();
    let keys =
        kryv_crypto::ServerKeys::from_bytes(&account.pending_keys.unwrap().contents).unwrap();
    assert!(!keys.needs_secret_key());
    let key = keys.open(&changed, None, &[1; 16]).unwrap();
    assert!(one.vault.has_key(&key));
    assert!(keys.open(&password(), None, &[1; 16]).is_err());
    assert!(keys.open(&changed, None, &[2; 16]).is_err());

    one.vault.forget_sync().unwrap();
    assert!(one.vault.sync_account().unwrap().is_none());
    assert!(matches!(
        one.vault.next_batch(&HashSet::new()),
        Err(Error::NotSynchronized)
    ));
    assert_eq!(one.vault.projects().list().unwrap().len(), 1);
}

#[derive(Debug, Clone)]
enum Step {
    Set(u8, u8, u8),
    Delete(u8, u8),
    Restore(u8),
    Sync(u8),
}

#[test]
fn a_change_brings_back_a_project_that_two_devices_deleted() {
    let [mut one, mut two, mut three] = devices();
    let mut server = Server::default();
    let (project, file) = one.project("Carrito");
    let id = one.add(file, "KEY", "old");
    one.add(file, "OTHER", "other");
    settle(&mut [&mut one, &mut two, &mut three], &mut server);
    one.vault.projects().delete(project, 1).unwrap();
    // The value that this one archives is newer than the deletion that wins.
    std::thread::sleep(std::time::Duration::from_millis(80));
    two.vault.projects().delete(project, 1).unwrap();
    three.set(id, "KEY", "new");
    settle(&mut [&mut one, &mut two, &mut three], &mut server);
    settle(&mut [&mut one, &mut two, &mut three], &mut server);
    for device in [&mut one, &mut two, &mut three] {
        let all = ["Carrito .env KEY=new", "Carrito .env OTHER=other"];
        assert_eq!(device.content(), all);
    }
}

/// The previous value can be as recent as the last one.
#[test]
fn a_last_value_that_the_server_hides_is_noticed() {
    let [mut one, mut two, mut three, mut four] = devices();
    let mut server = Server::default();
    let (project, file) = one.project("Carrito");
    let id = one.add(file, "KEY", "v1");
    settle(
        &mut [&mut one, &mut two, &mut three, &mut four],
        &mut server,
    );
    one.set(id, "KEY", "v2");
    one.set(id, "KEY", "v3");
    one.vault.projects().delete(project, 1).unwrap();
    let before: HashSet<_> = server.records.keys().copied().collect();
    one.sync(&mut server);
    let is_new = |id: &[u8; 16]| !before.contains(id) && server.records[id].is_history;
    let history: Vec<_> = server.records.keys().copied().filter(is_new).collect();
    // v1, v2 and v3, without knowing which one is which. Each device gets only one of them.
    assert_eq!(history.len(), 3);
    for (device, kept) in [&mut two, &mut three, &mut four].into_iter().zip(&history) {
        let mut liar = server.clone();
        for id in history.iter().filter(|id| *id != kept) {
            liar.records.get_mut(id).unwrap().payload = None;
        }
        device.sync(&mut liar);
        let rev = device.vault.projects().list_deleted().unwrap()[0].rev;
        let (_, unsure) = device.vault.projects().restore(project, rev).unwrap();
        let is_last = device.content() == ["Carrito .env KEY=v3"];
        assert!(is_last || unsure == ["KEY"], "{:?}", device.content());
    }
}

/// The server forgot the last values, so nobody can bring back the other variable for sure.
#[test]
fn a_variable_that_does_not_come_back_with_its_project_is_named() {
    for deletes_project in [true, false] {
        let [mut one, mut two] = devices();
        let mut server = Server::default();
        let (project, file) = one.project("Carrito");
        let id = one.add(file, "KEY", "old");
        one.add(file, "OTHER", "other");
        settle(&mut [&mut one, &mut two], &mut server);
        if deletes_project {
            one.vault.projects().delete(project, 1).unwrap();
        } else {
            one.vault.env_files().delete(file, 1).unwrap();
        }
        one.sync(&mut server);
        for record in server.records.values_mut().filter(|it| it.is_history) {
            record.payload = None;
        }
        two.set(id, "KEY", "new");
        let received = two.sync(&mut server);
        assert_eq!(two.content(), ["Carrito .env KEY=new"]);
        assert_eq!(received.not_restored, ["OTHER of Carrito"]);
        assert!(one.sync(&mut server).not_restored.is_empty());
    }
}

#[test]
fn a_group_that_the_server_hid_does_not_undo_what_came_later() {
    let [mut one] = devices();
    let mut server = Server::default();
    let (_, file) = one.project("Carrito");
    let id = one.add(file, "KEY", "v1");
    let gone = one.add(file, "GONE", "x");
    let hidden = server.clone();
    let send = |one: &mut Device, server: &mut Server| {
        let batch = one.vault.next_batch(&HashSet::new()).unwrap().unwrap();
        one.vault.begin_sending(&batch).unwrap();
        server.push(&batch)
    };
    assert!(send(&mut one, &mut server));
    // The answer was an error, and then the server shows what it had before.
    for value in ["v2", "v3"] {
        one.set(id, "KEY", value);
        one.pull(|after| hidden.page(after)).unwrap();
        assert!(!send(&mut one, &mut server));
    }
    one.vault.variables().delete(gone, 1).unwrap();
    assert_eq!(one.sync(&mut server).conflicts, 0);
    assert_eq!(one.content(), ["Carrito .env KEY=v3"]);
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => (0..3u8, 0..4u8, any::<u8>()).prop_map(|(who, key, value)| Step::Set(who, key, value)),
        2 => (0..3u8, 0..4u8).prop_map(|(who, key)| Step::Delete(who, key)),
        1 => (0..3u8).prop_map(Step::Restore),
        3 => (0..3u8).prop_map(Step::Sync),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Whatever each device does and in whatever order they synchronize, they end up the same.
    #[test]
    fn devices_always_agree(steps in prop::collection::vec(step(), 1..25)) {
        let mut all: [Device; 3] = devices();
        let mut server = Server::default();
        let (project, file) = all[0].project("Carrito");
        for device in &mut all {
            device.sync(&mut server);
        }
        for step in steps {
            match step {
                Step::Set(who, key, value) => {
                    let device = &mut all[usize::from(who)];
                    let (key, value) = (format!("KEY_{key}"), value.to_string());
                    let live = device.vault.variables().list(file).unwrap_or_default();
                    match live.iter().find(|it| it.data.key == key) {
                        Some(it) => device.set(it.id, &key, &value),
                        None => drop(device.vault.variables().create(file, variable(&key, &value))),
                    }
                }
                Step::Delete(who, 0) => {
                    let mut projects = all[usize::from(who)].vault.projects();
                    if let Ok(found) = projects.get(project) {
                        projects.delete(project, found.rev).unwrap();
                    }
                }
                Step::Delete(who, key) => {
                    let mut variables = all[usize::from(who)].vault.variables();
                    let live = variables.list(file).unwrap_or_default();
                    if let Some(it) = live.iter().find(|it| it.data.key == format!("KEY_{key}")) {
                        variables.delete(it.id, it.rev).unwrap();
                    }
                }
                Step::Restore(who) => {
                    let mut projects = all[usize::from(who)].vault.projects();
                    if let Some(found) = projects.list_deleted().unwrap().first() {
                        projects.restore(project, found.rev).unwrap();
                    }
                }
                Step::Sync(who) => drop(all[usize::from(who)].sync(&mut server)),
            }
        }
        for _ in 0..3 {
            for device in &mut all {
                device.sync(&mut server);
            }
        }
        let links = server.links.len();
        let expected = all[0].content();
        for device in &mut all {
            device.sync(&mut server);
            prop_assert_eq!(&device.content(), &expected);
            device.vault.verify().unwrap();
        }
        prop_assert_eq!(server.links.len(), links, "they never settle");
    }
}

#[test]
fn what_is_stored_about_synchronization_is_authenticated() {
    for change in [
        "UPDATE sync_account SET payload = CAST(x'00000000' || substr(payload, 5) AS BLOB)",
        "UPDATE sync_state SET payload = (SELECT payload FROM sync_state LIMIT 1)",
        "UPDATE sync_state SET id = randomblob(16)",
        "UPDATE sync_conflict SET found_at = found_at + 1",
    ] {
        let [mut one, mut two] = devices();
        let mut server = Server::default();
        let (_, file) = one.project("Carrito");
        let id = one.add(file, "KEY", "old");
        settle(&mut [&mut one, &mut two], &mut server);
        one.set(id, "KEY", "1");
        two.set(id, "KEY", "2");
        one.sync(&mut server);
        two.sync(&mut server);
        let raw = rusqlite::Connection::open(two.path()).unwrap();
        raw.execute_batch(change).unwrap();
        let read = two.vault.sync_account().map(drop);
        let read = read.and_then(|()| two.vault.sync_overview().map(drop));
        let read = read.and_then(|()| two.vault.sync_conflicts().map(drop));
        assert!(matches!(read, Err(Error::Integrity { .. })), "{change}");
        // The diagnosis says that everything is authentic, so it has to look here too.
        let verified = two.vault.verify();
        assert!(matches!(verified, Err(Error::Integrity { .. })), "{change}");
    }
}
