//! Updates against a server of this computer that lies in every way.

#![allow(clippy::unwrap_used, missing_docs)]

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signer, SigningKey};
use kryv_sync::HttpTransport;
use kryv_update::{Checked, Error, Installer, Known, Source, Version, check};
use proptest::prelude::*;

const NOW: i64 = 1_800_000_000_000;
const DAY: i64 = 24 * 60 * 60 * 1000;

fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn sign(key: &SigningKey, payload: &str) -> String {
    let message = [b"kryv/v1/update\n", payload.as_bytes()].concat();
    let signature = STANDARD.encode(key.sign(&message).to_bytes());
    let payload = STANDARD.encode(payload);
    format!(r#"{{"payload":"{payload}","signatures":["{signature}"]}}"#)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A path and its contents.
type Page = (String, Vec<u8>);

/// Answers each path with whatever it has, and remembers what it was asked.
#[derive(Clone)]
struct Site {
    url: String,
    pages: Arc<Mutex<Vec<Page>>>,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Site {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = Self {
            url: format!("http://{}", listener.local_addr().unwrap()),
            pages: Arc::default(),
            requests: Arc::default(),
        };
        let serving = site.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut request = String::new();
                for line in BufReader::new(&stream).lines() {
                    let line = line.unwrap();
                    if line.is_empty() {
                        break;
                    }
                    request.push_str(&line);
                    request.push('\n');
                }
                let path = request.split(' ').nth(1).unwrap().to_owned();
                serving.requests.lock().unwrap().push(request);
                let pages = serving.pages.lock().unwrap();
                let page = pages.iter().rev().find(|(name, _)| *name == path);
                let (status, body) = match page {
                    Some((_, body)) => ("200 OK", body.clone()),
                    None => ("404 Not Found", Vec::new()),
                };
                let length = body.len();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(&body);
            }
        });
        site
    }

    fn put(&self, path: &str, body: impl Into<Vec<u8>>) {
        self.pages
            .lock()
            .unwrap()
            .push((path.to_owned(), body.into()));
    }

    fn source(&self) -> Source {
        let keys = vec![
            key(1).verifying_key().to_bytes(),
            key(2).verifying_key().to_bytes(),
        ];
        Source::new(format!("{}/stable.json", self.url), keys).unwrap()
    }

    fn payload(&self, version: &str, sequence: u64, installer: &[u8]) -> String {
        let (published, expires) = (NOW - DAY, NOW + 90 * DAY);
        let (url, size) = (&self.url, installer.len());
        let sha256 = hex(&kryv_crypto::sha256(&[installer]));
        format!(
            r#"{{"format":1,"sequence":{sequence},"version":"{version}","published":{published},"expires":{expires},"notes":"Fixes","files":[{{"target":"x86_64-pc-windows-msvc","url":"{url}/setup.exe","size":{size},"sha256":"{sha256}"}}]}}"#
        )
    }

    fn check(&self, version: &str, sequence: u64, now: i64) -> Result<Checked, Error> {
        let version = version.parse::<Version>().unwrap();
        let known = Known {
            version,
            sequence,
            now,
        };
        check(&HttpTransport::for_downloads(), &self.source(), &known)
    }
}

#[test]
fn a_preview_is_only_offered_to_who_has_one() {
    let site = Site::new();
    for (running, listed, is_offered) in [
        ("0.1.0-beta.1", "0.1.0-beta.2", true),
        ("0.1.0-beta.2", "0.1.0-beta.10", true),
        ("0.1.0-beta.2", "0.1.0", true),
        ("0.1.0", "0.2.0-beta.1", false),
        ("0.1.0", "0.1.0-beta.2", false),
        ("0.1.0-beta.2", "0.1.0-beta.2", false),
        ("0.1.0-beta.2", "0.1.0-beta.1", false),
    ] {
        let list = sign(&key(1), &site.payload(listed, 7, b"fake"));
        site.put("/stable.json", list);
        let release = site.check(running, 0, NOW).unwrap().release;
        assert_eq!(release.is_some(), is_offered, "{running} {listed}");
    }
}

#[test]
fn a_newer_version_is_found_and_its_installer_is_the_signed_one() {
    let site = Site::new();
    let program = b"a fake installer";
    site.put(
        "/stable.json",
        sign(&key(2), &site.payload("0.2.0", 7, program)),
    );
    site.put("/setup.exe", program);
    let checked = site.check("0.1.0", 6, NOW).unwrap();
    assert_eq!(checked.sequence, 7);
    let release = checked.release.unwrap();
    assert_eq!(
        (release.version.to_string(), release.notes.as_str()),
        ("0.2.0".to_owned(), "Fixes")
    );

    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("updates");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("older.exe"), "left behind").unwrap();
    let transport = HttpTransport::for_downloads();
    let installer = Installer::download(&transport, &release, &folder).unwrap();
    assert_eq!(std::fs::read(installer.path()).unwrap(), program);
    assert!(!folder.join("older.exe").exists());
    // Nobody can change it between the check and the start.
    #[cfg(windows)]
    {
        assert!(std::fs::write(installer.path(), "changed").is_err());
        assert!(std::fs::remove_file(installer.path()).is_err());
        assert!(std::fs::rename(installer.path(), folder.join("other.exe")).is_err());
    }
    drop(installer);

    site.put("/setup.exe", b"A fake installer");
    let error = Installer::download(&transport, &release, &folder).unwrap_err();
    assert!(matches!(error, Error::WrongInstaller));
    site.put("/setup.exe", b"a fake installer and something else");
    let error = Installer::download(&transport, &release, &folder).unwrap_err();
    assert!(matches!(error, Error::WrongInstaller));

    // Nothing about this computer or the vault travels.
    for request in site.requests.lock().unwrap().iter() {
        let request = request.to_lowercase();
        assert!(
            !request.contains("cookie") && !request.contains("0.1.0"),
            "{request}"
        );
        assert!(request.contains("user-agent: kryv\n"), "{request}");
    }
}

#[test]
fn an_installer_can_start_while_it_cannot_be_changed() {
    let system = std::env::var_os("SystemRoot");
    let Some(system) = system else { return };
    // Any small program that ends by itself.
    let program = std::fs::read(std::path::Path::new(&system).join("System32/whoami.exe")).unwrap();
    let site = Site::new();
    site.put(
        "/stable.json",
        sign(&key(1), &site.payload("0.2.0", 1, &program)),
    );
    site.put("/setup.exe", program);
    let release = site.check("0.1.0", 0, NOW).unwrap().release.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let transport = HttpTransport::for_downloads();
    let installer = Installer::download(&transport, &release, &dir.path().join("updates")).unwrap();
    installer.start().unwrap();
}

#[test]
fn the_same_or_an_older_version_is_never_offered() {
    let site = Site::new();
    site.put(
        "/stable.json",
        sign(&key(1), &site.payload("0.2.0", 7, b"x")),
    );
    assert!(site.check("0.2.0", 7, NOW).unwrap().release.is_none());
    assert!(site.check("0.3.0", 7, NOW).unwrap().release.is_none());
    // An old manifest, even if it is newer than what is installed.
    assert!(matches!(site.check("0.1.0", 8, NOW), Err(Error::Older)));
    assert!(matches!(
        site.check("0.1.0", 7, NOW + 91 * DAY),
        Err(Error::Expired)
    ));
}

/// Otherwise whoever stole a key once, or a computer with a wrong clock, could stop every later version.
#[test]
fn a_number_from_the_future_does_not_stop_the_ones_of_today() {
    let source = Source::new(
        "https://kryv.example/x".to_owned(),
        vec![key(1).verifying_key().to_bytes()],
    )
    .unwrap();
    let day = 24 * 60 * 60;
    let today = u64::try_from(NOW).unwrap() / 1000;
    for (sequence, is_right) in [
        (today, true),
        (today + day, true),
        (today + day + 1, false),
        (u64::MAX, false),
    ] {
        let payload = format!(
            r#"{{"format":1,"sequence":{sequence},"version":"0.2.0","published":1,"expires":9000000000000,"notes":"","files":[{{"target":"x86_64-pc-windows-msvc","url":"https://kryv.example/s","size":1,"sha256":"{}"}}]}}"#,
            "0".repeat(64)
        );
        let known = Known {
            version: "0.1.0".parse().unwrap(),
            sequence: 0,
            now: NOW,
        };
        let text = sign(&key(1), &payload).into_bytes();
        let result = check(&Fixed(text), &source, &known);
        assert_eq!(result.is_ok(), is_right, "{sequence}");
        assert!(is_right || matches!(result, Err(Error::Early)));
    }
}

#[test]
fn only_the_keys_of_the_build_count() {
    let site = Site::new();
    let payload = site.payload("0.2.0", 7, b"x");
    let good = sign(&key(1), &payload);
    let other = STANDARD.encode(site.payload("9.0.0", 7, b"x"));
    let swapped = good.replacen(&STANDARD.encode(&payload), &other, 1);
    let bare = {
        // The same key, for another purpose.
        let signature = STANDARD.encode(key(1).sign(payload.as_bytes()).to_bytes());
        format!(
            r#"{{"payload":"{}","signatures":["{signature}"]}}"#,
            STANDARD.encode(&payload)
        )
    };
    for text in [
        sign(&key(3), &payload),
        swapped,
        bare,
        payload.clone(),
        String::new(),
        "<html>Sign in to the network</html>".to_owned(),
        " ".repeat(70_000),
        good.replacen(
            "\"signatures\":[",
            "\"signatures\":[\"\",\"\",\"\",\"\",",
            1,
        ),
        // Signed, and still not valid.
        sign(
            &key(1),
            &payload.replace("http://127.0.0.1", "http://kryv.example"),
        ),
        sign(&key(1), &payload.replace("\"format\":1", "\"format\":2")),
        sign(&key(1), &payload.replace("x86_64", "aarch64")),
        sign(
            &key(1),
            &payload.replace("\"size\":1", "\"size\":999999999999"),
        ),
        sign(&key(1), &payload.replace("0.2.0", "0.2.0-beta")),
    ] {
        site.put("/stable.json", text.clone());
        let result = site.check("0.1.0", 0, NOW);
        assert!(
            matches!(result, Err(Error::Untrusted)),
            "{result:?}: {}",
            &text[..text.len().min(80)]
        );
    }
    // While a key takes the place of another, a manifest has both signatures.
    let unknown = STANDARD.encode(key(3).sign(b"x").to_bytes());
    let both = good.replacen(
        "\"signatures\":[",
        &format!("\"signatures\":[\"{unknown}\","),
        1,
    );
    site.put("/stable.json", both);
    assert!(site.check("0.1.0", 0, NOW).is_ok());
}

#[test]
fn without_network_there_is_only_an_error() {
    let site = Site::new();
    assert!(matches!(
        site.check("0.1.0", 0, NOW),
        Err(Error::Status(404))
    ));
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let gone = Source::new(format!("http://127.0.0.1:{port}/x"), vec![[1; 32]]).unwrap();
    let known = Known {
        version: "0.1.0".parse().unwrap(),
        sequence: 0,
        now: NOW,
    };
    let result = check(&HttpTransport::for_downloads(), &gone, &known);
    assert!(matches!(result, Err(Error::Unreachable(_))));
}

proptest! {
    #[test]
    fn a_changed_byte_is_never_accepted(at in any::<prop::sample::Index>(), change in 1..=255_u8) {
        let payload = r#"{"format":1,"sequence":1,"version":"0.2.0","published":1,"expires":9000000000000,"notes":"","files":[{"target":"x86_64-pc-windows-msvc","url":"https://kryv.example/s","size":1,"sha256":"0000000000000000000000000000000000000000000000000000000000000000"}]}"#;
        let good = sign(&key(1), payload);
        let source = Source::new("https://kryv.example/x".to_owned(), vec![key(1).verifying_key().to_bytes()]).unwrap();
        let known = Known { version: "0.1.0".parse().unwrap(), sequence: 0, now: NOW };
        let expected = check(&Fixed(good.clone().into_bytes()), &source, &known).unwrap();
        let mut bad = good.into_bytes();
        let at = at.index(bad.len());
        bad[at] ^= change;
        // A space for another one says the same.
        if let Ok(checked) = check(&Fixed(bad), &source, &known) {
            prop_assert_eq!(checked, expected);
        }
    }
}

/// Made by `ui/scripts/release.mjs` with a key that does not exist any more.
#[test]
fn what_the_release_script_signs_is_accepted() {
    let text = include_bytes!("fixtures/stable.json").to_vec();
    let key = [
        0x63, 0x1e, 0x6a, 0x17, 0xba, 0x59, 0x45, 0x07, 0x6d, 0xf0, 0x6d, 0xb5, 0x08, 0x8c, 0x38,
        0x3d, 0xcb, 0xfc, 0xe6, 0xe0, 0x53, 0xda, 0x18, 0xa2, 0xc1, 0x41, 0x4a, 0x0d, 0x57, 0x48,
        0xd3, 0xc4,
    ];
    let source = Source::new("https://kryv.example/stable.json".to_owned(), vec![key]).unwrap();
    let known = Known {
        version: "0.1.0".parse().unwrap(),
        sequence: 0,
        now: NOW,
    };
    let checked = check(&Fixed(text), &source, &known).unwrap();
    assert_eq!(checked.sequence, 1_800_000_000);
    let release = checked.release.unwrap();
    assert_eq!(
        (release.version.to_string().as_str(), release.download.size),
        ("0.2.0", 16)
    );
    assert_eq!(release.notes, "### Fixed\n\n- A fake fix");
}

/// Always answers the same.
struct Fixed(Vec<u8>);

impl kryv_sync::Transport for Fixed {
    fn send(&self, _: &kryv_sync::Request) -> kryv_sync::Result<kryv_sync::Response> {
        let body = self.0.clone();
        Ok(kryv_sync::Response { status: 200, body })
    }
}
