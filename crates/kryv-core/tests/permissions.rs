#![allow(clippy::unwrap_used, missing_docs)]
#![cfg(windows)]

mod common;

use std::path::Path;
use std::process::Command;

use common::{MemoryStore, password};
use kryv_core::{Credential, Kryv};

/// Who can access a file, and whether it ignores the permissions of its folder.
fn access(path: &Path) -> Vec<String> {
    let script = "$acl = Get-Acl -LiteralPath $env:TARGET; \
        $me = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value; \
        $acl.AreAccessRulesProtected; \
        $acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]) | \
        ForEach-Object { $_.IdentityReference.Value.Replace($me, 'me') } | Sort-Object";
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("TARGET", path)
        .env_remove("PSModulePath")
        .output()
        .unwrap();
    let output = String::from_utf8(output.stdout).unwrap();
    output.lines().map(|line| line.trim().to_owned()).collect()
}

#[test]
fn vaults_and_backups_are_private_even_in_a_shared_folder() {
    let dir = tempfile::tempdir().unwrap();
    // Everybody with an account can read whatever is created in the folder.
    let shared = Command::new("icacls.exe")
        .arg(dir.path())
        .args(["/grant", "*S-1-5-32-545:(OI)(CI)R"])
        .output()
        .unwrap();
    assert!(shared.status.success());
    let ordinary = dir.path().join("ordinary");
    std::fs::write(&ordinary, "").unwrap();
    assert!(access(&ordinary).contains(&"S-1-5-32-545".to_owned()));

    let kryv = |name: &str| {
        let home = dir.path().join(name);
        (
            Kryv::new(home, Box::new(MemoryStore::default())),
            dir.path().join(name).join("vault.db"),
        )
    };
    let private = ["True", "me", "S-1-5-18"];
    let password = password();
    let credential = Credential::Password(&password);
    let (first, created) = kryv("first");
    first.init(&password).unwrap();
    first.unlock(credential).unwrap();
    let backup = dir.path().join("backup.kryv");
    first.open().unwrap().export(&backup).unwrap();
    let (second, restored) = kryv("second");
    second.import(&backup, credential, false).unwrap();

    let found = [&created, &backup, &restored].map(|path| access(path));
    assert_eq!(found, [private; 3], "created, exported and restored");
}
