#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use common::{Machine, add, push, unlocked};
use kryv_core::{Edit, EditKind, Error, FileState, Project, VariableDetail, VaultError, Workspace};
use kryv_inject::parse;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use secrecy::{ExposeSecret, SecretString};

struct Setup {
    workspace: Workspace,
    folder: PathBuf,
    project: Project,
    /// Last, because Windows does not delete the folder of an open vault.
    _machine: Machine,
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
        workspace,
        folder,
        project,
        _machine: machine,
    }
}

impl Setup {
    fn variables(&mut self) -> Vec<VariableDetail> {
        let detail = self.workspace.detail(self.project.id).unwrap();
        detail.files.into_iter().next().unwrap().variables
    }

    fn variable(&mut self, key: &str) -> VariableDetail {
        let mut variables = self.variables().into_iter();
        variables.find(|variable| variable.key == key).unwrap()
    }

    fn value(&mut self, key: &str) -> String {
        let id = self.variable(key).id;
        self.workspace
            .reveal(id)
            .unwrap()
            .expose_secret()
            .to_owned()
    }

    fn add(&mut self, key: &str, value: &str, description: &str) -> Result<Edit, Error> {
        let detail = self.workspace.detail(self.project.id).unwrap();
        let file = detail.files[0].id;
        self.workspace
            .add_variable(file, key, &value.into(), description)
    }

    fn set(&mut self, key: &str, value: &str) -> Edit {
        let VariableDetail { id, rev, .. } = self.variable(key);
        let edit = self
            .workspace
            .edit_variable(id, rev, Some(&value.into()), None);
        edit.unwrap().unwrap()
    }

    fn describe(&mut self, key: &str, description: &str) -> Option<Edit> {
        let VariableDetail { id, rev, .. } = self.variable(key);
        let edit = self
            .workspace
            .edit_variable(id, rev, None, Some(description));
        edit.unwrap()
    }

    fn delete(&mut self, key: &str) -> Edit {
        let VariableDetail { id, rev, .. } = self.variable(key);
        self.workspace.delete_variable(id, rev).unwrap()
    }

    /// The file as a pull writes it.
    fn written(&mut self) -> String {
        let id = self.project.id;
        self.workspace.pull(&self.folder, id, &[], false).unwrap();
        fs::read_to_string(self.folder.join(".env")).unwrap()
    }
}

#[test]
fn edits_reach_the_file_with_a_pull_and_change_nothing_else() {
    let env = "# Shop\n\nexport HOST='old' # where\nPORT=1\nTOKEN=fake\n";
    let mut setup = setup(env);
    setup.set("HOST", "it's\nnew");
    setup.delete("PORT");
    setup
        .add("NOTE", "has \"quotes\" # and more", "What it is")
        .unwrap();
    assert_eq!(fs::read_to_string(setup.folder.join(".env")).unwrap(), env);
    let states = setup
        .workspace
        .status(&setup.folder, setup.project.id)
        .unwrap();
    let keys = ["HOST", "NOTE", "PORT"].map(str::to_owned).to_vec();
    assert_eq!(states[0].1, FileState::VaultChanged(keys));

    let expected = "# Shop\n\nexport HOST='it's\nnew' # where\nTOKEN=fake\n\
        # What it is\nNOTE='has \"quotes\" # and more'\n"
        .replace("'it's\nnew'", "\"it's\\nnew\"");
    assert_eq!(setup.written(), expected);
}

#[test]
fn every_edit_is_a_revision_and_can_be_undone() {
    let mut setup = setup("A=fake-1\nB=2\n");
    let before = setup.variable("A");
    let edit = setup.set("A", "fake-2");
    assert!(!format!("{edit:?}").contains("fake"));
    assert_eq!(edit.key, "A");
    assert_eq!(setup.variable("A").rev, before.rev + 1);
    setup.workspace.undo(&edit).unwrap();
    assert_eq!(setup.value("A"), "fake-1");
    assert_eq!(setup.variable("A").rev, before.rev + 2);
    let again = setup.workspace.undo(&edit).unwrap_err();
    assert!(matches!(again, Error::Vault(VaultError::Conflict { .. })));

    let edit = setup.describe("A", "  The\nfirst ").unwrap();
    assert_eq!(
        setup.variable("A").description.as_deref(),
        Some("The first")
    );
    assert!(setup.describe("A", "The first").is_none());
    setup.workspace.undo(&edit).unwrap();
    assert_eq!(setup.variable("A").description, None);
    setup.describe("A", "The first").unwrap();
    setup.describe("A", "").unwrap();
    assert_eq!(setup.variable("A").description, None);
    assert_eq!(setup.value("A"), "fake-1");

    let edit = setup.delete("B");
    assert!(matches!(edit.kind, EditKind::Deleted(_)));
    assert_eq!(setup.variables().len(), 1);
    setup.workspace.undo(&edit).unwrap();
    assert_eq!(setup.value("B"), "2");

    let edit = setup.add("C", "3", "").unwrap();
    setup.workspace.undo(&edit).unwrap();
    assert_eq!(setup.variables().len(), 2);
}

#[test]
fn an_edit_of_something_that_changed_is_refused() {
    let mut setup = setup("A=1\n");
    let old = setup.variable("A");
    let first = setup.set("A", "2");
    let edit = setup
        .workspace
        .edit_variable(old.id, old.rev, Some(&"3".into()), None);
    assert!(matches!(edit, Err(Error::ChangedMeanwhile)));
    let same = setup
        .workspace
        .edit_variable(old.id, old.rev, Some(&"2".into()), None);
    assert!(matches!(same, Err(Error::ChangedMeanwhile)));
    let deleted = setup.workspace.delete_variable(old.id, old.rev);
    assert!(matches!(
        deleted,
        Err(Error::Vault(VaultError::Conflict { .. }))
    ));

    setup.set("A", "3");
    assert!(setup.workspace.undo(&first).is_err());
    assert_eq!(setup.value("A"), "3");

    let deleted = setup.delete("A");
    setup.add("A", "4", "").unwrap();
    let undone = setup.workspace.undo(&deleted);
    assert!(matches!(undone, Err(Error::DuplicateVariable(_))));
    assert_eq!(setup.variables().len(), 1);
    assert_eq!(setup.value("A"), "4");
}

#[test]
fn bad_names_and_values_are_refused_and_nothing_is_stored() {
    let mut setup = setup("A=1\n");
    let duplicate = setup.add("A", "2", "").unwrap_err();
    assert!(matches!(duplicate, Error::DuplicateVariable(key) if key == "A"));
    for key in ["", " B", "B C", "B=", "#B", "B\nC=1", "É", "B\0"] {
        assert!(setup.add(key, "2", "").is_err(), "{key:?}");
    }
    let error = setup.add("B", "fake\0value", "").unwrap_err();
    assert!(!format!("{error:?} {error}").contains("fake"));
    let VariableDetail { id, rev, .. } = setup.variable("A");
    let nul = SecretString::from("a\0b");
    assert!(
        setup
            .workspace
            .edit_variable(id, rev, Some(&nul), None)
            .is_err()
    );
    assert_eq!(setup.variables().len(), 1);
    assert_eq!(setup.variable("A").rev, rev);
    assert_eq!(setup.value("A"), "1");
}

#[derive(Debug, Clone)]
enum Step {
    Set(String, String, String),
    Delete(String),
    Undo,
}

fn step() -> impl Strategy<Value = Step> {
    let key = "[AB_][.-]?";
    let value = prop_oneof![
        "[^\0]{0,12}",
        "['\"`\\\\$#\r\n\t a=]{0,8}",
        Just("-----BEGIN FAKE-----\nline\n-----END FAKE-----\n".to_owned()),
    ];
    prop_oneof![
        4 => (key, value, "[^\0]{0,8}").prop_map(|(key, value, text)| Step::Set(key, value, text)),
        1 => key.prop_map(Step::Delete),
        1 => Just(Step::Undo),
    ]
}

#[test]
fn whatever_is_edited_is_read_back_from_the_file() {
    let mut setup = setup("# top\nA='x' # note\n\nexport B=\"y\"\n");
    let mut runner = TestRunner::new(Config::with_cases(48));
    // One vault for every case, because creating one takes a password derivation.
    let setup = std::cell::RefCell::new(&mut setup);
    runner
        .run(&prop::collection::vec(step(), 1..8), |steps| {
            let setup = &mut **setup.borrow_mut();
            let mut expected = BTreeMap::new();
            for variable in setup.variables() {
                let value = setup.value(&variable.key);
                expected.insert(variable.key, value);
            }
            let mut last: Option<(Edit, BTreeMap<String, String>)> = None;
            for step in steps {
                let before = expected.clone();
                let edit = match step {
                    Step::Set(key, value, text) => {
                        let is_known = expected.contains_key(&key);
                        if is_known && expected[&key] == value {
                            continue;
                        }
                        let edit = if is_known {
                            setup.set(&key, &value)
                        } else {
                            setup.add(&key, &value, &text).unwrap()
                        };
                        expected.insert(key, value);
                        edit
                    }
                    Step::Delete(key) => {
                        if expected.remove(&key).is_none() {
                            continue;
                        }
                        setup.delete(&key)
                    }
                    Step::Undo => {
                        if let Some((edit, before)) = last.take() {
                            setup.workspace.undo(&edit).unwrap();
                            expected = before;
                        }
                        continue;
                    }
                };
                last = Some((edit, before));
            }
            let text = setup.written();
            prop_assert!(text.starts_with("# top\n"));
            let document = parse(&text).unwrap();
            prop_assert!(document.duplicates().is_empty());
            let read = document.entries().map(|entry| {
                let value = entry.value().expose_secret();
                (entry.key().to_owned(), value.to_owned())
            });
            prop_assert_eq!(read.collect::<BTreeMap<_, _>>(), expected);
            Ok(())
        })
        .unwrap();
}
