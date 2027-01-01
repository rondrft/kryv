//! Ends the process while it writes, at any moment, and looks at what is left.

#![allow(clippy::unwrap_used, clippy::print_stdout, missing_docs)]

mod common;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use common::{MemoryStore, add, locked, password, push};
use kryv_core::{Credential, Kryv, Workspace};
use secrecy::ExposeSecret;

const HOME: &str = "KRYV_CRASH_HOME";
const VARIABLES: usize = 400;

fn env_file(turn: usize) -> String {
    (0..VARIABLES)
        .map(|key| format!("KEY_{key}=fake-{turn}\n"))
        .collect()
}

fn open(home: &Path) -> Workspace {
    let kryv = Kryv::new(home.to_owned(), Box::new(MemoryStore::default()));
    kryv.unlock(Credential::Password(&password())).unwrap();
    kryv.open().unwrap()
}

/// Not a test: what the other one starts and ends.
#[test]
fn child() {
    let Some(home) = env::var_os(HOME).map(PathBuf::from) else {
        return;
    };
    let folder = home.with_file_name("project");
    let mut workspace = open(&home);
    let project = workspace.list_projects().unwrap()[0].0.clone();
    println!("\nready");
    let mut turn = 0;
    loop {
        turn += 1;
        fs::write(folder.join(".env"), env_file(turn)).unwrap();
        push(&mut workspace, &folder, &project);
        println!("saved {turn}");
        workspace.pull(&folder, project.id, &[], true).unwrap();
    }
}

#[test]
fn ending_the_process_while_it_writes_leaves_a_whole_vault() {
    let machine = locked();
    let home = machine.dir.path().join("home");
    let folder = machine.dir.path().join("project");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join(".env"), env_file(0)).unwrap();
    let mut workspace = open(&home);
    let project = add(&mut workspace, &folder);
    push(&mut workspace, &folder, &project);
    drop(workspace);

    let mut are_cut = 0;
    let start = Instant::now();
    for round in 0..12 {
        let mut child = Command::new(env::current_exe().unwrap())
            .args(["child", "--exact", "--nocapture"])
            .env(HOME, &home)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        while lines.next().unwrap().unwrap() != "ready" {}
        // Another moment of the work each time.
        thread::sleep(Duration::from_millis(20 + round * 13));
        child.kill().unwrap();
        child.wait().unwrap();
        // A line that was being written does not count.
        let said = lines.map_while(Result::ok);
        let saved = said.filter_map(|line| line.strip_prefix("saved ")?.parse::<usize>().ok());
        let saved = saved.last();

        let mut workspace = open(&home);
        workspace.verify().unwrap();
        let detail = workspace.detail(project.id).unwrap();
        let variables = &detail.files[0].variables;
        assert_eq!(variables.len(), VARIABLES);
        let first = workspace.reveal(variables[0].id).unwrap();
        for variable in variables {
            let value = workspace.reveal(variable.id).unwrap();
            assert_eq!(
                value.expose_secret(),
                first.expose_secret(),
                "half of a change"
            );
        }
        // What it said that it saved is there, or something later is.
        let turn: usize = first.expose_secret()["fake-".len()..].parse().unwrap();
        if let Some(saved) = saved {
            assert!(turn == saved || turn == saved + 1, "{turn} after {saved}");
            are_cut += 1;
        }
        // The vault can still be written.
        fs::write(folder.join(".env"), env_file(0)).unwrap();
        push(&mut workspace, &folder, &project);
    }
    assert!(
        are_cut > 3,
        "it ended before saving anything, after {:?}",
        start.elapsed()
    );
}

/// `KRYV_SMALL_DISK` has to be a folder in a disk of a few dozen megabytes that has nothing else.
#[test]
#[ignore = "needs a small disk"]
fn a_full_disk_loses_nothing_that_was_saved() {
    let disk = PathBuf::from(env::var_os("KRYV_SMALL_DISK").expect("KRYV_SMALL_DISK is not set"));
    let dir = tempfile::tempdir_in(&disk).unwrap();
    let projects = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let kryv = Kryv::new(home.clone(), Box::new(MemoryStore::default()));
    kryv.init(&password()).unwrap();
    let mut workspace = open(&home);
    let folder = projects.path().join("project");
    fs::create_dir(&folder).unwrap();
    let save = |workspace: &mut Workspace, turn: usize| {
        let big = "x".repeat(60_000);
        let text: String = (0..12)
            .map(|key| format!("KEY_{key}={turn}-{big}\n"))
            .collect();
        fs::write(folder.join(".env"), text).unwrap();
        let project = workspace.list_projects().unwrap()[0].0.id;
        let plan = workspace.plan_push(&folder, project, &[], false, false)?;
        workspace.push(&plan)
    };
    fs::write(folder.join(".env"), "").unwrap();
    add(&mut workspace, &folder);
    let mut turn = 0;
    let error = loop {
        turn += 1;
        assert!(turn < 1000, "the disk is not small");
        if let Err(error) = save(&mut workspace, turn) {
            break error;
        }
    };
    println!("after {turn} changes: {error}, {:?}", error.file_advice());
    assert!(error.file_advice().is_some());
    let first = |workspace: &mut Workspace| {
        workspace.verify().unwrap();
        let project = workspace.list_projects().unwrap()[0].0.id;
        let id = workspace.detail(project).unwrap().files[0].variables[0].id;
        let value = workspace.reveal(id).unwrap();
        value.expose_secret().split('-').next().unwrap().to_owned()
    };
    assert_eq!(first(&mut workspace), (turn - 1).to_string());
    drop(workspace);
    // Opening it again needs no more space than there is.
    let mut workspace = open(&home);
    assert_eq!(first(&mut workspace), (turn - 1).to_string());
}

#[test]
#[cfg(unix)]
fn a_read_only_folder_is_explained_and_changes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let machine = locked();
    let home = machine.dir.path().join("home");
    let before = fs::read(home.join("vault.db")).unwrap();
    let allow = |mode| fs::set_permissions(&home, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o500);
    if fs::write(home.join("probe"), "").is_ok() {
        // The administrator can write anywhere.
        return;
    }
    let kryv = Kryv::new(home.clone(), Box::new(MemoryStore::default()));
    let unlocked = kryv.unlock(Credential::Password(&password()));
    allow(0o700);
    let error = unlocked.unwrap_err();
    let advice = error.file_advice().unwrap_or_else(|| panic!("{error:?}"));
    assert!(advice.contains("refused access"), "{advice}");
    assert_eq!(fs::read(home.join("vault.db")).unwrap(), before);
    open(&home).verify().unwrap();
}

#[test]
#[cfg(windows)]
fn a_folder_without_write_access_is_explained_and_changes_nothing() {
    let machine = locked();
    let home = machine.dir.path().join("home");
    let vault = home.join("vault.db");
    let before = fs::read(&vault).unwrap();
    let user = format!("{}:(OI)(CI)", env::var("USERNAME").unwrap());
    let access = |arguments: &[&str]| {
        let status = Command::new("icacls")
            .arg(&home)
            .args(arguments)
            .stdout(Stdio::null())
            .status();
        assert!(status.unwrap().success());
    };
    // Adding files and writing in them, which is all that a read-only folder forbids.
    access(&["/deny", &format!("{user}(WD,AD,WA,WEA)")]);
    let kryv = Kryv::new(home.clone(), Box::new(MemoryStore::default()));
    let unlocked = kryv.unlock(Credential::Password(&password()));
    access(&["/remove:d", &env::var("USERNAME").unwrap()]);
    let error = unlocked.unwrap_err();
    let advice = error.file_advice().unwrap_or_else(|| panic!("{error:?}"));
    assert!(advice.contains("refused access"), "{advice}");
    assert_eq!(fs::read(&vault).unwrap(), before);
    open(&home).verify().unwrap();
}
