//! Two real sides: this client against a local server with a simulated provider.
//!
//! They need the server of the kryv-server repository, so they only run when they are asked for:
//! start `kryv.server.LocalServer` there, set `KRYV_TEST_SERVER` to its address, and use
//! `cargo test -p kryv-core --test server -- --ignored`.
#![allow(clippy::unwrap_used, clippy::print_stdout, missing_docs)]

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::{MemoryStore, add, browser, git, password, push};
use kryv_core::{
    Access, AccountProof, AccountStatus, Cancel, Credential, Distrust, Error, HttpTransport,
    KeyChange, Kryv, NewSecrets, NextStep, Project, ProjectSync, Provider, RecoveryKey, Request,
    Response, SecretKey, SyncError, SyncReport, SyncResult, Transport, VaultError, Workspace,
    password_strength,
};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use tempfile::TempDir;

type Tamper = Box<dyn FnMut(&Request, &mut Response) + Send>;
type Cut = Box<dyn FnMut(&Request) -> bool + Send>;

/// The real network, which keeps what leaves and can change what arrives.
#[derive(Default)]
struct Spy {
    real: HttpTransport,
    sent: Mutex<Vec<Request>>,
    tamper: Mutex<Option<Tamper>>,
    cut: Mutex<Option<Cut>>,
    /// The server does not get new keys, but `tamper` still answers.
    refuse: Mutex<bool>,
}

impl Transport for Spy {
    fn send(&self, request: &Request) -> SyncResult<Response> {
        self.sent.lock().unwrap().push(request.clone());
        if let Some(cut) = &mut *self.cut.lock().unwrap()
            && cut(request)
        {
            return Err(SyncError::Unreachable(std::io::ErrorKind::TimedOut.into()));
        }
        let mut response = match *self.refuse.lock().unwrap() && is_keys(request, "PUT") {
            true => Response {
                status: 409,
                body: Vec::new(),
            },
            false => self.real.send(request)?,
        };
        if let Some(tamper) = &mut *self.tamper.lock().unwrap() {
            tamper(request, &mut response);
        }
        Ok(response)
    }
}

impl Spy {
    fn tamper(&self, change: impl FnMut(&Request, &mut Response) + Send + 'static) {
        *self.tamper.lock().unwrap() = Some(Box::new(change));
    }

    /// What `is_cut` chooses does not reach the server.
    fn cut(&self, is_cut: impl FnMut(&Request) -> bool + Send + 'static) {
        *self.cut.lock().unwrap() = Some(Box::new(is_cut));
    }

    fn be_honest(&self) {
        *self.tamper.lock().unwrap() = None;
        *self.cut.lock().unwrap() = None;
    }
}

fn server() -> String {
    std::env::var("KRYV_TEST_SERVER").expect("KRYV_TEST_SERVER is not set")
}

/// Somebody who does not have an account yet.
fn new_user() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let id = now.as_micros() as u64 * 100 + NEXT.fetch_add(1, Ordering::Relaxed) % 100;
    format!("{id}:fake-user")
}

struct Pc {
    dir: TempDir,
    kryv: Kryv,
    store: MemoryStore,
    spy: Arc<Spy>,
}

impl Pc {
    /// A computer without a vault.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = MemoryStore::default();
        let spy = Arc::new(Spy::default());
        let kryv = Kryv::new(dir.path().join("home"), Box::new(store.clone()));
        let kryv = kryv.with_transport(spy.clone());
        Self {
            dir,
            kryv,
            store,
            spy,
        }
    }

    fn with_vault() -> (Self, RecoveryKey) {
        let pc = Self::new();
        let recovery = pc.kryv.init(&password()).unwrap();
        pc.kryv.unlock(Credential::Password(&password())).unwrap();
        (pc, recovery)
    }

    fn sign_in(&self, user: &str) -> Access {
        self.try_sign_in(user, None).unwrap()
    }

    fn try_sign_in(&self, user: &str, replace: Option<usize>) -> kryv_core::Result<Access> {
        let mut sign_in = self.kryv.sign_in(&server(), Provider::GitHub, "Test PC")?;
        let (url, user) = (sign_in.url().to_owned(), user.to_owned());
        let browser = std::thread::spawn(move || browser::sign_in(&url, &user));
        sign_in.wait(&Cancel::default())?;
        browser.join().unwrap();
        match (sign_in.finish(None), replace) {
            (Err(Error::Sync(SyncError::TooManyDevices { devices, .. })), Some(at)) => {
                sign_in.finish(Some(&devices[at].id))
            }
            (result, _) => result,
        }
    }

    fn turn_on(&self, user: &str) -> SecretString {
        let mut access = self.sign_in(user);
        assert_eq!(self.kryv.next_step(&access).unwrap(), NextStep::TurnOn);
        let mut workspace = self.open();
        let turned = self
            .kryv
            .turn_on(&mut workspace, &mut access, &password(), true);
        turned.unwrap().unwrap()
    }

    fn join(&self, user: &str, secret_key: &SecretString) {
        let proof = proof(password(), Some(secret_key));
        self.kryv
            .join(&mut self.sign_in(user), &proof, false)
            .unwrap();
    }

    fn open(&self) -> Workspace {
        self.kryv.open().unwrap()
    }

    fn sync(&self) -> SyncReport {
        self.kryv.sync(&mut self.open()).unwrap()
    }

    /// A project with one file, and its folder.
    fn project(&self, name: &str, env: &str) -> Project {
        let folder = self.dir.path().join(name);
        fs::create_dir_all(&folder).unwrap();
        git(&folder, &["init", "-q"]);
        let remote = format!("https://git.example/acme/{name}.git");
        git(&folder, &["remote", "add", "origin", &remote]);
        fs::write(folder.join(".gitignore"), ".env\n").unwrap();
        fs::write(folder.join(".env"), env).unwrap();
        let mut workspace = self.open();
        let project = add(&mut workspace, &folder);
        push(&mut workspace, &folder, &project);
        project
    }

    fn set(&self, project: &str, key: &str, value: &str) {
        let mut workspace = self.open();
        let project = workspace.find_project(project).unwrap();
        let detail = workspace.detail(project.id).unwrap();
        let variables = &detail.files[0].variables;
        let variable = variables.iter().find(|it| it.key == key).unwrap();
        let value = SecretString::from(value);
        workspace
            .edit_variable(variable.id, variable.rev, Some(&value), None)
            .unwrap();
    }

    fn values(&self) -> Vec<String> {
        let mut workspace = self.open();
        let mut values = Vec::new();
        for (project, _) in workspace.list_projects().unwrap() {
            for file in workspace.detail(project.id).unwrap().files {
                for variable in file.variables {
                    let value = workspace.reveal(variable.id).unwrap();
                    let value = value.expose_secret();
                    values.push(format!("{} {}={value}", project.data.name, variable.key));
                }
            }
        }
        values.sort();
        values
    }
}

fn proof(password: SecretString, secret_key: Option<&SecretString>) -> AccountProof {
    let parse = |key: &SecretString| SecretKey::parse(key.expose_secret()).unwrap();
    AccountProof::Password {
        password,
        secret_key: secret_key.map(parse),
        is_without_secret_key: false,
    }
}

/// Two computers of the same user, with one project.
fn two() -> (Pc, Pc, String, SecretString) {
    let user = new_user();
    let (one, _) = Pc::with_vault();
    one.project("carrito", "KEY=old\nOTHER=same\n");
    let secret_key = one.turn_on(&user);
    one.sync();
    let two = Pc::new();
    two.join(&user, &secret_key);
    two.sync();
    (one, two, user, secret_key)
}

#[test]
#[ignore = "needs a server"]
fn two_computers_share_everything_and_keep_both_sides_of_a_conflict() {
    let (one, two, ..) = two();
    assert_eq!(two.values(), ["carrito KEY=old", "carrito OTHER=same"]);
    assert_eq!(two.values(), one.values());
    let status = two.open().account_status().unwrap().unwrap();
    assert!(status.is_signed_in && status.has_secret_key);
    assert_eq!(status.login, "fake-user");
    assert_eq!(status.projects[0].2, ProjectSync::Synced);
    assert!(!status.last_change.unwrap().1);

    one.set("carrito", "KEY", "from one");
    two.set("carrito", "KEY", "from two");
    two.set("carrito", "OTHER", "changed");
    one.sync();
    assert_eq!(two.sync().conflicts, 1);
    assert_eq!(
        two.values(),
        ["carrito KEY=from one", "carrito OTHER=changed"]
    );
    let mut workspace = two.open();
    let conflict = workspace.conflicts().unwrap().remove(0);
    assert_eq!(
        (conflict.project.as_str(), conflict.file.as_str()),
        ("carrito", ".env")
    );
    assert_eq!(conflict.mine.value.expose_secret(), "from two");
    let history = workspace.history(conflict.id).unwrap();
    assert!(history.len() >= 2);
    workspace.resolve_conflict(conflict.id, true).unwrap();
    drop(workspace);
    two.sync();
    one.sync();
    assert_eq!(
        one.values(),
        ["carrito KEY=from two", "carrito OTHER=changed"]
    );
    assert_eq!(one.sync(), SyncReport::default());
}

#[test]
#[ignore = "needs a server"]
fn a_revoked_computer_loses_access_at_once_and_keeps_its_vault() {
    let (one, two, user, secret_key) = two();
    let mut workspace = one.open();
    let devices = one.kryv.devices(&mut workspace).unwrap();
    assert_eq!(devices.len(), 2);
    let other = devices.iter().find(|it| !it.is_current).unwrap();
    one.kryv.revoke_device(&mut workspace, &other.id).unwrap();
    drop(workspace);
    one.set("carrito", "KEY", "after");
    one.sync();

    let result = two.kryv.sync(&mut two.open());
    assert!(matches!(result, Err(Error::Sync(SyncError::Revoked))));
    let result = two.kryv.sync(&mut two.open());
    assert!(matches!(result, Err(Error::NotSignedIn)));
    assert_eq!(two.values(), ["carrito KEY=old", "carrito OTHER=same"]);

    // Signing in again continues from where it was.
    let access = two.sign_in(&user);
    assert_eq!(two.kryv.next_step(&access).unwrap(), NextStep::Reconnect);
    two.kryv.reconnect(&mut two.open(), access).unwrap();
    two.sync();
    assert_eq!(two.values(), one.values());
    let _ = secret_key;
}

#[test]
#[ignore = "needs a server"]
fn a_formatted_computer_gets_everything_back() {
    let user = new_user();
    let (old, _) = Pc::with_vault();
    old.project("carrito", "KEY=value\n");
    let secret_key = old.turn_on(&user);
    old.sync();
    drop(old);

    let new = Pc::new();
    let access = new.sign_in(&user);
    let step = NextStep::Join {
        needs_secret_key: true,
        replaces: false,
    };
    assert_eq!(new.kryv.next_step(&access).unwrap(), step);
    drop(access);
    let other = SecretKey::generate().unwrap().to_display();
    let wrong = SecretString::from("fake plum tractor umbrell4");
    for bad in [
        proof(wrong, Some(&secret_key)),
        proof(password(), Some(&other)),
        proof(password(), None),
    ] {
        let result = new.kryv.join(&mut new.sign_in(&user), &bad, false);
        assert!(matches!(result, Err(Error::WrongAccountSecret)));
        assert!(!new.kryv.exists().unwrap());
    }
    // None of those attempts took the place of a device.
    new.join(&user, &secret_key);
    assert_eq!(new.kryv.devices(&mut new.open()).unwrap().len(), 2);
    assert!(new.sync().received > 0);
    assert_eq!(new.values(), ["carrito KEY=value"]);

    // The folder is recognized by its remote.
    let folder = new.dir.path().join("work").join("shop");
    fs::create_dir_all(&folder).unwrap();
    git(&folder, &["init", "-q"]);
    let remote = "git@git.example:acme/carrito.git";
    git(&folder, &["remote", "add", "origin", remote]);
    fs::write(folder.join(".gitignore"), ".env\n").unwrap();
    let mut workspace = new.open();
    workspace.add_root(&new.dir.path().join("work"), 2).unwrap();
    let suggestion = workspace.suggestions().unwrap().remove(0);
    assert_eq!(suggestion.project.data.name, "carrito");
    let (_, found) = &suggestion.folders[0];
    workspace.accept(found, suggestion.project.id).unwrap();
    let written = fs::read_to_string(folder.join(".env")).unwrap();
    assert_eq!(written, "KEY=value\n");
}

#[test]
#[ignore = "needs a server"]
fn the_recovery_key_opens_the_account_and_replaces_what_was_lost() {
    let user = new_user();
    let (old, recovery) = Pc::with_vault();
    old.project("carrito", "KEY=value\n");
    let lost = old.turn_on(&user);
    old.sync();

    let new = Pc::new();
    let new_password = SecretString::from("another fake tractor umbrella");
    let by_recovery = AccountProof::Recovery {
        recovery,
        new_password: new_password.clone(),
    };
    let joined = new.kryv.join(&mut new.sign_in(&user), &by_recovery, false);
    let secret_key = joined.unwrap().secret_key.unwrap();
    new.sync();
    assert_eq!(new.values(), ["carrito KEY=value"]);

    let third = Pc::new();
    let old_proof = proof(password(), Some(&lost));
    let mut access = third.try_sign_in(&user, Some(0)).unwrap();
    let result = third.kryv.join(&mut access, &old_proof, false);
    assert!(matches!(result, Err(Error::WrongAccountSecret)));
    let proof = proof(new_password, Some(&secret_key));
    third.kryv.join(&mut access, &proof, false).unwrap();
}

#[test]
#[ignore = "needs a server"]
fn another_vault_is_only_replaced_when_the_user_says_so() {
    let (one, _, user, secret_key) = two();
    let (other, _) = Pc::with_vault();
    other.project("separate", "MINE=1\n");
    let mut access = other.try_sign_in(&user, Some(1)).unwrap();
    let step = other.kryv.next_step(&access).unwrap();
    assert!(matches!(step, NextStep::Join { replaces: true, .. }));
    let proof = proof(password(), Some(&secret_key));
    let result = other.kryv.join(&mut access, &proof, false);
    assert!(matches!(result, Err(Error::VaultExists)));
    assert_eq!(other.values(), ["separate MINE=1"]);

    let previous = other.kryv.join(&mut access, &proof, true).unwrap().previous;
    assert!(previous.unwrap().is_file());
    other.sync();
    assert_eq!(other.values(), one.values());
}

#[test]
#[ignore = "needs a server"]
fn a_new_password_reaches_the_account() {
    let (one, _, user, secret_key) = two();
    let new = SecretString::from("another fake tractor umbrella");
    let _ = one
        .kryv
        .change_password(Credential::Password(&password()), &new)
        .unwrap();
    let status = one.open().account_status().unwrap().unwrap();
    assert!(status.is_password_pending);
    one.sync();
    let status = one.open().account_status().unwrap().unwrap();
    assert!(!status.is_password_pending);

    let third = Pc::new();
    let mut access = third.try_sign_in(&user, Some(1)).unwrap();
    let old = proof(password(), Some(&secret_key));
    let result = third.kryv.join(&mut access, &old, false);
    assert!(matches!(result, Err(Error::WrongAccountSecret)));
    let right = proof(new.clone(), Some(&secret_key));
    third.kryv.join(&mut access, &right, false).unwrap();

    // A new Secret Key in one computer, and then a new password in the other: the second one does
    // not know the new Secret Key, so it must not replace the copy.
    let latest = third
        .kryv
        .change_secret_key(&mut third.open(), &new, true)
        .unwrap()
        .unwrap();
    let last = SecretString::from("one more fake tractor umbrella");
    let _ = one
        .kryv
        .change_password(Credential::Password(&new), &last)
        .unwrap();
    assert!(one.sync().is_password_elsewhere);
    let fourth = Pc::new();
    let mut access = fourth.try_sign_in(&user, Some(0)).unwrap();
    let right = proof(new.clone(), Some(&latest));
    fourth.kryv.join(&mut access, &right, false).unwrap();

    let weak = fourth
        .kryv
        .change_secret_key(&mut fourth.open(), &last, true);
    assert!(matches!(
        weak,
        Err(Error::Vault(VaultError::InvalidCredentials))
    ));
}

#[test]
#[ignore = "needs a server"]
fn the_plan_limits_projects_and_devices_but_never_the_vault() {
    let user = new_user();
    let (one, _) = Pc::with_vault();
    for name in ["a", "b", "c", "d", "e", "f"] {
        one.project(name, "KEY=1\n");
    }
    let secret_key = one.turn_on(&user);
    assert_eq!(one.sync().left_out, ["f"]);
    assert_eq!(one.values().len(), 6);
    let mut workspace = one.open();
    let status = workspace.account_status().unwrap().unwrap();
    let states: Vec<_> = status.projects.iter().map(|it| it.2).collect();
    assert_eq!(states[..5], [ProjectSync::Synced; 5]);
    assert_eq!(states[5], ProjectSync::New);
    assert!(!status.entitlements.projects.has_room(5));

    // Leaving one out makes room for another.
    let first = status.projects[0].0;
    workspace.set_project_synced(first, false).unwrap();
    drop(workspace);
    assert!(one.sync().left_out.is_empty());

    let two = Pc::new();
    two.join(&user, &secret_key);
    two.sync();
    assert_eq!(two.values().len(), 5);
    let third = Pc::new();
    let result = third.try_sign_in(&user, None);
    let Err(Error::Sync(SyncError::TooManyDevices { most, devices })) = result else {
        panic!("a third device was accepted");
    };
    assert_eq!((most, devices.len()), (2, 2));
}

#[test]
#[ignore = "needs a server"]
fn tokens_are_renewed_and_useless_for_anybody_else() {
    let (one, two, ..) = two();
    // The server stops accepting the token before the client expects it.
    let mut is_first = true;
    one.spy.tamper(move |request, response| {
        if request.url.ends_with("/v1/account") && std::mem::take(&mut is_first) {
            response.status = 401;
            response.body = br#"{"error":"session"}"#.to_vec();
        }
    });
    one.sync();
    one.spy.be_honest();
    let sent = one.spy.sent.lock().unwrap().clone();
    let mut renewals = sent.iter().filter(|it| it.url.ends_with("/renew"));
    let renewal = renewals.next_back().unwrap().clone();
    let read = sent.iter().rfind(|it| it.url.contains("/pull")).unwrap();

    // Exactly the same requests again, as whoever could see them would send them.
    let thief = HttpTransport::new();
    assert_eq!(thief.send(read).unwrap().status, 401);
    // A stolen token without the key of the device.
    let mut stolen = read.clone();
    let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    stolen.headers[1].1 = format!("{:013}", time.as_millis());
    stolen.headers[2].1 = URL_SAFE_NO_PAD.encode([7; 16]);
    assert_eq!(thief.send(&stolen).unwrap().status, 401);
    let token_of = |request: &Request| request.headers[0].1.clone();
    let mut mixed = two.spy.sent.lock().unwrap().last().unwrap().clone();
    mixed.headers[0].1 = token_of(read);
    assert_eq!(thief.send(&mixed).unwrap().status, 401);
    assert_eq!(thief.send(&renewal).unwrap().status, 401);
    // None of that expels the owner.
    one.sync();
}

/// Restoring an old copy of the data folder brings back tokens that were already replaced.
#[test]
#[ignore = "needs a server"]
fn a_repeated_refresh_token_ends_the_session() {
    let (one, ..) = two();
    let home = one.dir.path().join("home");
    let copy = one.dir.path().join("copy");
    copy_folder(&home, &copy);
    let end_soon = || {
        let mut is_first = true;
        move |request: &Request, response: &mut Response| {
            if request.url.ends_with("/v1/account") && std::mem::take(&mut is_first) {
                response.status = 401;
                response.body = br#"{"error":"session"}"#.to_vec();
            }
        }
    };
    one.spy.tamper(end_soon());
    one.sync();
    let store = Box::new(one.store.clone());
    let stolen = Kryv::new(copy.clone(), store).with_transport(one.spy.clone());
    one.spy.tamper(end_soon());
    let result = stolen.sync(&mut stolen.open().unwrap());
    assert!(matches!(result, Err(Error::Sync(SyncError::SessionEnded))));
    one.spy.be_honest();
    let result = one.kryv.sync(&mut one.open());
    assert!(matches!(result, Err(Error::Sync(SyncError::SessionEnded))));

    // Without the protection of this computer, the copy cannot even sign.
    let other = Kryv::new(copy, Box::new(MemoryStore::default()));
    other.unlock(Credential::Password(&password())).unwrap();
    let mut workspace = other.open().unwrap();
    assert!(workspace.account_status().unwrap().is_some());
    let result = other.sync(&mut workspace);
    assert!(matches!(
        result,
        Err(Error::OtherComputer | Error::NotSignedIn)
    ));
}

fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        fs::copy(&path, to.join(path.file_name().unwrap())).unwrap();
    }
}

/// Everything that a server could do with what it returns, on the real protocol.
#[test]
#[ignore = "needs a server"]
fn tampered_answers_change_nothing() {
    type Change = fn(&mut Value);
    let changes: [(&str, Change); 9] = [
        ("swapped records", |page| {
            let records = page["records"].as_array_mut().unwrap();
            let first = records[0]["payload"].take();
            records[0]["payload"] = records[1]["payload"].take();
            records[1]["payload"] = first;
        }),
        ("a dropped record", |page| {
            page["records"].as_array_mut().unwrap().clear();
        }),
        ("reordered links", |page| {
            page["links"].as_array_mut().unwrap().reverse();
        }),
        ("a repeated link", |page| {
            let first = page["links"][0].clone();
            page["links"].as_array_mut().unwrap().push(first);
        }),
        ("a dropped link", |page| {
            page["links"].as_array_mut().unwrap().remove(0);
        }),
        ("no news", |page| {
            page["links"].as_array_mut().unwrap().clear();
            page["records"].as_array_mut().unwrap().clear();
        }),
        ("an older end", |page| page["seq"] = 0.into()),
        ("a changed record", |page| {
            let payload = page["records"][0]["payload"].as_str().unwrap();
            let changed = format!("AAAA{}", &payload[4..]);
            page["records"][0]["payload"] = changed.into();
        }),
        ("another revision", |page| {
            page["records"][0]["rev"] = 99.into()
        }),
    ];
    let (one, two, ..) = two();
    one.set("carrito", "KEY", "new");
    one.sync();
    one.set("carrito", "OTHER", "new");
    one.sync();
    let before = two.values();
    for (name, change) in changes {
        two.spy.tamper(move |request, response| {
            if request.url.contains("/pull") {
                let mut page = serde_json::from_slice(&response.body).unwrap();
                change(&mut page);
                response.body = serde_json::to_vec(&page).unwrap();
            }
        });
        let result = two.kryv.sync(&mut two.open());
        let is_noticed = matches!(result, Err(Error::Vault(VaultError::Untrusted(_))));
        assert!(is_noticed, "{name}: {result:?}");
        assert_eq!(two.values(), before, "{name}");
    }
    two.spy.be_honest();
    two.sync();
    // As if the account had never had anything.
    two.spy.tamper(|request, response| {
        if request.url.contains("/pull") {
            let zeros = URL_SAFE_NO_PAD.encode([0; 32]);
            let empty = serde_json::json!({
                "links": [], "records": [], "seq": 0, "head": zeros, "more": false
            });
            response.body = serde_json::to_vec(&empty).unwrap();
        }
    });
    let result = two.kryv.sync(&mut two.open());
    assert!(matches!(
        result,
        Err(Error::Vault(VaultError::Untrusted(Distrust::Rollback)))
    ));
    two.spy.be_honest();
    two.sync();
    assert_eq!(two.values(), one.values());
}

/// A server that says that it accepted something else.
#[test]
#[ignore = "needs a server"]
fn a_false_confirmation_is_noticed() {
    let (one, ..) = two();
    one.set("carrito", "KEY", "new");
    one.spy.tamper(|request, response| {
        if request.url.ends_with("/push") && response.status == 200 {
            let zeros = URL_SAFE_NO_PAD.encode([0; 32]);
            response.body = format!(r#"{{"seq":2,"head":"{zeros}"}}"#).into_bytes();
        }
    });
    let result = one.kryv.sync(&mut one.open());
    assert!(matches!(
        result,
        Err(Error::Vault(VaultError::Untrusted(_)))
    ));
    one.spy.be_honest();
    assert_eq!(one.sync().conflicts, 0);
}

#[test]
#[ignore = "needs a server"]
fn only_a_recent_sign_in_of_the_same_account_is_enough() {
    let (one, _, user, _) = two();
    let sign_in = |user: &str| {
        let again = one.kryv.sign_in_again(&one.open(), Provider::GitHub, "PC");
        let mut again = again.unwrap();
        let (url, user) = (again.url().to_owned(), user.to_owned());
        let browser = std::thread::spawn(move || browser::sign_in(&url, &user));
        again.wait(&Cancel::default()).unwrap();
        browser.join().unwrap();
        again.finish(None)
    };
    assert!(sign_in(&new_user()).is_err());
    one.sync();
    let access = sign_in(&user).unwrap();
    one.kryv.reconnect(&mut one.open(), access).unwrap();
    one.sync();
    assert_eq!(one.kryv.devices(&mut one.open()).unwrap().len(), 2);

    one.kryv.delete_account(&mut one.open()).unwrap();
    assert!(one.open().account_status().unwrap().is_none());
    assert_eq!(one.values().len(), 2);
    let access = one.sign_in(&user);
    assert_eq!(one.kryv.next_step(&access).unwrap(), NextStep::TurnOn);
}

#[test]
#[ignore = "needs a server"]
fn signing_out_and_refusing_leave_the_vault_alone() {
    let (one, two, user, _) = two();
    assert!(two.kryv.sign_out(&mut two.open()).unwrap());
    assert_eq!(one.kryv.devices(&mut one.open()).unwrap().len(), 1);
    assert_eq!(two.values(), one.values());

    let mut sign_in = two.kryv.sign_in(&server(), Provider::GitHub, "PC").unwrap();
    let url = sign_in.url().to_owned();
    let browser = std::thread::spawn(move || browser::finish(&url, &user, "no"));
    let result = sign_in.wait(&Cancel::default());
    assert!(matches!(result, Err(Error::Sync(SyncError::NotSignedIn))));
    assert!(browser.join().unwrap().contains("Not signed in"));
}

/// Looks for anything readable in every byte that left, however it was encoded.
#[test]
#[ignore = "needs a server"]
fn the_server_never_receives_anything_that_it_can_read() {
    let user = new_user();
    let (one, recovery) = Pc::with_vault();
    let project = one.project("zanahoria", "PEREJIL=berenjena-secreta\n");
    let mut workspace = one.open();
    let detail = workspace.detail(project.id).unwrap();
    let variable = &detail.files[0].variables[0];
    let note = Some("describe-calabaza");
    let value = SecretString::from("remolacha-secreta");
    workspace
        .edit_variable(variable.id, variable.rev, Some(&value), note)
        .unwrap();
    drop(workspace);
    let secret_key = one.turn_on(&user);
    one.sync();
    one.set("zanahoria", "PEREJIL", "tercera-secreta");
    let new = SecretString::from("another fake tractor umbrella");
    let _ = one
        .kryv
        .change_password(Credential::Password(&password()), &new)
        .unwrap();
    one.sync();
    let mut workspace = one.open();
    let found = workspace.find_project("zanahoria").unwrap();
    workspace.remove_project(&found).unwrap();
    drop(workspace);
    one.sync();

    let id = project.id.to_string();
    let id_bytes: Vec<u8> = {
        let digits: String = id.chars().filter(char::is_ascii_hexdigit).collect();
        let byte = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).unwrap();
        (0..digits.len()).step_by(2).map(byte).collect()
    };
    let texts = [
        "zanahoria",
        "git.example",
        "acme",
        "PEREJIL",
        "secreta",
        "calabaza",
        ".env",
        password().expose_secret(),
        new.expose_secret(),
        secret_key.expose_secret(),
        recovery.to_display().expose_secret(),
        &id,
    ]
    .map(str::to_owned);
    let mut needles: Vec<Vec<u8>> = vec![id_bytes];
    for text in &texts {
        needles.push(text.clone().into_bytes());
        needles.push(text.to_lowercase().replace('-', "").into_bytes());
        needles.push(text.encode_utf16().flat_map(u16::to_le_bytes).collect());
        needles.push(kryv_crypto::sha256(&[text.as_bytes()]).to_vec());
    }
    let sent = one.spy.sent.lock().unwrap();
    let mut paths = BTreeSet::new();
    let mut payloads = 0;
    for request in sent.iter() {
        let path = request.url.strip_prefix(&server()).unwrap();
        paths.insert(path.split('?').next().unwrap().to_owned());
        let mut views = vec![request.url.clone().into_bytes(), request.body.clone()];
        views.extend(
            request
                .headers
                .iter()
                .map(|(_, it)| it.clone().into_bytes()),
        );
        if !request.body.is_empty() {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            let mut strings = Vec::new();
            collect(&body, &mut strings);
            for text in strings {
                let decoded = URL_SAFE_NO_PAD.decode(&text);
                payloads += usize::from(decoded.is_ok());
                views.extend(decoded.ok());
                views.push(text.into_bytes());
            }
        }
        for view in views {
            let lower = view.to_ascii_lowercase();
            for needle in &needles {
                let has = |view: &[u8]| view.windows(needle.len()).any(|part| part == needle);
                assert!(!has(&view) && !has(&lower), "{path} has something readable");
            }
        }
    }
    assert!(payloads > 20);
    // Nothing else was asked, so there is nothing that this test did not look at.
    let expected = [
        "/v1/account",
        "/v1/auth/session",
        "/v1/keys",
        "/v1/sync/pull",
        "/v1/sync/push",
    ];
    assert_eq!(paths.into_iter().collect::<Vec<_>>(), expected);
    // Neither does what the push says besides the ciphertext: no names of fields to spare.
    let push = sent.iter().find(|it| it.url.ends_with("/push")).unwrap();
    let push: Value = serde_json::from_slice(&push.body).unwrap();
    let keys = |value: &Value| {
        value
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(
        keys(&push),
        ["code", "generation", "link", "previous", "records"]
    );
    let expected = ["base", "deleted", "history", "id", "payload", "project"];
    assert_eq!(keys(&push["records"][0]), expected);
}

fn collect(value: &Value, strings: &mut Vec<String>) {
    match value {
        Value::String(text) => strings.push(text.clone()),
        Value::Array(values) => values.iter().for_each(|it| collect(it, strings)),
        Value::Object(values) => values.values().for_each(|it| collect(it, strings)),
        _ => {}
    }
}

#[test]
#[ignore = "needs a server"]
fn the_ways_to_sign_in_are_managed_and_never_run_out() {
    let user = new_user();
    let (one, _) = Pc::with_vault();
    one.turn_on(&user);
    let mut workspace = one.open();
    let ways = one.kryv.ways_in(&mut workspace).unwrap();
    assert!(ways.has_github && ways.passkeys.is_empty());
    assert_eq!(ways.recovery_codes, 0);
    let codes = one.kryv.create_recovery_codes(&mut workspace).unwrap();
    assert_eq!(codes.len(), 8);
    let ways = one.kryv.ways_in(&mut workspace).unwrap();
    assert_eq!(ways.recovery_codes, 8);
    let page = one.kryv.add_passkey(&mut workspace, "Fake key").unwrap();
    let server = std::env::var("KRYV_TEST_SERVER").unwrap();
    assert!(page.starts_with(&format!("{server}/v1/passkeys/add#")));
    let result = one.kryv.disconnect_github(&mut workspace);
    assert!(matches!(result, Err(Error::Sync(SyncError::LastWayIn))));
    let result = one.kryv.remove_passkey(&mut workspace, &[7; 16]);
    assert!(matches!(result, Err(Error::Sync(SyncError::NotFound))));
}

/// Starting again as if nothing had happened would hide it from the user.
#[test]
#[ignore = "needs a server"]
fn an_account_that_claims_to_be_empty_is_not_filled_again() {
    let (one, _, user, _) = two();
    one.kryv.sign_out(&mut one.open()).unwrap();
    one.spy.tamper(|request, response| {
        if request.url.ends_with("/v1/keys") {
            response.status = 404;
            response.body = br#"{"error":"not_found"}"#.to_vec();
        }
    });
    let access = one.sign_in(&user);
    assert!(matches!(
        one.kryv.next_step(&access),
        Err(Error::Vault(VaultError::Untrusted(Distrust::Rollback)))
    ));
}

/// The version of the keys comes from the server, so it does not prove that nothing was sent.
#[test]
#[ignore = "needs a server"]
fn a_server_cannot_make_a_computer_forget_what_it_saw() {
    let user = new_user();
    let (one, _) = Pc::with_vault();
    one.project("carrito", "KEY=old\n");
    one.spy.tamper(|request, response| {
        if request.method == "PUT" && request.url.ends_with("/v1/keys") {
            response.body = br#"{"version":0}"#.to_vec();
        }
    });
    let mut access = one.sign_in(&user);
    // Whether it is accepted or not, this computer has already sent its vault.
    let _ = one
        .kryv
        .turn_on(&mut one.open(), &mut access, &password(), true);
    let _ = one.kryv.sync(&mut one.open());
    let new = SecretString::from("another fake tractor umbrella");
    let _ = one
        .kryv
        .change_password(Credential::Password(&password()), &new);
    one.spy.tamper(|request, response| {
        if request.method == "PUT" && request.url.ends_with("/v1/keys") {
            response.status = 409;
            response.body = br#"{"error":"conflict"}"#.to_vec();
        }
    });
    let _ = one.kryv.sync(&mut one.open());
    let status = one.open().account_status().unwrap();
    assert!(status.is_some(), "the account was forgotten");
}

fn is_keys(request: &Request, method: &str) -> bool {
    request.method == method && request.url.ends_with("/v1/keys")
}

/// The server gets the new keys, but this computer does not know, and then there is no network.
fn lose_the_answer_about_keys(spy: &Spy) {
    let mut is_down = false;
    spy.tamper(|request, response| {
        if is_keys(request, "PUT") {
            assert_eq!(response.status, 200);
            response.status = 502;
        }
    });
    spy.cut(move |request| {
        let is_cut = is_down;
        is_down |= is_keys(request, "PUT");
        is_cut
    });
}

/// The server answers that somebody else was first, and then does not say what it has.
fn fail_the_question_about_keys(spy: &Spy) {
    spy.be_honest();
    spy.tamper(|request, response| {
        if is_keys(request, "GET") {
            response.status = 503;
        }
    });
}

fn opens_the_account(user: &str, password: &SecretString, secret_key: &SecretString) -> bool {
    let pc = Pc::new();
    let proof = proof(password.clone(), Some(secret_key));
    // The free plan has two places, and this one is given back.
    let mut access = pc.try_sign_in(user, Some(0)).unwrap();
    match pc.kryv.join(&mut access, &proof, false) {
        Ok(_) => true,
        Err(Error::WrongAccountSecret) => false,
        Err(error) => panic!("{error:?}"),
    }
}

/// Only what the server has can say that the keys of here are not the ones of the account.
#[test]
#[ignore = "needs a server"]
fn a_conflict_that_nobody_explains_changes_nothing() {
    let user = new_user();
    let (one, _) = Pc::with_vault();
    one.project("carrito", "KEY=value\n");
    let mut access = one.sign_in(&user);
    lose_the_answer_about_keys(&one.spy);
    let turned_on = one
        .kryv
        .turn_on(&mut one.open(), &mut access, &password(), true);
    turned_on.unwrap().unwrap();
    fail_the_question_about_keys(&one.spy);
    assert!(one.kryv.sync(&mut one.open()).is_err());
    one.spy.be_honest();
    assert!(!one.sync().is_password_elsewhere);

    lose_the_answer_about_keys(&one.spy);
    let changed = one
        .kryv
        .change_secret_key(&mut one.open(), &password(), true);
    let second = changed.unwrap().unwrap();
    fail_the_question_about_keys(&one.spy);
    assert!(one.kryv.sync(&mut one.open()).is_err());
    one.spy.be_honest();
    assert!(!one.sync().is_password_elsewhere);
    // The vault has the right one, because it wraps the keys again with it.
    let new = SecretString::from("another fake tractor umbrella");
    let _ = one
        .kryv
        .change_password(Credential::Password(&password()), &new)
        .unwrap();
    one.sync();
    assert!(opens_the_account(&user, &new, &second));
}

#[test]
#[ignore = "needs a server"]
fn a_password_that_changes_after_a_lost_answer_reaches_the_account() {
    let user = new_user();
    let (one, _) = Pc::with_vault();
    let mut access = one.sign_in(&user);
    lose_the_answer_about_keys(&one.spy);
    let turned_on = one
        .kryv
        .turn_on(&mut one.open(), &mut access, &password(), true);
    turned_on.unwrap().unwrap();
    let mut last = password();
    for text in ["another fake tractor umbrella", "a third fake plum lantern"] {
        one.spy.be_honest();
        let new = SecretString::from(text);
        let _ = one
            .kryv
            .change_password(Credential::Password(&last), &new)
            .unwrap();
        last = new;
        let report = one.sync();
        assert!(!report.is_password_elsewhere);
        lose_the_answer_about_keys(&one.spy);
        let key = one
            .kryv
            .change_secret_key(&mut one.open(), &last, true)
            .unwrap()
            .unwrap();
        one.spy.be_honest();
        let newer = SecretString::from(format!("{text} again"));
        let _ = one
            .kryv
            .change_password(Credential::Password(&last), &newer)
            .unwrap();
        assert!(!one.sync().is_password_elsewhere);
        assert!(!opens_the_account(&user, &last, &key));
        // That took the place of this computer.
        one.kryv
            .reconnect(&mut one.open(), one.try_sign_in(&user, Some(0)).unwrap())
            .unwrap();
        last = newer;
    }
}

#[test]
#[ignore = "needs a server"]
fn an_account_that_cannot_be_turned_on_does_not_erase_the_previous_one() {
    let user = new_user();
    let (one, _) = Pc::with_vault();
    one.project("carrito", "KEY=value\n");
    one.turn_on(&user);
    one.sync();
    one.kryv.sign_out(&mut one.open()).unwrap();
    let before = one.open().account_status().unwrap().unwrap();

    let mut access = one.sign_in(&new_user());
    one.spy.tamper(|request, response| {
        if is_keys(request, "PUT") {
            response.status = 429;
            response.body = br#"{"error":"slow","seconds":5}"#.to_vec();
        } else if is_keys(request, "GET") {
            response.status = 404;
        }
    });
    let turned_on = one
        .kryv
        .turn_on(&mut one.open(), &mut access, &password(), true);
    assert!(turned_on.is_err());
    one.spy.be_honest();
    let after = one.open().account_status().unwrap().unwrap();
    assert_eq!(after.last_change, before.last_change);
    assert_eq!(after.projects, before.projects);
    let access = one.sign_in(&user);
    assert_eq!(one.kryv.next_step(&access).unwrap(), NextStep::Reconnect);
}

#[test]
#[ignore = "needs a server"]
fn an_account_that_never_got_the_vault_can_continue_after_signing_out() {
    let user = new_user();
    let (one, _) = Pc::with_vault();
    let mut access = one.sign_in(&user);
    let mut is_down = false;
    one.spy.cut(move |request| {
        is_down |= is_keys(request, "PUT");
        is_down
    });
    let turned_on = one
        .kryv
        .turn_on(&mut one.open(), &mut access, &password(), true);
    let secret_key = turned_on.unwrap().unwrap();
    one.spy.be_honest();
    one.kryv.sign_out(&mut one.open()).unwrap();
    let access = one.sign_in(&user);
    assert_eq!(one.kryv.next_step(&access).unwrap(), NextStep::Reconnect);
    one.kryv.reconnect(&mut one.open(), access).unwrap();
    one.sync();
    assert!(opens_the_account(&user, &password(), &secret_key));
}

/// The user believes that nobody can use the old password any more.
#[test]
#[ignore = "needs a server"]
fn a_new_secret_key_does_not_bring_back_an_old_password() {
    let user = new_user();
    let (one, _) = Pc::with_vault();
    let first = one.turn_on(&user);
    one.sync();
    let new = SecretString::from("another fake tractor umbrella");
    let other = Kryv::new(one.dir.path().join("home"), Box::new(one.store.clone()));
    let next = new.clone();
    let mut is_first = true;
    one.spy.tamper(move |request, _| {
        if is_keys(request, "GET") && std::mem::take(&mut is_first) {
            let _ = other
                .change_password(Credential::Password(&password()), &next)
                .unwrap();
        }
    });
    let changed = one
        .kryv
        .change_secret_key(&mut one.open(), &password(), true);
    one.spy.be_honest();
    one.sync();
    assert!(changed.is_err());
    assert!(!opens_the_account(&user, &password(), &first));
}

#[test]
#[ignore = "needs a server"]
fn a_recovery_whose_answer_is_lost_still_gives_the_new_key() {
    let user = new_user();
    let (one, recovery) = Pc::with_vault();
    one.turn_on(&user);
    one.sync();
    let two = Pc::new();
    let mut access = two.sign_in(&user);
    lose_the_answer_about_keys(&two.spy);
    let new = SecretString::from("another fake tractor umbrella");
    let by_recovery = AccountProof::Recovery {
        recovery,
        new_password: new.clone(),
    };
    let joined = two.kryv.join(&mut access, &by_recovery, false).unwrap();
    two.spy.be_honest();
    two.sync();
    assert!(opens_the_account(&user, &new, &joined.secret_key.unwrap()));
}

/// The server only accepts the new keys after this computer has asked what it has.
///
/// `questions` is how many come before sending them.
fn delay_the_keys(spy: &Spy, questions: usize) {
    let held: Arc<Mutex<Option<Request>>> = Arc::default();
    let late = held.clone();
    spy.cut(move |request| {
        let is_late = is_keys(request, "PUT");
        if is_late {
            *held.lock().unwrap() = Some(request.clone());
        }
        is_late
    });
    let mut asked = 0;
    spy.tamper(move |request, _| {
        if is_keys(request, "GET") {
            asked += 1;
            if asked > questions
                && let Some(late) = late.lock().unwrap().take()
            {
                assert_eq!(HttpTransport::default().send(&late).unwrap().status, 200);
            }
        }
    });
}

/// Otherwise the account needs a key that nobody has seen.
#[test]
#[ignore = "needs a server"]
fn keys_that_arrive_late_are_the_ones_of_a_new_account() {
    let user = new_user();
    let (one, _) = Pc::with_vault();
    let mut access = one.sign_in(&user);
    delay_the_keys(&one.spy, 0);
    let turned_on = one
        .kryv
        .turn_on(&mut one.open(), &mut access, &password(), true);
    let key = turned_on.unwrap().unwrap();
    one.spy.be_honest();
    one.sync();
    assert!(opens_the_account(&user, &password(), &key));
}

#[test]
#[ignore = "needs a server"]
fn a_secret_key_that_arrives_late_is_the_one_of_the_account() {
    let user = new_user();
    let (one, _) = Pc::with_vault();
    one.turn_on(&user);
    one.sync();
    delay_the_keys(&one.spy, 1);
    let changed = one
        .kryv
        .change_secret_key(&mut one.open(), &password(), true);
    let key = changed.unwrap().unwrap();
    one.spy.be_honest();
    assert!(!one.sync().is_password_elsewhere);
    assert!(opens_the_account(&user, &password(), &key));
}

#[test]
#[ignore = "needs a server"]
fn a_recovery_that_arrives_late_still_gives_the_new_key() {
    let user = new_user();
    let (one, recovery) = Pc::with_vault();
    one.turn_on(&user);
    one.sync();
    let two = Pc::new();
    let mut access = two.sign_in(&user);
    delay_the_keys(&two.spy, 0);
    let new = SecretString::from("another fake tractor umbrella");
    let by_recovery = AccountProof::Recovery {
        recovery,
        new_password: new.clone(),
    };
    let joined = two.kryv.join(&mut access, &by_recovery, false).unwrap();
    two.spy.be_honest();
    assert!(!two.sync().is_password_elsewhere);
    assert!(opens_the_account(&user, &new, &joined.secret_key.unwrap()));
}

/// A refusal that does not agree with what the server has is a lie or a defect, not another computer.
#[test]
#[ignore = "needs a server"]
fn a_conflict_that_the_server_contradicts_drops_nothing() {
    for (is_new, status) in [(true, 404), (false, 200), (false, 404)] {
        let user = new_user();
        let (one, _) = Pc::with_vault();
        let mut access = one.sign_in(&user);
        if is_new {
            one.spy.cut(|request| request.url.ends_with("/v1/keys"));
        }
        let turned_on = one
            .kryv
            .turn_on(&mut one.open(), &mut access, &password(), true);
        let key = turned_on.unwrap().unwrap();
        let mut last = password();
        if !is_new {
            last = SecretString::from("another fake tractor umbrella");
            let _ = one
                .kryv
                .change_password(Credential::Password(&password()), &last)
                .unwrap();
        }
        one.spy.be_honest();
        one.spy.tamper(move |request, response| {
            if is_keys(request, "PUT") {
                response.status = 409;
                response.body = br#"{"error":"conflict","version":1}"#.to_vec();
            } else if is_keys(request, "GET") {
                response.status = status;
            }
        });
        // It does not even look at the new ones.
        *one.spy.refuse.lock().unwrap() = true;
        let result = one.kryv.sync(&mut one.open());
        *one.spy.refuse.lock().unwrap() = false;
        one.spy.be_honest();
        assert!(result.is_err(), "{is_new} {status}: {result:?}");
        assert!(!one.sync().is_password_elsewhere);
        assert!(opens_the_account(&user, &last, &key), "{is_new} {status}");
    }
}

/// Another computer adds the value that it had to the history, after this one deletes the variable.
#[test]
#[ignore = "needs a server"]
fn undoing_a_deletion_brings_back_the_value_that_was_deleted() {
    let (one, two, ..) = two();
    one.set("carrito", "KEY", "from one");
    two.set("carrito", "KEY", "from two");
    one.sync();
    let mut workspace = one.open();
    let project = workspace.find_project("carrito").unwrap().id;
    let found = workspace.find_variable(project, None, "KEY").unwrap();
    let edit = workspace.delete_variable(found.id, found.rev).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    assert_eq!(two.sync().conflicts, 1);
    one.sync();
    workspace.undo(&edit).unwrap();
    assert_eq!(one.values(), ["carrito KEY=from one", "carrito OTHER=same"]);
}

/// The server says it once, and at that moment the user can be away, or close the program.
#[test]
#[ignore = "needs a server"]
fn a_password_that_is_not_the_one_of_the_account_is_not_forgotten() {
    let (one, two, ..) = two();
    let is_elsewhere = |pc: &Pc| {
        let status = pc.open().account_status().unwrap();
        status.unwrap().is_password_elsewhere
    };
    let new = SecretString::from("another fake tractor umbrella");
    let _ = one
        .kryv
        .change_password(Credential::Password(&password()), &new)
        .unwrap();
    two.kryv
        .change_secret_key(&mut two.open(), &password(), true)
        .unwrap();
    assert!(one.sync().is_password_elsewhere);
    assert!(!one.sync().is_password_elsewhere);
    assert!(is_elsewhere(&one));
    assert!(!is_elsewhere(&two));
    one.kryv
        .change_secret_key(&mut one.open(), &new, true)
        .unwrap();
    assert!(!is_elsewhere(&one));
}

/// The computer can lose power, or lock itself, between storing a new key and showing it.
#[test]
#[ignore = "needs a server"]
fn a_secret_key_that_nobody_saw_is_not_silent() {
    let user = new_user();
    let (one, _) = Pc::with_vault();
    let first = one.turn_on(&user);
    let is_unsaved = || {
        let status = one.open().account_status().unwrap();
        status.unwrap().is_key_unsaved
    };
    assert!(is_unsaved());
    one.open().secret_key_saved(&first).unwrap();
    assert!(!is_unsaved());
    one.sync();
    one.spy.tamper(|request, _| {
        assert!(!is_keys(request, "PUT"), "the computer loses power");
    });
    let crash = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        one.kryv
            .change_secret_key(&mut one.open(), &password(), true)
    }));
    assert!(crash.is_err());
    *one.spy.tamper.lock().unwrap_or_else(|it| it.into_inner()) = None;
    one.spy.tamper.clear_poison();
    one.sync();
    assert!(!opens_the_account(&user, &password(), &first));
    assert!(is_unsaved());
    // The previous one does not count.
    one.open().secret_key_saved(&first).unwrap();
    assert!(is_unsaved());
}

#[test]
#[ignore = "needs a server"]
fn locking_the_vault_ends_a_synchronization() {
    let (one, ..) = two();
    one.set("carrito", "KEY", "new");
    let session = one.dir.path().join("home").join("session");
    let mut workspace = one.open();
    one.spy.tamper(move |_, _| {
        // Another program can also do it.
        let _ = fs::remove_file(&session);
    });
    let before = one.spy.sent.lock().unwrap().len();
    let result = one.kryv.sync(&mut workspace);
    assert!(matches!(result, Err(Error::Locked)), "{result:?}");
    assert_eq!(one.spy.sent.lock().unwrap().len(), before + 1);
}

/// The server saves the copy of the vault key, but the answer that says so does not arrive. Nor does
/// anything else for a while, if `is_down`.
fn lose_answers(spy: &Spy, is_down: bool) {
    spy.tamper(move |request, response| {
        if is_down || request.method == "PUT" && request.url.ends_with("/v1/keys") {
            response.status = 502;
            response.body.clear();
        }
    });
}

#[test]
#[ignore = "needs a server"]
fn a_new_secret_key_is_not_lost_with_the_answer() {
    for is_down in [false, true] {
        let user = new_user();
        let (one, recovery) = Pc::with_vault();
        one.project("carrito", "KEY=value\n");
        let mut access = one.sign_in(&user);
        lose_answers(&one.spy, is_down);
        let turned = one
            .kryv
            .turn_on(&mut one.open(), &mut access, &password(), true);
        let first = turned.unwrap().unwrap();
        one.spy.be_honest();
        one.sync();
        Pc::new().join(&user, &first);
        // Makes room again.
        let mut workspace = one.open();
        let devices = one.kryv.devices(&mut workspace).unwrap();
        let other = devices.iter().find(|it| !it.is_current).unwrap();
        one.kryv.revoke_device(&mut workspace, &other.id).unwrap();

        lose_answers(&one.spy, is_down);
        let changed = one
            .kryv
            .change_secret_key(&mut workspace, &password(), true);
        if is_down {
            // It could not even ask what there was, so nothing changed.
            assert!(changed.is_err());
            continue;
        }
        let second = changed.unwrap().unwrap();
        drop(workspace);
        one.spy.be_honest();
        one.sync();

        let two = Pc::new();
        let old = proof(password(), Some(&first));
        let result = two.kryv.join(&mut two.sign_in(&user), &old, false);
        assert!(matches!(result, Err(Error::WrongAccountSecret)));
        two.join(&user, &second);
        two.sync();
        assert_eq!(two.values(), one.values());

        // The same with the recovery key.
        let three = Pc::new();
        let mut access = three.try_sign_in(&user, Some(0)).unwrap();
        lose_answers(&three.spy, false);
        let proof = AccountProof::Recovery {
            recovery: RecoveryKey::parse(recovery.to_display().expose_secret()).unwrap(),
            new_password: password(),
        };
        let joined = three.kryv.join(&mut access, &proof, false).unwrap();
        assert!(joined.secret_key.is_some());
        three.spy.be_honest();
        three.sync();
        assert_eq!(three.values(), one.values());
    }
}

/// A server could say that no Secret Key is needed to give a vault of its own.
#[test]
#[ignore = "needs a server"]
fn an_account_without_a_secret_key_needs_the_user_to_know_it() {
    let user = new_user();
    let (one, _) = Pc::with_vault();
    let mut access = one.sign_in(&user);
    let turned = one
        .kryv
        .turn_on(&mut one.open(), &mut access, &password(), false);
    assert!(turned.unwrap().is_none());

    // The password that protects it alone cannot become a weak one.
    let weak = SecretString::from("fakelamp2024");
    assert_eq!(password_strength(&weak).score, 3);
    let result = one
        .kryv
        .change_password(Credential::Password(&password()), &weak);
    assert!(matches!(result, Err(Error::NeedsSecretKey)));
    one.kryv.unlock(Credential::Password(&password())).unwrap();

    let two = Pc::new();
    let mut access = two.sign_in(&user);
    let result = two.kryv.join(&mut access, &proof(password(), None), false);
    assert!(matches!(result, Err(Error::UnexpectedlyNoSecretKey)));
    assert!(!two.kryv.exists().unwrap());
    let proof = AccountProof::Password {
        password: password(),
        secret_key: None,
        is_without_secret_key: true,
    };
    two.kryv.join(&mut access, &proof, false).unwrap();
}

impl Pc {
    /// Signs in again with the same account, as some operations need.
    fn prove(&self, user: &str) {
        let mut workspace = self.open();
        let sign_in = self
            .kryv
            .sign_in_again(&workspace, Provider::GitHub, "Test PC");
        let mut sign_in = sign_in.unwrap();
        let (url, user) = (sign_in.url().to_owned(), user.to_owned());
        let browser = std::thread::spawn(move || browser::sign_in(&url, &user));
        sign_in.wait(&Cancel::default()).unwrap();
        browser.join().unwrap();
        let access = sign_in.finish(None).unwrap();
        self.kryv.reconnect(&mut workspace, access).unwrap();
    }

    fn prepare_new_key(&self) -> NewSecrets {
        let mut workspace = self.open();
        let secrets = self.kryv.prepare_new_key(&mut workspace, &password());
        self.kryv.new_key_saved(&mut workspace).unwrap();
        secrets.unwrap()
    }

    fn accept(&self, secrets: &NewSecrets) -> kryv_core::Result<SyncReport> {
        let key = SecretKey::parse(secrets.secret_key.expose_secret()).unwrap();
        let mut workspace = self.open();
        self.kryv
            .accept_new_key(&mut workspace, &password(), Some(&key), false)
    }

    fn status(&self) -> AccountStatus {
        self.open().account_status().unwrap().unwrap()
    }
}

#[test]
#[ignore = "needs a server"]
fn a_removed_computer_reads_nothing_of_what_comes_later() {
    let (one, stolen, user, old_key) = two();
    let mut workspace = one.open();
    let devices = one.kryv.devices(&mut workspace).unwrap();
    one.kryv
        .revoke_device(&mut workspace, &devices[1].id)
        .unwrap();
    drop(workspace);
    assert!(one.status().is_rotation_due);
    assert_eq!(one.status().key_change, None);
    let secrets = one.kryv.prepare_new_key(&mut one.open(), &password());
    let secrets = secrets.unwrap();
    assert_eq!(one.status().key_change, Some(KeyChange::Prepared));
    // Nothing happens until the user has them.
    assert!(one.kryv.finish_new_key(&mut one.open()).is_err());
    one.kryv.new_key_saved(&mut one.open()).unwrap();
    assert_eq!(one.status().key_change, Some(KeyChange::Saved));
    one.kryv.finish_new_key(&mut one.open()).unwrap();
    let status = one.status();
    assert!(!status.is_rotation_due && status.key_change.is_none());
    one.set("carrito", "KEY", "after");
    one.sync();

    // Even if it signs in again, because it has the password and the previous Secret Key.
    let mut access = stolen.sign_in(&user);
    for key in [None, Some(&old_key)] {
        let mut proof = proof(password(), key);
        if let AccountProof::Password {
            is_without_secret_key,
            ..
        } = &mut proof
        {
            *is_without_secret_key = key.is_none();
        }
        let result = stolen.kryv.join(&mut access, &proof, true);
        assert!(matches!(result, Err(Error::WrongAccountSecret)));
    }
    let mut workspace = stolen.open();
    stolen.kryv.reconnect(&mut workspace, access).unwrap();
    let result = stolen.kryv.sync(&mut workspace);
    assert!(matches!(result, Err(Error::Sync(SyncError::Rotated))));
    drop(workspace);
    assert_eq!(stolen.values(), ["carrito KEY=old", "carrito OTHER=same"]);
    assert!(stolen.kryv.sign_out(&mut stolen.open()).unwrap());
    // A new computer of the user does.
    let new = Pc::new();
    new.join(&user, &secrets.secret_key);
    new.sync();
    assert_eq!(new.values(), ["carrito KEY=after", "carrito OTHER=same"]);
}

#[test]
#[ignore = "needs a server"]
fn another_computer_receives_the_new_key_with_what_the_user_saved() {
    let (one, two, user, old_key) = two();
    one.prove(&user);
    let secrets = one.prepare_new_key();
    one.kryv.finish_new_key(&mut one.open()).unwrap();
    one.set("carrito", "KEY", "after");
    one.sync();

    // It stops, and says why.
    let result = two.kryv.sync(&mut two.open());
    assert!(matches!(result, Err(Error::Sync(SyncError::Rotated))));
    assert!(two.status().is_key_changed);
    two.set("carrito", "OTHER", "written while it waited");
    let previous = NewSecrets {
        secret_key: old_key,
        ..secrets.clone()
    };
    let result = two.accept(&previous);
    assert!(matches!(result, Err(Error::PreviousSecretKey)));
    two.accept(&secrets).unwrap();
    two.sync();
    one.sync();
    let expected = ["carrito KEY=after", "carrito OTHER=written while it waited"];
    assert_eq!(one.values(), expected);
    assert_eq!(two.values(), expected);
    assert!(!two.status().is_key_changed);
    assert!(matches!(two.accept(&secrets), Err(Error::KeyNotChanged)));
}

#[test]
#[ignore = "needs a server"]
fn a_change_of_key_continues_after_any_cut() {
    // Counts the requests first, and then cuts each one, before and after the server gets it.
    let requests = {
        let (one, _, user, _) = two();
        one.prove(&user);
        one.prepare_new_key();
        one.spy.sent.lock().unwrap().clear();
        one.kryv.finish_new_key(&mut one.open()).unwrap();
        one.spy.sent.lock().unwrap().len()
    };
    assert!(requests > 5, "{requests}");
    std::thread::scope(|scope| {
        for at in 0..requests {
            for is_received in [false, true] {
                scope.spawn(move || cut_the_change_of_key(at, is_received));
            }
        }
    });
}

fn cut_the_change_of_key(at: usize, is_received: bool) {
    let case = format!("{at} {is_received}");
    let (one, two, user, _) = two();
    one.prove(&user);
    let secrets = one.prepare_new_key();
    let mut count = 0;
    // From that moment on there is no network.
    if is_received {
        let mut is_down = false;
        one.spy.tamper(move |_, response| {
            count += 1;
            if count > at {
                response.status = 502;
                response.body.clear();
            }
        });
        let mut seen = 0;
        one.spy.cut(move |_| {
            seen += 1;
            is_down |= seen > at + 1;
            is_down
        });
    } else {
        one.spy.cut(move |_| {
            count += 1;
            count > at
        });
    }
    let result = one.kryv.finish_new_key(&mut one.open());
    assert!(result.is_err(), "{case}");
    // The vault opens and has everything.
    assert_eq!(
        one.values(),
        ["carrito KEY=old", "carrito OTHER=same"],
        "{case}"
    );
    one.set("carrito", "KEY", "without network");
    one.spy.be_honest();
    // An ordinary synchronization is enough if the server had changed, and does no harm otherwise.
    one.sync();
    if one.status().key_change.is_some() {
        one.kryv.finish_new_key(&mut one.open()).unwrap();
    }
    let status = one.status();
    assert!(
        status.key_change.is_none() && !status.is_key_changed,
        "{case}"
    );
    assert_eq!(status.conflicts, 0, "{case}");
    one.sync();
    two.accept(&secrets).unwrap();
    two.sync();
    let expected = ["carrito KEY=without network", "carrito OTHER=same"];
    assert_eq!(one.values(), expected, "{case}");
    assert_eq!(two.values(), expected, "{case}");
    assert_eq!(two.status().conflicts, 0, "{case}");
}

#[test]
#[ignore = "needs a server"]
fn two_computers_that_change_the_key_at_once_end_with_one() {
    let (one, two, user, _) = two();
    one.prove(&user);
    two.prove(&user);
    let secrets = [one.prepare_new_key(), two.prepare_new_key()];
    let results: Vec<_> = std::thread::scope(|scope| {
        let threads = [&one, &two]
            .map(|pc| scope.spawn(move || pc.kryv.finish_new_key(&mut pc.open()).map(drop)));
        threads.into_iter().map(|it| it.join().unwrap()).collect()
    });
    let winner = results.iter().position(Result::is_ok).expect("nobody did");
    let pcs = [&one, &two];
    let loser = 1 - winner;
    if results[loser].is_err() {
        assert!(pcs[loser].kryv.sync(&mut pcs[loser].open()).is_err());
        pcs[loser].accept(&secrets[winner]).unwrap();
    }
    assert!(pcs[loser].status().key_change.is_none());
    one.set("carrito", "KEY", "new");
    one.sync();
    two.sync();
    assert_eq!(one.values(), two.values());
}

/// The first one had asked the server and does not know what happened, so it can neither cancel nor go on.
#[test]
#[ignore = "needs a server"]
fn a_change_that_another_computer_overtook_gives_way() {
    for is_continued in [false, true] {
        let (one, two, user, _) = two();
        one.prove(&user);
        two.prove(&user);
        one.prepare_new_key();
        one.spy.cut(|request| request.url.ends_with("/commit"));
        assert!(one.kryv.finish_new_key(&mut one.open()).is_err());
        assert_eq!(one.status().key_change, Some(KeyChange::Sent));
        let secrets = two.prepare_new_key();
        two.kryv.finish_new_key(&mut two.open()).unwrap();
        one.spy.be_honest();
        one.set("carrito", "KEY", "without network");
        let result = if is_continued {
            one.kryv.finish_new_key(&mut one.open())
        } else {
            one.kryv.sync(&mut one.open())
        };
        assert!(matches!(result, Err(Error::Sync(SyncError::Rotated))));
        let status = one.status();
        assert!(status.is_key_changed && status.key_change.is_none());
        one.accept(&secrets).unwrap();
        one.sync();
        two.sync();
        let expected = ["carrito KEY=without network", "carrito OTHER=same"];
        assert_eq!(one.values(), expected);
        assert_eq!(two.values(), expected);
        assert_eq!(one.status().conflicts, 0);
    }
}

#[test]
#[ignore = "needs a server"]
fn removing_a_computer_is_remembered_even_if_the_answer_is_lost() {
    let (one, ..) = two();
    let mut workspace = one.open();
    let devices = one.kryv.devices(&mut workspace).unwrap();
    let other = devices.iter().find(|it| !it.is_current).unwrap().id;
    let mut is_first = true;
    one.spy.tamper(move |request, response| {
        if request.method == "DELETE" && std::mem::take(&mut is_first) {
            response.status = 502;
            response.body.clear();
        }
    });
    one.kryv.revoke_device(&mut workspace, &other).unwrap();
    drop(workspace);
    assert!(one.status().is_rotation_due);
}

/// A large vault sends more than what the server accepts at once.
#[test]
#[ignore = "needs a server"]
fn a_change_of_key_waits_when_the_server_asks_for_it() {
    let (one, _, user, _) = two();
    one.prove(&user);
    one.prepare_new_key();
    let mut waits = 2;
    one.spy.tamper(move |request, response| {
        if request.url.contains("/sync/rotation/") && request.url.ends_with("/push") && waits > 0 {
            waits -= 1;
            response.status = 429;
            response.body.clear();
        }
    });
    one.kryv.finish_new_key(&mut one.open()).unwrap();
    assert!(one.status().key_change.is_none());
}

#[test]
#[ignore = "needs a server"]
fn a_change_of_key_needs_a_recent_sign_in_and_the_password() {
    let (one, two, ..) = two();
    let wrong = SecretString::from("not the password at all");
    let result = one.kryv.prepare_new_key(&mut one.open(), &wrong);
    assert!(result.is_err());
    one.prepare_new_key();
    let secret = one
        .kryv
        .change_secret_key(&mut one.open(), &password(), true);
    assert!(secret.is_err());
    one.kryv.cancel_new_key(&mut one.open()).unwrap();
    assert!(one.status().key_change.is_none());
    one.set("carrito", "KEY", "as always");
    one.sync();
    two.sync();
    assert_eq!(one.values(), two.values());
}

/// Keeps the secrets in a file, so that another process of the same test finds them.
#[derive(Clone)]
struct FileStore(std::path::PathBuf);

impl FileStore {
    fn with<T>(&self, run: impl FnOnce(&MemoryStore) -> T) -> T {
        let saved = fs::read(&self.0).map_or_else(
            |_| std::collections::HashMap::new(),
            |bytes| serde_json::from_slice(&bytes).unwrap(),
        );
        let store = MemoryStore(Arc::new(Mutex::new(saved)));
        let result = run(&store);
        let now = serde_json::to_vec(&*store.0.lock().unwrap()).unwrap();
        if fs::read(&self.0).ok().as_ref() != Some(&now) {
            let new = self.0.with_extension("new");
            fs::write(&new, now).unwrap();
            fs::rename(new, &self.0).unwrap();
        }
        result
    }
}

impl kryv_core::SecretStore for FileStore {
    fn store(&self, name: &str, secret: &[u8]) -> std::io::Result<()> {
        self.with(|store| store.store(name, secret))
    }
    fn load(&self, name: &str) -> std::io::Result<Option<zeroize::Zeroizing<Vec<u8>>>> {
        self.with(|store| store.load(name))
    }
    fn delete(&self, name: &str) -> std::io::Result<()> {
        self.with(|store| store.delete(name))
    }
    fn protect(&self, purpose: &str, secret: &[u8]) -> std::io::Result<Vec<u8>> {
        self.with(|store| store.protect(purpose, secret))
    }
    fn unprotect(
        &self,
        purpose: &str,
        data: &[u8],
    ) -> std::io::Result<zeroize::Zeroizing<Vec<u8>>> {
        self.with(|store| store.unprotect(purpose, data))
    }
}

impl Pc {
    /// The computer whose files are in `dir`, in any process.
    fn of(dir: TempDir) -> Self {
        let spy = Arc::new(Spy::default());
        let store = FileStore(dir.path().join("secrets.json"));
        let kryv = Kryv::new(dir.path().join("home"), Box::new(store)).with_transport(spy.clone());
        Self {
            dir,
            kryv,
            store: MemoryStore::default(),
            spy,
        }
    }
}

const CRASH_DIR: &str = "KRYV_CRASH_DIR";

/// Not a test: what the next one starts and ends.
#[test]
#[ignore = "needs a server"]
fn child_that_synchronizes() {
    let Some(dir) = std::env::var_os(CRASH_DIR) else {
        return;
    };
    // The other process deletes the folder.
    let link = tempfile::tempdir().unwrap();
    let mut pc = Pc::of(link);
    let store = FileStore(Path::new(&dir).join("secrets.json"));
    pc.kryv = Kryv::new(Path::new(&dir).join("home"), Box::new(store));
    println!("\nready");
    let mut turn = 0;
    loop {
        turn += 1;
        for key in 0..30 {
            pc.set("carrito", &format!("KEY_{key}"), &format!("{turn}"));
        }
        pc.sync();
    }
}

#[test]
#[ignore = "needs a server"]
fn ending_the_process_while_it_synchronizes_loses_and_repeats_nothing() {
    use std::io::BufRead;
    let user = new_user();
    let one = Pc::of(tempfile::tempdir().unwrap());
    one.kryv.init(&password()).unwrap();
    one.kryv.unlock(Credential::Password(&password())).unwrap();
    let env: String = (0..30).map(|key| format!("KEY_{key}=first\n")).collect();
    one.project("carrito", &env);
    let secret_key = one.turn_on(&user);
    one.sync();
    let two = Pc::new();
    two.join(&user, &secret_key);
    two.sync();
    for round in 0..12 {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "child_that_synchronizes",
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .env(CRASH_DIR, one.dir.path())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let output = std::io::BufReader::new(child.stdout.take().unwrap());
        assert!(output.lines().any(|line| line.unwrap() == "ready"));
        std::thread::sleep(std::time::Duration::from_millis(150 + round * 47));
        child.kill().unwrap();
        child.wait().unwrap();

        let before = one.values();
        one.open().verify().unwrap();
        assert_eq!(one.sync().conflicts, 0);
        assert_eq!(
            one.values(),
            before,
            "the synchronization changed something"
        );
        assert_eq!(two.sync().conflicts, 0);
        assert_eq!(two.values(), before);
        assert_eq!(one.sync(), SyncReport::default());
    }
    assert!(!one.values().contains(&"carrito KEY_0=first".to_owned()));
}

/// Not a test: what the next one starts and ends.
#[test]
#[ignore = "needs a server"]
fn child_that_changes_the_key() {
    let Some(dir) = std::env::var_os(CRASH_DIR) else {
        return;
    };
    let mut pc = Pc::of(tempfile::tempdir().unwrap());
    let store = FileStore(Path::new(&dir).join("secrets.json"));
    pc.kryv = Kryv::new(Path::new(&dir).join("home"), Box::new(store));
    println!("\nready");
    pc.kryv.finish_new_key(&mut pc.open()).unwrap();
}

#[test]
#[ignore = "needs a server"]
fn ending_the_process_while_it_changes_the_key_leaves_a_way_to_go_on() {
    use std::io::BufRead;
    let user = new_user();
    let one = Pc::of(tempfile::tempdir().unwrap());
    one.kryv.init(&password()).unwrap();
    one.kryv.unlock(Credential::Password(&password())).unwrap();
    let env: String = (0..300).map(|key| format!("KEY_{key}=first\n")).collect();
    one.project("carrito", &env);
    let secret_key = one.turn_on(&user);
    one.sync();
    let two = Pc::new();
    two.join(&user, &secret_key);
    two.sync();
    let mut found = std::collections::BTreeMap::new();
    // The first one ends, and says how long there is.
    let mut whole = std::time::Duration::ZERO;
    for round in 0..12 {
        one.prove(&user);
        let secrets = one.prepare_new_key();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "child_that_changes_the_key",
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .env(CRASH_DIR, one.dir.path())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let output = std::io::BufReader::new(child.stdout.take().unwrap());
        // Open until the end, because the other process writes there too.
        let mut lines = output.lines();
        assert!(lines.any(|line| line.unwrap() == "ready"));
        let start = std::time::Instant::now();
        if round == 0 {
            assert!(child.wait().unwrap().success());
            whole = start.elapsed();
        } else {
            // Most of the requests, and all of what changes here, are in the second half.
            std::thread::sleep(whole * (11 + round) / 22);
            let _ = child.kill();
            child.wait().unwrap();
        }

        // Between the change of the vault and the one of the session, the user has to unlock it.
        if one.kryv.peek().is_err() {
            one.kryv.unlock(Credential::Password(&password())).unwrap();
        }
        one.open().verify().unwrap();
        let key = format!("KEY_{round}");
        one.set("carrito", &key, "after the cut");
        let state = one.status().key_change;
        *found.entry(format!("{state:?}")).or_insert(0) += 1;
        one.sync();
        if one.status().key_change.is_some() {
            one.kryv.finish_new_key(&mut one.open()).unwrap();
            one.sync();
        }
        let status = one.status();
        assert!(status.key_change.is_none() && !status.is_key_changed);
        two.accept(&secrets).unwrap();
        assert_eq!(two.sync().conflicts, 0);
        assert_eq!(two.values(), one.values());
        assert!(
            two.values()
                .contains(&format!("carrito {key}=after the cut"))
        );
    }
    println!("{found:?}");
}

/// The server is not to be trusted about this, and a computer that believes it has to be able to change
/// its key all the same.
#[test]
#[ignore = "needs a server"]
fn a_change_of_key_that_never_was_does_not_stop_a_real_one() {
    let (one, _, user, _) = two();
    let mut is_first = true;
    one.spy.tamper(move |request, response| {
        if request.url.contains("/v1/sync/pull") && std::mem::take(&mut is_first) {
            response.status = 409;
            response.body = br#"{"error":"rotated"}"#.to_vec();
        }
    });
    assert!(one.kryv.sync(&mut one.open()).is_err());
    assert!(one.status().is_key_changed);
    one.sync();
    assert!(!one.status().is_key_changed);
    one.prove(&user);
    one.prepare_new_key();
    one.kryv.finish_new_key(&mut one.open()).unwrap();
}

/// What the user does if they follow the instructions before this computer synchronizes.
#[test]
#[ignore = "needs a server"]
fn a_computer_that_does_not_know_about_a_new_key_does_not_make_another() {
    let (one, two, user, _) = two();
    one.prove(&user);
    let secrets = one.prepare_new_key();
    one.kryv.finish_new_key(&mut one.open()).unwrap();
    let result = two.kryv.prepare_new_key(&mut two.open(), &password());
    assert!(matches!(result, Err(Error::Sync(SyncError::Rotated))));
    let status = two.status();
    assert!(status.is_key_changed && status.key_change.is_none());
    two.accept(&secrets).unwrap();
}

/// A password that was changed because somebody knew the previous one must not come back in silence.
#[test]
#[ignore = "needs a server"]
fn a_change_of_key_says_that_it_replaces_the_password_of_another_computer() {
    let next = SecretString::from("another fake password that is long");
    // Before starting, and while the last request is on its way.
    for is_late in [false, true] {
        let (one, two, user, old_key) = two();
        one.prove(&user);
        let change = |two: &Pc| {
            let _ = two
                .kryv
                .change_password(Credential::Password(&password()), &next)
                .unwrap();
            two.sync();
        };
        if is_late {
            one.prepare_new_key();
            let (sent, wait) = (std::sync::mpsc::channel(), std::sync::mpsc::channel());
            let mut is_first = true;
            one.spy.cut(move |request| {
                if request.url.ends_with("/commit") && std::mem::take(&mut is_first) {
                    sent.0.send(()).unwrap();
                    wait.1.recv().unwrap();
                }
                false
            });
            let result = std::thread::scope(|scope| {
                let thread = scope.spawn(|| one.kryv.finish_new_key(&mut one.open()));
                sent.1.recv().unwrap();
                change(&two);
                wait.0.send(()).unwrap();
                thread.join().unwrap()
            });
            assert!(matches!(result, Err(Error::PasswordElsewhere)));
        } else {
            change(&two);
            let result = one.kryv.prepare_new_key(&mut one.open(), &password());
            assert!(matches!(result, Err(Error::PasswordElsewhere)));
            assert!(one.status().key_change.is_none());
        }
        assert!(one.status().is_password_elsewhere);
        // The account still has what the other computer chose. The plan has room for two.
        assert!(two.kryv.sign_out(&mut two.open()).unwrap());
        let new = Pc::new();
        let mut access = new.sign_in(&user);
        let key = SecretKey::parse(old_key.expose_secret()).unwrap();
        let account = AccountProof::Password {
            password: next.clone(),
            secret_key: Some(key),
            is_without_secret_key: false,
        };
        new.kryv.join(&mut access, &account, false).unwrap();
        // Now the user knows.
        let secrets = one.prepare_new_key();
        one.kryv.finish_new_key(&mut one.open()).unwrap();
        assert!(!one.status().is_password_elsewhere);
        new.accept(&secrets).unwrap();
    }
}

#[test]
#[ignore = "needs a server"]
fn a_user_with_only_the_new_recovery_key_goes_on() {
    let (one, two, user, _) = two();
    one.prove(&user);
    let secrets = one.prepare_new_key();
    one.kryv.finish_new_key(&mut one.open()).unwrap();
    two.set("carrito", "OTHER", "written while it waited");
    let next = SecretString::from("another fake password that is long");
    let wrong = RecoveryKey::generate().unwrap();
    let result = two
        .kryv
        .accept_new_key_with_recovery(&mut two.open(), &wrong, &next);
    assert!(matches!(result, Err(Error::WrongAccountSecret)));
    let recovery = RecoveryKey::parse(secrets.recovery_key.expose_secret()).unwrap();
    // It can end before the server knows the new password.
    two.spy.cut(|request| request.method == "PUT");
    let (_, key) = two
        .kryv
        .accept_new_key_with_recovery(&mut two.open(), &recovery, &next)
        .unwrap();
    let key = key.unwrap();
    let status = two.status();
    assert!(status.is_password_pending && status.is_key_unsaved && !status.is_key_changed);
    two.spy.be_honest();
    two.sync();
    assert!(!two.status().is_password_pending);
    one.sync();
    assert_eq!(one.values(), two.values());
    assert!(
        one.values()
            .contains(&"carrito OTHER=written while it waited".to_owned())
    );
    assert!(one.kryv.sign_out(&mut one.open()).unwrap());
    let new = Pc::new();
    let mut access = new.sign_in(&user);
    let account = AccountProof::Password {
        password: next,
        secret_key: Some(SecretKey::parse(key.expose_secret()).unwrap()),
        is_without_secret_key: false,
    };
    new.kryv.join(&mut access, &account, false).unwrap();
}

/// The backup keeps its own key, so it opens with what the user had then, and joins with what they have now.
#[test]
#[ignore = "needs a server"]
fn a_backup_from_before_a_change_of_key_can_be_restored_after_it() {
    let (one, two, user, old_key) = two();
    let backup = one.dir.path().join("before.kryv");
    one.open().export(&backup).unwrap();
    let before = one.values();
    one.prove(&user);
    let secrets = one.prepare_new_key();
    one.kryv.finish_new_key(&mut one.open()).unwrap();
    one.set("carrito", "KEY", "after");
    one.sync();
    assert!(two.kryv.sign_out(&mut two.open()).unwrap());

    // In another computer, and over the vault that made the change.
    let new = Pc::new();
    for (pc, is_over) in [(&new, false), (&one, true)] {
        if is_over {
            assert!(new.kryv.sign_out(&mut new.open()).unwrap());
        }
        let credential = Credential::Password(&password());
        pc.kryv.import(&backup, credential, is_over).unwrap();
        pc.kryv.unlock(Credential::Password(&password())).unwrap();
        assert_eq!(pc.values(), before);
        assert!(pc.open().account_status().unwrap().is_none());
        let mut access = pc.try_sign_in(&user, Some(0)).unwrap();
        let old = proof(password(), Some(&old_key));
        let result = pc.kryv.join(&mut access, &old, true);
        assert!(matches!(result, Err(Error::WrongAccountSecret)));
        assert_eq!(pc.values(), before);
        let right = proof(password(), Some(&secrets.secret_key));
        pc.kryv.join(&mut access, &right, true).unwrap();
        pc.sync();
        assert!(pc.values().contains(&"carrito KEY=after".to_owned()));
        assert!(!pc.status().is_key_changed);
    }
}

/// After a change of key, an old backup of the server has another key too.
#[test]
#[ignore = "needs a server"]
fn a_server_that_goes_back_is_not_another_computer() {
    let (one, _, user, _) = two();
    one.prove(&user);
    one.prepare_new_key();
    one.kryv.finish_new_key(&mut one.open()).unwrap();
    one.spy.tamper(|request, response| {
        if request.url.contains("/v1/sync/pull") {
            response.status = 409;
            response.body = br#"{"error":"rotated"}"#.to_vec();
        } else if request.url.ends_with("/v1/keys") {
            let mut keys: Value = serde_json::from_slice(&response.body).unwrap();
            keys["generation"] = 1.into();
            response.body = serde_json::to_vec(&keys).unwrap();
        }
    });
    let is_back = |error: Error| {
        matches!(
            error,
            Error::Vault(kryv_core::VaultError::Untrusted(
                kryv_vault::Distrust::Rollback
            ))
        )
    };
    assert!(is_back(one.kryv.sync(&mut one.open()).unwrap_err()));
    assert!(!one.status().is_key_changed);
    one.spy.be_honest();
    one.sync();
}

#[test]
#[ignore = "needs a server"]
fn a_program_that_waited_while_the_key_changed_says_so() {
    let (one, _, user, _) = two();
    one.prove(&user);
    one.prepare_new_key();
    let mut other = one.open();
    one.kryv.finish_new_key(&mut one.open()).unwrap();
    let result = one.kryv.sync(&mut other);
    assert!(matches!(
        result,
        Err(Error::Vault(kryv_core::VaultError::KeyChanged))
    ));
}

#[test]
#[ignore = "needs a server"]
fn a_large_vault_synchronizes_in_seconds() {
    let time = |what: &str, run: &mut dyn FnMut()| {
        let start = std::time::Instant::now();
        run();
        println!("{what}: {} ms", start.elapsed().as_millis());
        assert!(start.elapsed().as_secs() < 60, "{what}");
    };
    let user = new_user();
    let (one, _) = Pc::with_vault();
    let env: String = (0..5000)
        .map(|key| format!("KEY_{key}=fake-{key}\n"))
        .collect();
    one.project("large", &env);
    let mut secret_key = None;
    time("turn on, 5000 variables", &mut || {
        secret_key = Some(one.turn_on(&user))
    });
    time("send 5000 variables", &mut || drop(one.sync()));
    let two = Pc::new();
    time("join", &mut || {
        two.join(&user, secret_key.as_ref().unwrap())
    });
    time("receive 5000 variables", &mut || drop(two.sync()));
    assert_eq!(two.open().summaries().unwrap()[0].variables, 5000);
    one.set("large", "KEY_7", "changed");
    time("send one change", &mut || drop(one.sync()));
    time("receive one change", &mut || drop(two.sync()));
    time("nothing to do", &mut || drop(two.sync()));
}
