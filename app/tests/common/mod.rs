#![allow(clippy::unwrap_used, dead_code, missing_docs)]

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kryv_app::input::{Proof, Secret};
use kryv_app::{App, Event};
use kryv_core::{Kryv, SecretStore};
use secrecy::SecretString;
use tempfile::TempDir;
use zeroize::Zeroizing;

pub const PASSWORD: &str = "fake plum tractor umbrella";
pub const REMOTE: &str = "https://github.com/acme/shop.git";

#[derive(Clone, Default)]
pub struct MemoryStore(Arc<Mutex<HashMap<String, Vec<u8>>>>);

impl SecretStore for MemoryStore {
    fn store(&self, name: &str, secret: &[u8]) -> io::Result<()> {
        let mut secrets = self.0.lock().unwrap();
        secrets.insert(name.to_owned(), secret.to_vec());
        Ok(())
    }

    fn load(&self, name: &str) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
        let secrets = self.0.lock().unwrap();
        Ok(secrets.get(name).cloned().map(Zeroizing::new))
    }

    fn delete(&self, name: &str) -> io::Result<()> {
        self.0.lock().unwrap().remove(name);
        Ok(())
    }

    fn protect(&self, purpose: &str, secret: &[u8]) -> io::Result<Vec<u8>> {
        let name = format!("{purpose} {}", self.0.lock().unwrap().len());
        self.store(&name, secret)?;
        Ok(name.into_bytes())
    }

    fn unprotect(&self, purpose: &str, protected: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
        let name = String::from_utf8(protected.to_vec()).unwrap();
        assert!(name.starts_with(purpose));
        self.load(&name)?
            .ok_or(io::ErrorKind::PermissionDenied.into())
    }
}

impl MemoryStore {
    pub fn is_empty(&self) -> bool {
        self.0.lock().unwrap().is_empty()
    }
}

pub struct Machine {
    pub app: Arc<App>,
    pub events: Receiver<Event>,
    pub store: MemoryStore,
    /// Last, because Windows does not delete a folder that the application is watching.
    pub dir: TempDir,
}

/// A machine without a vault, whose sessions last `session`.
pub fn machine(session: Duration) -> Machine {
    let no_browser = |url: &str| panic!("something opened {url}");
    custom_machine(session, no_browser, |kryv| kryv)
}

/// The same, with another browser or another network.
pub fn custom_machine(
    session: Duration,
    browse: impl Fn(&str) -> io::Result<()> + Send + Sync + 'static,
    configure: impl FnOnce(Kryv) -> Kryv,
) -> Machine {
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let (sender, events) = channel();
    let kryv = Kryv::new(dir.path().join("home"), Box::new(store.clone()));
    let kryv = configure(kryv.with_session_length(session));
    let notify = move |event| {
        let _ = sender.send(event);
    };
    let app = App::with_browser(kryv, notify, browse);
    Machine {
        dir,
        store,
        app,
        events,
    }
}

pub fn unlocked(session: Duration) -> Machine {
    let machine = machine(session);
    machine.app.create_vault(&PASSWORD.into()).unwrap();
    machine.app.unlock(password(PASSWORD)).unwrap();
    machine
}

pub fn password(text: &str) -> Proof {
    Proof::Password(Secret(SecretString::from(text)))
}

impl Machine {
    /// A cloned project.
    pub fn clone_to(&self, name: &str) -> PathBuf {
        let folder = self.dir.path().join(name);
        fs::create_dir_all(&folder).unwrap();
        git(&folder, &["init", "-q"]);
        git(&folder, &["remote", "add", "origin", REMOTE]);
        folder
    }
}

fn git(folder: &Path, arguments: &[&str]) {
    let status = Command::new("git")
        .args(arguments)
        .current_dir(folder)
        .stdin(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
}
