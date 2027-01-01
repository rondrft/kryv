//! Runs the real program with `--quit`. Nothing here opens its window.

#![allow(clippy::unwrap_used, missing_docs)]

use std::fs;
use std::process::Command;

use kryv_platform::Signal;

/// The name that a development build of the application uses.
const SIGNAL: &str = "dev.kryv.desktop-quit-dev";

#[test]
fn quitting_sends_one_signal_and_touches_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    fs::create_dir(&home).unwrap();
    let files = [
        ("vault.db", "not a vault"),
        ("session", "not a session"),
        ("device", "not a device"),
    ];
    for (name, text) in files {
        fs::write(home.join(name), text).unwrap();
    }
    let quit = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kryv-app"));
        // In macOS the signal is in the home folder, so both programs need the same one.
        if !cfg!(target_os = "macos") {
            command.env("HOME", dir.path());
        }
        command
            .arg("--quit")
            .env("KRYV_HOME", &home)
            // Where the application would otherwise keep its settings and its browser profile.
            .env("LOCALAPPDATA", dir.path())
            .env("APPDATA", dir.path())
            .env("XDG_CONFIG_HOME", dir.path())
            .env("XDG_DATA_HOME", dir.path())
            .spawn()
            .unwrap()
    };

    // With nothing to close it ends without starting the application.
    assert!(quit().wait().unwrap().success());

    let signal = Signal::receive(SIGNAL).unwrap();
    let mut sender = quit();
    signal.wait().unwrap();
    // It waits until the application is gone.
    assert!(sender.try_wait().unwrap().is_none());
    drop(signal);
    assert!(sender.wait().unwrap().success());

    for (name, text) in files {
        assert_eq!(fs::read_to_string(home.join(name)).unwrap(), text);
    }
    assert_eq!(fs::read_dir(&home).unwrap().count(), files.len());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}
