#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::fs;
use std::path::PathBuf;

use common::{Machine, add, git, push, unlocked};
use kryv_core::{Error, FileState, Guard, Project, Workspace};
use secrecy::ExposeSecret;

struct Setup {
    workspace: Workspace,
    folder: PathBuf,
    project: Project,
    /// Last, because Windows does not delete the folder of an open vault.
    machine: Machine,
}

/// A linked repository whose `.env` is already in the vault.
fn setup(env: &str) -> Setup {
    let machine = unlocked();
    let mut workspace = machine.open();
    let folder = machine.repository("shop");
    fs::write(folder.join(".env"), env).unwrap();
    let project = add(&mut workspace, &folder);
    push(&mut workspace, &folder, &project);
    Setup {
        machine,
        workspace,
        folder,
        project,
    }
}

impl Setup {
    fn write(&self, file: &str, text: &str) {
        fs::write(self.folder.join(file), text).unwrap();
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.folder.join(file)).unwrap()
    }

    fn values(&mut self, names: &[&str]) -> Vec<(String, String)> {
        let names: Vec<String> = names.iter().map(ToString::to_string).collect();
        let values = self.workspace.variables(self.project.id, &names).unwrap();
        values
            .into_iter()
            .map(|(key, value)| (key, value.expose_secret().to_owned()))
            .collect()
    }

    fn state(&mut self) -> FileState {
        let states = self.workspace.status(&self.folder, self.project.id);
        states.unwrap().remove(0).1
    }
}

fn pair(key: &str, value: &str) -> (String, String) {
    (key.to_owned(), value.to_owned())
}

#[test]
fn a_plan_shows_changes_and_push_applies_them() {
    let mut setup = setup("A=1\nB=2\nC=3\n");
    setup.write(".env", "# note\nA=1\nC=fake\nD=4\n");
    setup.write(".env.example", "# The fourth\nD=\n# The first\nA=\n");
    let (folder, id) = (setup.folder.clone(), setup.project.id);
    let plan = setup
        .workspace
        .plan_push(&folder, id, &[], false, false)
        .unwrap();
    let file = &plan.files[0];
    assert_eq!(plan.files.len(), 1);
    assert_eq!(
        (&file.added, &file.changed),
        (&vec!["D".to_owned()], &vec!["C".to_owned()])
    );
    assert_eq!(
        (&file.removed, &file.described),
        (&vec!["B".to_owned()], &vec!["A".to_owned()])
    );
    assert!(file.layout_changed && !file.is_new && !file.is_unchanged());
    assert!(!format!("{plan:?}").contains("fake"));
    assert_eq!(setup.values(&[]).len(), 3, "planning changed the vault");

    setup.workspace.push(&plan).unwrap();
    let expected = [pair("A", "1"), pair("C", "fake"), pair("D", "4")];
    assert_eq!(setup.values(&[]), expected);
    let again = setup
        .workspace
        .plan_push(&folder, id, &[], false, false)
        .unwrap();
    assert!(again.files[0].is_unchanged());
    assert!(
        setup.workspace.push(&plan).is_err(),
        "an old plan was applied twice"
    );
}

#[test]
fn the_last_duplicate_wins_unless_strict() {
    let mut setup = setup("A=1\n");
    setup.write(".env", "A=1\nB=x\nA=2\n");
    let (folder, id) = (setup.folder.clone(), setup.project.id);
    let strict = setup.workspace.plan_push(&folder, id, &[], true, false);
    assert!(matches!(
        strict,
        Err(Error::DuplicateKeys(file, keys)) if file == ".env" && keys[0].lines == [1, 3]
    ));
    let plan = setup
        .workspace
        .plan_push(&folder, id, &[], false, false)
        .unwrap();
    assert_eq!(plan.files[0].duplicates.len(), 1);
    setup.workspace.push(&plan).unwrap();
    assert_eq!(setup.values(&[]), [pair("A", "2"), pair("B", "x")]);
    assert_eq!(setup.state(), FileState::Same);
}

#[test]
fn pull_restores_files_exactly() {
    let source = "\u{feff}# Shop\r\n\r\nexport A = 'x y' # note\r\nB=\"1\\n2\"\r\nC=";
    let mut setup = setup(source);
    fs::remove_file(setup.folder.join(".env")).unwrap();
    assert_eq!(setup.state(), FileState::OnlyInVault);
    let (folder, id) = (setup.folder.clone(), setup.project.id);
    let report = setup.workspace.pull(&folder, id, &[], false).unwrap();
    assert_eq!(report.written[0].guard, Guard::Added);
    assert_eq!(setup.read(".env"), source);
    assert_eq!(setup.read(".gitignore"), "/.env\n");
    let report = setup.workspace.pull(&folder, id, &[], false).unwrap();
    assert_eq!(report.unchanged, [".env"]);
}

#[test]
fn pull_never_overwrites_edits_silently() {
    let mut setup = setup("A=1\nB=2\n");
    setup.write(".env.local", "L=1\n");
    let (folder, id) = (setup.folder.clone(), setup.project.id);
    push(&mut setup.workspace, &folder, &setup.project);
    fs::remove_file(folder.join(".env.local")).unwrap();
    setup.write(".env", "A=edited\nB=2\nC=new\n");

    let keys = vec!["A".to_owned(), "C".to_owned()];
    assert_eq!(setup.state(), FileState::DiskChanged(keys.clone()));
    let result = setup.workspace.pull(&folder, id, &[], false);
    assert!(matches!(
        result,
        Err(Error::DiskChanged(drift)) if drift.len() == 1 && drift[0].keys == keys
    ));
    assert!(!folder.join(".env.local").exists(), "a partial pull");

    setup.write(".env", "not valid dotenv");
    let result = setup.workspace.pull(&folder, id, &[], false);
    assert!(matches!(result, Err(Error::DiskChanged(_))));

    setup.workspace.pull(&folder, id, &[], true).unwrap();
    assert_eq!(setup.read(".env"), "A=1\nB=2\n");
    assert_eq!(setup.read(".env.local"), "L=1\n");
}

#[test]
fn comments_edited_on_disk_survive_a_pull() {
    let mut setup = setup("A=1\n");
    setup.write(".env", "# mine\nA='1'\n");
    let (folder, id) = (setup.folder.clone(), setup.project.id);
    let report = setup.workspace.pull(&folder, id, &[], false).unwrap();
    assert!(report.written.is_empty());
    assert_eq!(setup.read(".env"), "# mine\nA='1'\n");
}

#[test]
fn stale_files_do_not_overwrite_the_vault() {
    let mut setup = setup("A=1\n");
    let (folder, id) = (setup.folder.clone(), setup.project.id);
    // Another session of the same device changes the vault without touching the file.
    let home = setup.machine.dir.path().join("home/vault.db");
    let vault = kryv_vault::LockedVault::open(&home).unwrap();
    let mut vault = vault.unlock(&common::password()).unwrap();
    let file = vault.env_files().list(id).unwrap().remove(0);
    let variable = vault.variables().list(file.id).unwrap().remove(0);
    let mut data = variable.data.clone();
    data.value = "2".into();

    let plan = setup
        .workspace
        .plan_push(&folder, id, &[], false, false)
        .unwrap();
    vault
        .variables()
        .update(variable.id, variable.rev, data)
        .unwrap();
    let result = setup.workspace.push(&plan);
    assert!(matches!(result, Err(Error::ChangedMeanwhile)));

    let keys = vec!["A".to_owned()];
    assert_eq!(setup.state(), FileState::VaultChanged(keys));
    let stale = setup.workspace.plan_push(&folder, id, &[], false, false);
    assert!(matches!(stale, Err(Error::VaultChanged(_))));
    setup.workspace.pull(&folder, id, &[], false).unwrap();
    assert_eq!(setup.read(".env"), "A=2\n");
}

#[test]
fn files_tracked_by_git_are_never_written() {
    let mut setup = setup("A=1\n");
    let (folder, id) = (setup.folder.clone(), setup.project.id);
    setup.write(".env", "A=edited\n");
    git(&folder, &["add", "-f", ".env"]);
    let result = setup.workspace.pull(&folder, id, &[], true);
    assert!(matches!(result, Err(Error::TrackedByGit(file)) if file == ".env"));
    assert_eq!(setup.read(".env"), "A=edited\n");
    let plan = setup
        .workspace
        .plan_push(&folder, id, &[], false, false)
        .unwrap();
    assert!(plan.files[0].tracked);
}

#[test]
fn later_files_override_earlier_ones() {
    let mut setup = setup("A=1\nB=1\n");
    for (file, text) in [(".env.local", "B=2\n"), (".env.production", "B=3\nC=3\n")] {
        setup.write(file, text);
    }
    let folder = setup.machine.folder("shop/api");
    fs::write(folder.join(".env"), "D=4\n").unwrap();
    let root = setup.folder.clone();
    push(&mut setup.workspace, &root, &setup.project);

    assert_eq!(setup.values(&[]), [pair("A", "1"), pair("B", "2")]);
    let named = setup.values(&[".env.production", r".\api\.env"]);
    assert_eq!(named, [pair("B", "3"), pair("C", "3"), pair("D", "4")]);
    let missing = setup
        .workspace
        .variables(setup.project.id, &[".env.nope".to_owned()]);
    assert!(matches!(missing, Err(Error::FileNotInVault(_))));
}

#[test]
fn errors_name_the_file_and_nothing_is_stored() {
    let mut setup = setup("A=1\n");
    setup.write(".env", "A=2\n");
    setup.write(".env.local", "X=1\nfake-secret\n");
    let (folder, id) = (setup.folder.clone(), setup.project.id);
    let Err(error) = setup.workspace.plan_push(&folder, id, &[], false, false) else {
        panic!("an invalid file was accepted");
    };
    assert_eq!(error.to_string(), "cannot use `.env.local`");
    assert!(!format!("{error:?}").contains("fake-secret"));
    assert_eq!(setup.values(&[]), [pair("A", "1")]);
    let missing = ["nothing.env".to_owned()];
    let missing = setup
        .workspace
        .plan_push(&folder, id, &missing, false, false);
    assert!(matches!(missing, Err(Error::FileNotOnDisk(_))));
}
