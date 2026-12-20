#![cfg(windows)]
#![allow(clippy::unwrap_used, missing_docs)]

use std::fs;
use std::io::{ErrorKind, Write};
use std::process::Command;

use kryv_platform::{create_private, delete_secret, load_secret, store_secret};

#[test]
fn private_files_grant_access_to_the_user_and_the_system_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("secret é.env");
    let mut file = create_private(&path).unwrap();
    file.write_all(b"KEY=fake").unwrap();
    drop(file);
    assert_eq!(fs::read(&path).unwrap(), b"KEY=fake");
    assert_eq!(
        create_private(&path).unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );

    let script = "$acl = Get-Acl -LiteralPath $env:TARGET; \
        $me = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value; \
        $acl.AreAccessRulesProtected; \
        $acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]) | \
        ForEach-Object { $_.IdentityReference.Value.Replace($me, 'me') } | Sort-Object";
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("TARGET", &path)
        .env_remove("PSModulePath")
        .output()
        .unwrap();
    let output = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<_> = output.lines().map(str::trim).collect();
    assert_eq!(lines, ["True", "me", "S-1-5-18"]);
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
}

#[test]
fn names_with_an_embedded_nul_are_rejected() {
    assert_eq!(
        store_secret("a\0b", b"x").unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
}

#[cfg(feature = "window")]
#[test]
fn a_change_in_a_registry_key_is_noticed() {
    use std::sync::mpsc;
    use std::time::Duration;

    let path = format!(r"Software\KryvTest-{}", std::process::id());
    let reg = |arguments: &[&str]| {
        let key = format!(r"HKCU\{path}");
        let mut command = Command::new("reg.exe");
        command.arg(arguments[0]).arg(key).args(&arguments[1..]);
        assert!(command.output().unwrap().status.success());
    };
    assert!(kryv_platform::watch_user_key(&path, || {}).is_err());

    reg(&["add", "/f"]);
    let (sender, receiver) = mpsc::channel();
    let watched = path.clone();
    std::thread::spawn(move || {
        kryv_platform::watch_user_key(&watched, || sender.send(()).unwrap_or_default())
    });
    let mut changes = 0;
    for value in 0..20 {
        reg(&["add", "/v", "Light", "/d", &value.to_string(), "/f"]);
        changes += usize::from(receiver.recv_timeout(Duration::from_millis(500)).is_ok());
    }
    reg(&["delete", "/f"]);
    // The first ones can come before the thread starts to watch.
    assert!(changes >= 10, "{changes}");
}
