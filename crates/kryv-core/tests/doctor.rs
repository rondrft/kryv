#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::env;
use std::fs;
use std::path::Path;

use common::{MemoryStore, add, git, locked, push, unlocked};
use kryv_core::{Check, Kryv, Level};

fn diagnose(kryv: &Kryv) -> Vec<Check> {
    kryv.diagnose(&env::current_exe().unwrap(), None)
}

fn find<'a>(checks: &'a [Check], name: &str) -> &'a Check {
    let found = checks.iter().find(|check| check.name == name);
    found.unwrap_or_else(|| panic!("no {name} in {checks:?}"))
}

#[test]
fn a_healthy_vault_has_no_problems() {
    let machine = unlocked();
    let folder = machine.repository("shop");
    fs::write(folder.join(".env"), "KEY=fake\n").unwrap();
    let mut workspace = machine.open();
    let project = add(&mut workspace, &folder);
    push(&mut workspace, &folder, &project);
    drop(workspace);
    let before = fs::read(machine.session()).unwrap();
    let checks = diagnose(&machine.kryv);
    let problem = checks.iter().find(|check| check.level == Level::Problem);
    assert_eq!(problem, None);
    assert!(find(&checks, "Vault").text.contains("decrypts"));
    assert!(find(&checks, "Session").text.contains("15 more minutes"));
    // Looking is not using, so the session is not renewed.
    assert_eq!(fs::read(machine.session()).unwrap(), before);
}

#[test]
fn it_works_without_a_vault_and_with_a_locked_one() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let kryv = Kryv::new(home.clone(), Box::new(MemoryStore::default()));
    assert_eq!(find(&diagnose(&kryv), "Vault").level, Level::Note);
    assert!(!home.exists(), "looking created the data folder");

    let checks = diagnose(&locked().kryv);
    assert_eq!(find(&checks, "Vault").level, Level::Note);
    assert_eq!(find(&checks, "Session").text, "locked");
}

#[test]
fn damage_and_leftovers_are_reported() {
    let machine = unlocked();
    let folder = machine.repository("shop");
    let gone = machine.repository("gone");
    let mut workspace = machine.open();
    add(&mut workspace, &folder);
    add(&mut workspace, &gone);
    drop(workspace);
    fs::remove_dir_all(&gone).unwrap();
    let leftover = ".env.kryv-0123456789abcdef";
    fs::write(folder.join(leftover), "KEY=fake\n").unwrap();
    let home = machine.dir.path().join("home");
    fs::write(home.join("replaced-1.db"), "").unwrap();
    fs::write(home.join("incoming-1.db"), "").unwrap();
    fs::write(home.join("before-format-4-1.db.0a.partial"), "").unwrap();

    let checks = diagnose(&machine.kryv);
    let unfinished = find(&checks, "Unfinished files");
    assert_eq!(unfinished.level, Level::Problem);
    assert!(unfinished.text.contains(leftover));
    let projects = find(&checks, "Projects");
    assert!(projects.level == Level::Note && projects.text.contains("gone"));
    assert_eq!(find(&checks, "Old vaults").text, "replaced-1.db");
    assert_eq!(find(&checks, "Unfinished restore").text, "incoming-1.db");
    let copies = find(&checks, "Unfinished copy");
    assert_eq!(copies.text, "before-format-4-1.db.0a.partial");

    machine.kryv.lock().unwrap();
    fs::write(home.join("vault.db"), "not a vault at all").unwrap();
    let checks = diagnose(&machine.kryv);
    assert_eq!(find(&checks, "Vault").level, Level::Problem);
}

#[test]
fn the_command_that_path_finds_is_compared() {
    let dir = tempfile::tempdir().unwrap();
    let [ours, other] = ["ours", "other"].map(|name| {
        let folder = dir.path().join(name);
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("kryv.exe"), name).unwrap();
        folder
    });
    let kryv = Kryv::new(dir.path().join("home"), Box::new(MemoryStore::default()));
    let level = |folders: &[&Path]| {
        let path = env::join_paths(folders).unwrap();
        let checks = kryv.diagnose(&ours.join("kryv.exe"), Some(&path));
        find(&checks, "Command").level
    };
    assert_eq!(level(&[&ours, &other]), Level::Good);
    assert_eq!(level(&[&other, &ours]), Level::Problem);
    assert_eq!(level(&[Path::new("relative")]), Level::Note);
}

#[cfg(windows)]
#[test]
fn a_vault_that_others_can_open_is_a_problem() {
    let machine = locked();
    let vault = machine.dir.path().join("home/vault.db");
    let granted = std::process::Command::new("icacls.exe")
        .arg(&vault)
        .args(["/grant", "*S-1-5-32-545:R"])
        .output()
        .unwrap();
    assert!(granted.status.success());
    let checks = diagnose(&machine.kryv);
    assert_eq!(find(&checks, "Permissions").level, Level::Problem);
}

#[cfg(unix)]
#[test]
fn a_vault_that_others_can_read_is_a_problem() {
    use std::os::unix::fs::PermissionsExt;
    let machine = locked();
    let vault = machine.dir.path().join("home/vault.db");
    assert_eq!(
        find(&diagnose(&machine.kryv), "Permissions").level,
        Level::Good
    );
    fs::set_permissions(&vault, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(
        find(&diagnose(&machine.kryv), "Permissions").level,
        Level::Problem
    );
}

/// The report goes to a public place, so nothing that the user wrote or chose can be in it.
#[test]
fn the_report_has_nothing_of_the_user() {
    let machine = unlocked();
    let folder = machine.repository("fake-secret-project");
    git(
        &folder,
        &[
            "remote",
            "add",
            "origin",
            "https://git.example/fake-owner/fake-repo.git",
        ],
    );
    fs::write(folder.join(".gitignore"), ".env*\n").unwrap();
    fs::write(
        folder.join(".env.fakefile"),
        "FAKE_NAME=fake-value # fake note\nOTHER=x\n",
    )
    .unwrap();
    let mut workspace = machine.open();
    let project = add(&mut workspace, &folder);
    push(&mut workspace, &folder, &project);
    drop(workspace);
    let secrets = [
        "fake",
        "FAKE",
        "OTHER",
        "git.example",
        "home",
        "Users",
        "Temp",
    ];
    let report = || {
        let report = machine
            .kryv
            .report(&diagnose(&machine.kryv), &[("Program", "test".into())]);
        for secret in secrets {
            assert!(!report.contains(secret), "{secret} is in {report}");
        }
        if let Some(user) = env::var("USERNAME").ok().filter(|name| name.len() > 3) {
            assert!(!report.contains(&user), "{report}");
        }
        report
    };
    let open = report();
    for line in [
        "Projects: 1\n",
        "Variables: 2\n",
        "Files: 1\n",
        "Vault: ok\n",
        "Program: test\n",
    ] {
        assert!(open.contains(line), "{line} is not in {open}");
    }

    // A folder that is gone and a file that was interrupted, whose names the checks do say.
    fs::rename(&folder, machine.dir.path().join("fake-other")).unwrap();
    assert!(report().contains("Projects: note\n"));
    machine.kryv.lock().unwrap();
    assert!(report().contains("Contents: locked\n"));
    let vault = machine.dir.path().join("home/vault.db");
    fs::write(&vault, "fake text that is not a vault").unwrap();
    assert!(report().contains("Contents: the file is not a vault\n"));
    fs::remove_dir_all(machine.dir.path().join("home")).unwrap();
    assert!(report().contains("Vault file: none\n"));
}
