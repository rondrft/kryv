//! How long the usual operations take with many variables: `cargo bench -p kryv-core`. Each one runs several times, and
//! the table has the median and the slowest. No other tool is needed, and nothing outside of a temporary folder
//! changes.

#![allow(clippy::print_stdout, clippy::unwrap_used, dead_code, missing_docs)]

#[path = "../tests/common/mod.rs"]
mod common;

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::{Machine, add, locked, password, push};
use kryv_core::{Credential, Project};
use kryv_crypto::KdfParams;
use secrecy::SecretString;

/// Variables of the large project.
const LARGE: usize = 5_000;
/// Projects of the long list, with 20 variables each.
const MANY: usize = 300;

fn main() {
    println!("{:<44}{:>10}{:>10}", "", "median", "slowest");
    let machine = locked();
    measure("calibrate the password", 5, || {
        KdfParams::calibrate(Duration::from_millis(500)).unwrap();
    });
    measure("unlock with the password", 7, || unlock(&machine));
    unlock(&machine);
    measure("open the vault, already unlocked", 50, || {
        machine.kryv.open().unwrap();
    });

    let (folder, large) = project(&machine, "large", LARGE);
    let mut workspace = machine.kryv.open().unwrap();
    let mut turn = 0;
    measure("save 5000 variables, all changed", 5, || {
        turn += 1;
        fs::write(folder.join(".env"), env(LARGE, turn)).unwrap();
        push(&mut workspace, &folder, &large);
    });
    measure("save 5000 variables, one changed", 10, || {
        turn += 1;
        let changed = env(LARGE, 5) + &format!("LAST=fake-value-{turn}\n");
        fs::write(folder.join(".env"), changed).unwrap();
        push(&mut workspace, &folder, &large);
    });
    measure("write the file of 5000 variables", 10, || {
        fs::remove_file(folder.join(".env")).unwrap();
        workspace.pull(&folder, large.id, &[], false).unwrap();
    });
    measure("show the project of 5000 variables", 10, || {
        workspace.detail(large.id).unwrap();
    });
    let detail = workspace.detail(large.id).unwrap();
    let variable = detail.files[0].variables[LARGE / 2].clone();
    let mut rev = variable.rev;
    measure("edit one variable of 5000", 20, || {
        rev += 1;
        let value = SecretString::from(format!("fake-edit-{rev}"));
        let edit = workspace.edit_variable(variable.id, rev - 1, Some(&value), None);
        edit.unwrap().unwrap();
    });
    drop(workspace);

    for number in 0..MANY {
        project(&machine, &format!("small-{number:03}"), 20);
    }
    let mut workspace = machine.kryv.open().unwrap();
    measure("list 301 projects", 20, || {
        workspace.list_projects().unwrap();
    });
    measure("list 301 projects with their state", 5, || {
        workspace.summaries().unwrap();
    });
    let mut copy = 0;
    measure("export the vault", 5, || {
        copy += 1;
        let path = machine.dir.path().join(format!("copy-{copy}.kryv"));
        workspace.export(&path).unwrap();
    });
    measure("check every record of the vault", 5, || {
        workspace.verify().unwrap();
    });
}

fn unlock(machine: &Machine) {
    let password = password();
    machine
        .kryv
        .unlock(Credential::Password(&password))
        .unwrap();
}

fn env(variables: usize, turn: usize) -> String {
    (0..variables).fold(String::new(), |mut text, key| {
        writeln!(text, "FAKE_KEY_{key}=fake-value-{turn}-{key}").unwrap();
        text
    })
}

fn project(machine: &Machine, name: &str, variables: usize) -> (PathBuf, Project) {
    let folder = machine.dir.path().join(name);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(".env"), env(variables, 0)).unwrap();
    let mut workspace = machine.kryv.open().unwrap();
    let project = add(&mut workspace, &folder);
    push(&mut workspace, &folder, &project);
    (folder, project)
}

fn measure(what: &str, times: usize, mut run: impl FnMut()) {
    let mut taken: Vec<Duration> = (0..times)
        .map(|_| {
            let start = Instant::now();
            run();
            start.elapsed()
        })
        .collect();
    taken.sort();
    let ms = |time: Duration| format!("{:.1} ms", time.as_secs_f64() * 1000.0);
    println!(
        "{what:<44}{:>10}{:>10}",
        ms(taken[times / 2]),
        ms(taken[times - 1])
    );
}
