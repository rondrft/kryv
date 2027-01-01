#![allow(clippy::unwrap_used, missing_docs)]
#![cfg(unix)]

use std::fs;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
#[cfg(target_os = "linux")]
use std::process::Command;

use kryv_platform::{
    create_private, create_private_folder, delete_secret, is_private, is_remote, load_secret,
    store_secret,
};

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn private_files_and_folders_are_only_for_the_user() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("a/b");
    create_private_folder(&folder).unwrap();
    create_private_folder(&folder).unwrap();
    assert_eq!(mode(&folder), 0o700);
    assert_eq!(mode(&dir.path().join("a")), 0o700);
    let path = folder.join("secret é.env");
    let mut file = create_private(&path).unwrap();
    file.write_all(b"KEY=fake").unwrap();
    assert_eq!(mode(&path), 0o600);
    assert!(is_private(&path).unwrap());
    assert_eq!(
        create_private(&path).unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );
    for open in [0o640, 0o604, 0o620] {
        fs::set_permissions(&path, fs::Permissions::from_mode(open)).unwrap();
        assert!(!is_private(&path).unwrap(), "{open:o}");
    }
    assert!(is_private(&folder.join("missing")).is_err());
}

#[test]
fn folders_of_this_computer_are_not_remote() {
    let here = std::env::temp_dir();
    for path in [here.as_path(), Path::new("/"), Path::new("/no/such/folder")] {
        assert!(!is_remote(path), "{path:?}");
    }
}

#[test]
fn secrets_are_stored_replaced_and_forgotten() {
    let name = format!("Kryv/test/{}", std::process::id());
    assert!(load_secret(&name).unwrap().is_none());
    store_secret(&name, b"first").unwrap();
    store_secret(&name, b"second").unwrap();
    assert_eq!(load_secret(&name).unwrap().unwrap().as_slice(), b"second");
    delete_secret(&name).unwrap();
    assert!(load_secret(&name).unwrap().is_none());
    delete_secret(&name).unwrap();
    assert_eq!(
        store_secret("a\0b", b"x").unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
}

/// Only the same user can read a secret, which disappears by itself.
#[cfg(target_os = "linux")]
#[test]
fn a_secret_ends_if_nobody_uses_it_and_others_cannot_read_it() {
    let name = format!("Kryv/test/limits/{}", std::process::id());
    store_secret(&name, b"fake").unwrap();
    let keys = fs::read_to_string("/proc/keys").unwrap_or_default();
    if keys.is_empty() {
        // Containers hide the file.
        delete_secret(&name).unwrap();
        return;
    }
    let line = keys.lines().find(|line| line.contains(&name)).unwrap();
    let fields: Vec<_> = line.split_whitespace().collect();
    assert!(matches!(fields[3], "19m" | "20m"), "{line}");
    assert_eq!(fields[4], "3f3f0000", "{line}");
    delete_secret(&name).unwrap();
}

/// What `protect` uses depends on variables, so each case is a process.
#[cfg(target_os = "linux")]
#[test]
fn a_protected_secret_needs_the_key_of_this_user() {
    let dir = tempfile::tempdir().unwrap();
    let run = |config: &str, action: &str| {
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "protects_for_another_test"])
            .env("XDG_CONFIG_HOME", dir.path().join(config))
            .env("KRYV_TEST_FILE", dir.path().join("sealed"))
            .env("KRYV_TEST_ACTION", action)
            .output()
            .unwrap();
        output.status.success()
    };
    assert!(run("one", "write"));
    assert!(run("one", "read"));
    assert!(!run("two", "read"), "it opens without the key");
    // Reading does not create another one, which would hide that this one is missing.
    assert!(!dir.path().join("two").exists());
    let key = dir.path().join("one/kryv/computer-key");
    assert_eq!(mode(&key), 0o600);
    assert_eq!(mode(key.parent().unwrap()), 0o700);
    assert_eq!(fs::metadata(&key).unwrap().len(), 32);
    assert_eq!(fs::read_dir(key.parent().unwrap()).unwrap().count(), 1);

    // A key that others can read, and a link to one, are refused instead of used.
    fs::set_permissions(&key, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(!run("one", "read"));
    fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(run("one", "read"));
    create_private_folder(&dir.path().join("link/kryv")).unwrap();
    std::os::unix::fs::symlink(&key, dir.path().join("link/kryv/computer-key")).unwrap();
    assert!(!run("link", "read"));
}

#[test]
#[ignore = "started by a_protected_secret_needs_the_key_of_this_user"]
fn protects_for_another_test() {
    let path = std::env::var_os("KRYV_TEST_FILE").unwrap();
    if std::env::var("KRYV_TEST_ACTION").unwrap() == "write" {
        let sealed = kryv_platform::protect("test", b"fake secret").unwrap();
        fs::write(path, sealed).unwrap();
    } else {
        let sealed = fs::read(path).unwrap();
        assert!(!sealed.windows(6).any(|part| part == b"secret"));
        let secret = kryv_platform::unprotect("test", &sealed).unwrap();
        assert_eq!(secret.as_slice(), b"fake secret");
        assert!(kryv_platform::unprotect("other", &sealed).is_err());
    }
}

/// In its own process, because it changes what the others can do with it.
#[cfg(target_os = "linux")]
#[test]
fn the_memory_is_closed_to_others() {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "closes_its_memory"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "started by the_memory_is_closed_to_others"]
fn closes_its_memory() {
    use std::os::unix::fs::MetadataExt;
    let owner = || fs::metadata("/proc/self/mem").unwrap().uid();
    let user = owner();
    kryv_platform::keep_heap_out_of_crash_reports().unwrap();
    // The system gives the memory to its administrator.
    assert_eq!(owner(), 0);
    // A program that it starts is an ordinary one.
    let script = "stat -c %u /proc/self/environ";
    let output = Command::new("sh").args(["-c", script]).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        user.to_string()
    );
}

#[cfg(feature = "window")]
#[test]
fn a_signal_reaches_its_receiver() {
    use std::time::Duration;

    use kryv_platform::{Signal, notify_signal, send_signal};

    if std::env::var_os("XDG_RUNTIME_DIR").is_none() && cfg!(target_os = "linux") {
        assert!(Signal::receive("kryv-test").is_err());
        return;
    }
    let name = format!("kryv-test-{}", std::process::id());
    assert!(send_signal(&name, Duration::ZERO).unwrap());
    assert!(!notify_signal(&name).unwrap());
    let signal = Signal::receive(&name).unwrap();
    let taken = Signal::receive(&name).err().unwrap();
    assert_eq!(taken.kind(), ErrorKind::AlreadyExists);
    assert!(notify_signal(&name).unwrap());
    signal.wait().unwrap();
    assert!(!send_signal(&name, Duration::ZERO).unwrap());
    signal.wait().unwrap();
    let receiver = std::thread::spawn(move || signal.wait());
    assert!(send_signal(&name, Duration::from_secs(10)).unwrap());
    receiver.join().unwrap().unwrap();
    // What the last one left does not stop the next.
    drop(Signal::receive(&name).unwrap());
    for other in ["../x", ""] {
        let error = Signal::receive(other).err().unwrap();
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
    }
}
