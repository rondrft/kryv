//! The account, from the interface. Most of it needs a server with a simulated provider, whose
//! address is in `KRYV_TEST_SERVER`.

#![allow(clippy::unwrap_used, missing_docs)]

#[path = "../../crates/kryv-core/tests/common/browser.rs"]
mod browser;
mod common;

use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::{Machine, PASSWORD, custom_machine, password};
use kryv_app::input::{JoinProof, Method, Secret};
use kryv_app::{Event, Kind};
use kryv_core::{Request, Response, SyncResult, Transport};
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};

const SESSION: Duration = Duration::from_secs(600);

struct Forbidden;

impl Transport for Forbidden {
    fn send(&self, request: &Request) -> SyncResult<Response> {
        panic!("something used the network: {}", request.url);
    }
}

#[test]
fn a_vault_without_an_account_never_synchronizes() {
    let browse = |url: &str| panic!("something opened {url}");
    let machine = custom_machine(SESSION, browse, |kryv| {
        kryv.with_transport(Arc::new(Forbidden))
    });
    machine.app.create_vault(&PASSWORD.into()).unwrap();
    machine.app.unlock(password(PASSWORD)).unwrap();
    save(&machine, "A=fake-value\n");
    // Longer than it takes to send a change.
    thread::sleep(Duration::from_secs(7));
    let is_sync = |event: &Event| *event == Event::Synchronized;
    assert!(!machine.events.try_iter().any(|event| is_sync(&event)));
    assert!(machine.app.account().unwrap().is_none());
}

#[test]
fn a_sign_in_can_be_cancelled() {
    let machine = custom_machine(SESSION, |_| Ok(()), |kryv| kryv);
    let app = Arc::clone(&machine.app);
    let waiting = thread::spawn(move || app.sign_in("https://sync.example", Method::Github, false));
    thread::sleep(Duration::from_millis(300));
    // The window gets the focus back while there is still no vault here.
    machine.app.vault_state().unwrap();
    assert!(!waiting.is_finished());
    machine.app.cancel_sign_in();
    assert_eq!(waiting.join().unwrap().unwrap_err().kind, Kind::Cancelled);
}

#[test]
#[ignore = "needs a server"]
fn two_computers_share_an_account() {
    let user = new_user();
    let one = online(&user);
    one.app.create_vault(&PASSWORD.into()).unwrap();
    one.app.unlock(password(PASSWORD)).unwrap();
    save(&one, "KEY=first\n");

    let next = sign_in(&one);
    assert_eq!(next["kind"], "turnOn");
    // A wrong password does not mean signing in again.
    let wrong = SecretString::from("fake plum tractor umbrell4");
    let error = one.app.turn_on_sync(&wrong, true).unwrap_err();
    assert_eq!(error.kind, Kind::Credentials);
    let secret_key = one.app.turn_on_sync(&PASSWORD.into(), true).unwrap();
    let secret_key = secret_key.unwrap();
    let kit = one.dir.path().join("kit.txt");
    one.app.save_kit(&kit).unwrap();
    let is_unsaved = || view(one.app.account().unwrap())["isKeyUnsaved"].clone();
    assert_eq!(is_unsaved(), true);
    let kit = fs::read_to_string(kit).unwrap();
    assert!(kit.contains(secret_key.expose_secret()));
    assert!(!kit.contains(PASSWORD));
    one.app.forget_new_key();
    assert_eq!(is_unsaved(), false);
    let again = one.app.save_kit(&one.dir.path().join("other.txt"));
    assert_eq!(again.unwrap_err().kind, Kind::Stale);

    // Nobody asks for this one.
    one.wait_for_sync();
    let account = view(one.app.account().unwrap());
    assert_eq!(account["isSignedIn"], true);
    assert_eq!(account["isFree"], true);
    assert_eq!(
        (&account["mostProjects"], &account["mostDevices"]),
        (&json!(5), &json!(2))
    );
    assert_eq!(account["projects"][0]["state"], "synced");
    assert_eq!(account["problem"], json!(null));

    cancel_while_joining(&user, secret_key.expose_secret());

    let two = online(&user);
    let next = sign_in(&two);
    assert_eq!(next["kind"], "join");
    assert_eq!(
        (&next["needsSecretKey"], &next["replaces"]),
        (&json!(true), &json!(false))
    );
    // The window gets the focus back while the user writes.
    two.app.vault_state().unwrap();
    let error = two.app.join_account(proof(PASSWORD, None), false);
    assert_eq!(error.err().unwrap().kind, Kind::AccountSecret);
    let error = two.app.join_account(proof(PASSWORD, Some("typo")), false);
    assert_eq!(error.err().unwrap().kind, Kind::AccountSecret);
    let right = proof(PASSWORD, Some(secret_key.expose_secret()));
    let joined = view(two.app.join_account(right, false).unwrap());
    assert_eq!(joined, json!({ "previous": null, "secretKey": null }));
    assert!(two.app.vault_state().unwrap().unlocked);
    two.app.synchronize().unwrap();
    assert_eq!(value(&two), "first");

    edit(&one, "one");
    one.app.synchronize().unwrap();
    edit(&two, "two");
    two.app.synchronize().unwrap();
    let conflicts = view(two.app.conflicts().unwrap());
    assert!(!conflicts.to_string().contains("one"));
    let conflict = conflicts[0]["id"].as_str().unwrap();
    let reveal = |is_mine| two.app.reveal_conflict(conflict, is_mine).unwrap();
    assert_eq!(reveal(true).expose_secret(), "two");
    assert_eq!(reveal(false).expose_secret(), "one");
    two.app.resolve_conflict(conflict, true).unwrap();
    two.app.synchronize().unwrap();
    one.app.synchronize().unwrap();
    assert_eq!(value(&one), "two");

    let third = online(&user);
    let next = sign_in(&third);
    assert_eq!((&next["kind"], &next["most"]), (&json!("full"), &json!(2)));
    third.app.cancel_sign_in();

    let devices = view(one.app.devices().unwrap());
    let devices = devices.as_array().unwrap();
    assert_eq!(devices.len(), 2);
    let other = devices.iter().find(|it| it["isCurrent"] == false).unwrap();
    let other = other["id"].as_str().unwrap();
    one.app.revoke_device(other).unwrap();
    assert_eq!(two.app.synchronize().unwrap_err().kind, Kind::SignedOut);
    let account = view(two.app.account().unwrap());
    assert_eq!(account["isSignedIn"], false);
    assert_eq!(value(&two), "two");

    let account = view(one.app.account().unwrap());
    assert_eq!(account["isRotationDue"], true);
    let error = one.app.prepare_new_key(&wrong).unwrap_err();
    assert_eq!(error.kind, Kind::Credentials);
    let secrets = one.app.prepare_new_key(&PASSWORD.into()).unwrap();
    let kit = one.dir.path().join("new-kit.txt");
    one.app.save_kit(&kit).unwrap();
    let kit = fs::read_to_string(kit).unwrap();
    assert!(kit.contains(secrets.secret_key.expose_secret()));
    assert!(one.app.finish_new_key().is_err());
    one.app.confirm_new_key().unwrap();
    one.app.finish_new_key().unwrap();
    let account = view(one.app.account().unwrap());
    assert_eq!(
        (&account["isRotationDue"], &account["keyChange"]),
        (&json!(false), &json!(null))
    );
    edit(&one, "later");
    one.app.synchronize().unwrap();

    assert_eq!(sign_in(&two)["kind"], "connected");
    two.app.synchronize().unwrap_err();
    assert_eq!(view(two.app.account().unwrap())["isKeyChanged"], true);
    let error = two
        .app
        .accept_new_key(&PASSWORD.into(), Some(&secret_key))
        .unwrap_err();
    // The interface shows the message, because "wrong password or Secret Key" would not say what to look for.
    assert_eq!(error.kind, Kind::Other);
    assert!(error.message.contains("previous Secret Key"));
    two.app
        .accept_new_key(&PASSWORD.into(), Some(&secrets.secret_key))
        .unwrap();
    assert_eq!(value(&two), "later");
    assert_eq!(view(two.app.account().unwrap())["problem"], json!(null));

    assert!(one.app.sign_out().unwrap());
    assert_eq!(one.app.devices().unwrap_err().kind, Kind::SignedOut);
    assert_eq!(value(&one), "later");
}

/// The user cancels, or the vault is locked, while the password is being checked.
fn cancel_while_joining(user: &str, secret_key: &str) {
    let machine = online(user);
    assert_eq!(sign_in(&machine)["kind"], "join");
    let app = Arc::clone(&machine.app);
    let proof = proof(PASSWORD, Some(secret_key));
    let joining = thread::spawn(move || app.join_account(proof, false));
    thread::sleep(Duration::from_millis(20));
    machine.app.cancel_sign_in();
    let kind = joining.join().unwrap().err().unwrap().kind;
    assert!(matches!(kind, Kind::Cancelled | Kind::Stale));
    assert!(!machine.app.vault_state().unwrap().exists);
    // The place in the account is given back in another thread.
    thread::sleep(Duration::from_secs(2));
}

fn online(user: &str) -> Machine {
    let user = user.to_owned();
    let browse = move |url: &str| {
        let (url, user) = (url.to_owned(), user.clone());
        thread::spawn(move || browser::sign_in(&url, &user));
        Ok(())
    };
    custom_machine(SESSION, browse, |kryv| kryv)
}

fn sign_in(machine: &Machine) -> Value {
    let server = std::env::var("KRYV_TEST_SERVER").unwrap();
    view(machine.app.sign_in(&server, Method::Github, false).unwrap())
}

fn view(data: impl serde::Serialize) -> Value {
    serde_json::to_value(data).unwrap()
}

fn proof(password: &str, secret_key: Option<&str>) -> JoinProof {
    JoinProof::Password {
        password: Secret(password.into()),
        secret_key: secret_key.map(|key| Secret(key.into())),
        is_without_secret_key: false,
    }
}

/// Adds the project of a folder and stores its file.
fn save(machine: &Machine, content: &str) {
    let folder = machine.clone_to("shop");
    fs::write(folder.join(".env"), content).unwrap();
    machine.app.add_folder(&folder).unwrap();
    let id = view(machine.app.list_projects().unwrap())[0]["id"].clone();
    let id = id.as_str().unwrap();
    machine.app.preview_save(id, false).unwrap();
    machine.app.save_to_vault(id).unwrap();
}

/// The only variable of the only project.
fn variable(machine: &Machine) -> Value {
    let id = view(machine.app.list_projects().unwrap())[0]["id"].clone();
    let detail = machine.app.project_detail(id.as_str().unwrap()).unwrap();
    view(detail)["files"][0]["variables"][0].clone()
}

fn value(machine: &Machine) -> String {
    let variable = variable(machine);
    let value = machine.app.reveal_value(variable["id"].as_str().unwrap());
    value.unwrap().expose_secret().to_owned()
}

fn edit(machine: &Machine, value: &str) {
    let variable = variable(machine);
    let id = variable["id"].as_str().unwrap();
    let rev = u32::try_from(variable["rev"].as_u64().unwrap()).unwrap();
    let value = SecretString::from(value);
    machine
        .app
        .edit_variable(id, rev, Some(&value), None)
        .unwrap();
}

fn new_user() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let id = now.as_millis() * 100 + u128::from(NEXT.fetch_add(1, Ordering::Relaxed));
    format!("{id}:app-user")
}

impl Machine {
    fn wait_for_sync(&self) {
        while self.events.recv_timeout(Duration::from_secs(30)).unwrap() != Event::Synchronized {}
    }
}
