//! Without a server: what has to hold before signing in and when the network fails. The rest is in
//! `server.rs`, which needs one.
#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::io;
use std::sync::Arc;

use common::{add, password, push, unlocked};
use kryv_core::{
    Credential, Error, Kryv, Provider, Request, Response, SyncError, SyncResult, Transport,
    recovery_kit, save_recovery_kit,
};
use secrecy::{ExposeSecret, SecretString};

/// Fails the test as soon as anything tries to use the network.
struct Forbidden;

impl Transport for Forbidden {
    fn send(&self, request: &Request) -> SyncResult<Response> {
        panic!("something used the network: {}", request.url);
    }
}

struct Offline;

impl Transport for Offline {
    fn send(&self, _: &Request) -> SyncResult<Response> {
        let error = io::ErrorKind::NetworkUnreachable;
        Err(SyncError::Unreachable(error.into()))
    }
}

#[test]
fn nothing_uses_the_network_without_an_account() {
    let machine = unlocked();
    let home = machine.dir.path().join("home");
    let kryv = Kryv::new(home, Box::new(machine.store.clone()));
    let kryv = kryv.with_transport(Arc::new(Forbidden));
    let folder = machine.repository("carrito");
    std::fs::write(folder.join(".gitignore"), ".env\n").unwrap();
    std::fs::write(folder.join(".env"), "KEY=fake\n").unwrap();
    let mut workspace = kryv.open().unwrap();
    let project = add(&mut workspace, &folder);
    push(&mut workspace, &folder, &project);
    workspace.pull(&folder, project.id, &[], true).unwrap();

    assert!(workspace.account_status().unwrap().is_none());
    assert!(workspace.conflicts().unwrap().is_empty());
    for result in [
        kryv.sync(&mut workspace).map(drop),
        kryv.devices(&mut workspace).map(drop),
        kryv.sign_out(&mut workspace).map(drop),
        kryv.delete_account(&mut workspace),
        workspace.set_project_synced(project.id, false),
    ] {
        assert!(matches!(result, Err(Error::NotSignedIn)), "{result:?}");
    }
    drop(workspace);
    let new = SecretString::from("another fake tractor umbrella");
    let password = password();
    let _ = kryv
        .change_password(Credential::Password(&password), &new)
        .unwrap();
}

#[test]
fn a_sign_in_only_starts_with_a_safe_server() {
    let machine = unlocked();
    let kryv = Kryv::new(machine.dir.path().join("home"), Box::new(machine.store));
    let kryv = kryv.with_transport(Arc::new(Offline));
    for server in ["", "http://sync.example", "https://sync.example/x"] {
        let result = kryv.sign_in(server, Provider::GitHub, "PC");
        assert!(matches!(result, Err(Error::Sync(SyncError::BadServer))));
    }
    let sign_in = kryv.sign_in("https://sync.example", Provider::GitHub, "PC");
    let sign_in = sign_in.unwrap();
    assert!(
        sign_in
            .url()
            .starts_with("https://sync.example/v1/auth/start?")
    );
    // It is of no use before the browser answers.
    let result = sign_in.finish(None);
    assert!(matches!(result, Err(Error::Sync(SyncError::NotSignedIn))));
}

#[test]
fn the_recovery_kit_does_not_go_where_git_would_commit_it() {
    let machine = unlocked();
    let folder = machine.repository("shop");
    let secret_key = SecretString::from("FAKEFA-KEFAKE");
    let path = folder.join("kit.txt");
    let result = save_recovery_kit(&path, "https://sync.example", "fake-ana", &secret_key);
    assert!(result.is_err());
    assert!(!path.exists());
    std::fs::write(folder.join(".gitignore"), "kit.txt\n").unwrap();
    save_recovery_kit(&path, "https://sync.example", "fake-ana", &secret_key).unwrap();
}

#[test]
fn the_recovery_kit_is_private_and_never_replaces_a_file() {
    let machine = unlocked();
    let secret_key = SecretString::from("FAKEFA-KEFAKE");
    let path = machine.dir.path().join("kit.txt");
    save_recovery_kit(&path, "https://sync.example", "fake-ana", &secret_key).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    for part in ["https://sync.example", "fake-ana", "FAKEFA-KEFAKE"] {
        assert!(text.contains(part));
    }
    assert!(!text.contains(password().expose_secret()));
    assert!(save_recovery_kit(&path, "x", "y", &secret_key).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    let kit = recovery_kit("https://sync.example", "fake-ana", &secret_key);
    assert_eq!(kit.expose_secret(), text);
}
