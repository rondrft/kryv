//! Looking for updates, with a network that is only in this test.

#![allow(clippy::unwrap_used, missing_docs)]

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signer, SigningKey};
use kryv_app::{Kind, Updates};
use kryv_sync::{Error, Request, Response, Result, Transport};
use kryv_update::Source;
use serde_json::{Value, json};

const URL: &str = "https://kryv.example/stable.json";
const INSTALLER: &[u8] = b"a fake installer";

#[derive(Clone, Default)]
struct Network {
    manifest: Arc<Mutex<Option<String>>>,
    requests: Arc<AtomicUsize>,
}

impl Transport for Network {
    fn send(&self, request: &Request) -> Result<Response> {
        self.requests.fetch_add(1, Ordering::Relaxed);
        let manifest = self.manifest.lock().unwrap().clone();
        let manifest =
            manifest.ok_or(Error::Unreachable(std::io::ErrorKind::NotConnected.into()))?;
        let body = match request.url == URL {
            true => manifest.into_bytes(),
            false => INSTALLER.to_vec(),
        };
        Ok(Response { status: 200, body })
    }
}

impl Network {
    fn publish(&self, version: &str, sequence: u64) {
        self.publish_until(version, sequence, 9_000_000_000_000);
    }

    fn publish_until(&self, version: &str, sequence: u64, expires: i64) {
        let sha256 = kryv_crypto::sha256(&[INSTALLER])
            .map(|byte| format!("{byte:02x}"))
            .concat();
        let payload = json!({
            "format": 1, "sequence": sequence, "version": version,
            "published": 1_700_000_000_000_i64, "expires": expires,
            "notes": "- Fixes\n- One with a strange \u{202e}character",
            "files": [{
                "target": "x86_64-pc-windows-msvc", "url": "https://files.example/setup.exe",
                "size": INSTALLER.len(), "sha256": sha256,
            }],
        });
        let payload = payload.to_string();
        let message = [b"kryv/v1/update\n", payload.as_bytes()].concat();
        let signature = STANDARD.encode(key().sign(&message).to_bytes());
        let text = json!({ "payload": STANDARD.encode(payload), "signatures": [signature] });
        *self.manifest.lock().unwrap() = Some(text.to_string());
    }

    fn count(&self) -> usize {
        self.requests.load(Ordering::Relaxed)
    }
}

fn key() -> SigningKey {
    SigningKey::from_bytes(&[1; 32])
}

fn updates(folder: &Path, network: &Network) -> (Arc<Updates>, Receiver<&'static str>) {
    let source = Source::new(URL.to_owned(), vec![key().verifying_key().to_bytes()]).unwrap();
    let (sender, events) = channel();
    let started = sender.clone();
    let updates = Updates::with(
        folder,
        "0.1.0",
        Some(source),
        Box::new(network.clone()),
        move || {
            let _ = sender.send("checked");
        },
        move |installer| {
            assert_eq!(std::fs::read(installer.path())?, INSTALLER);
            let _ = started.send("started");
            Ok(())
        },
    );
    (updates, events)
}

fn view(updates: &Updates) -> Value {
    serde_json::to_value(updates.view()).unwrap()
}

#[test]
fn nothing_uses_the_network_until_the_user_asks() {
    let dir = tempfile::tempdir().unwrap();
    let network = Network::default();
    let (updates, events) = updates(dir.path(), &network);
    assert_eq!(view(&updates)["isAutomatic"], false);
    assert!(events.recv_timeout(Duration::from_millis(500)).is_err());
    assert_eq!(network.count(), 0);
}

#[test]
fn a_new_version_is_installed_only_when_the_user_accepts_that_one() {
    let dir = tempfile::tempdir().unwrap();
    let network = Network::default();
    network.publish("0.2.0", 3);
    let (updates, events) = updates(dir.path(), &network);
    assert_eq!(updates.install("0.2.0").unwrap_err().kind, Kind::Stale);
    updates.check().unwrap();
    let found = view(&updates)["found"].clone();
    assert_eq!(
        (&found["version"], &found["size"]),
        (&json!("0.2.0"), &json!(16))
    );
    assert!(!found["notes"].to_string().contains('\u{202e}'), "{found}");
    assert!(events.try_recv().is_err());

    assert_eq!(updates.install("0.3.0").unwrap_err().kind, Kind::Stale);
    assert_eq!(network.count(), 1);
    updates.install("0.2.0").unwrap();
    assert_eq!(events.try_recv().unwrap(), "started");
}

#[test]
fn the_choice_and_the_last_number_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let network = Network::default();
    network.publish("0.2.0", 5);
    {
        let (updates, events) = updates(dir.path(), &network);
        updates.set_automatic(true).unwrap();
        assert_eq!(
            events.recv_timeout(Duration::from_secs(10)).unwrap(),
            "checked"
        );
        assert_eq!(view(&updates)["found"]["version"], "0.2.0");
    }
    let (updates, _events) = updates(dir.path(), &network);
    assert_eq!(view(&updates)["isAutomatic"], true);
    assert!(view(&updates)["lastCheck"].is_i64());
    // Somebody repeats an older list, to hide a later version.
    network.publish("0.1.5", 4);
    let error = updates.check().unwrap_err();
    assert!(error.message.contains("older"), "{error:?}");
    assert!(view(&updates)["problem"].is_string());
    updates.set_automatic(false).unwrap();
    assert_eq!(view(&updates)["isAutomatic"], false);
}

/// A version can be withdrawn by letting its list expire.
#[test]
fn a_version_that_expired_is_not_installed() {
    let dir = tempfile::tempdir().unwrap();
    let network = Network::default();
    let (updates, events) = updates(dir.path(), &network);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let expires = i64::try_from(now).unwrap() + 1500;
    network.publish_until("0.2.0", 1, expires);
    updates.check().unwrap();
    assert_eq!(view(&updates)["found"]["version"], "0.2.0");
    std::thread::sleep(Duration::from_millis(1600));
    assert_eq!(updates.install("0.2.0").unwrap_err().kind, Kind::Stale);
    assert!(events.try_recv().is_err());
    updates.check().unwrap_err();
    assert!(view(&updates)["found"].is_null());
}

#[test]
fn looking_once_a_day_does_not_start_again_with_the_application() {
    let dir = tempfile::tempdir().unwrap();
    let network = Network::default();
    network.publish("0.1.0", 1);
    let (first, events) = updates(dir.path(), &network);
    first.set_automatic(true).unwrap();
    events.recv_timeout(Duration::from_secs(5)).unwrap();
    drop(first);
    let (second, _) = updates(dir.path(), &network);
    assert!(second.next_check() > Duration::from_secs(23 * 60 * 60));
}

#[test]
fn without_network_the_application_only_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let network = Network::default();
    let (updates, _events) = updates(dir.path(), &network);
    updates.check().unwrap_err();
    let state = view(&updates);
    assert!(
        state["problem"]
            .as_str()
            .unwrap()
            .contains("cannot be reached")
    );
    assert_eq!(state["lastCheck"], json!(null));
}

#[test]
fn a_build_without_a_source_offers_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let updates = Updates::with(
        dir.path(),
        "0.1.0",
        None,
        Box::new(Network::default()),
        || (),
        |_| Ok(()),
    );
    assert_eq!(view(&updates)["isSupported"], false);
    updates.check().unwrap_err();
}
