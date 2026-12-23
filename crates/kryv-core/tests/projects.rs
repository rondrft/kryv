#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::fs;

use common::{add, git, unlocked};
use kryv_core::{Error, Match, Signal};

const REMOTE: &str = "https://github.com/acme/shop.git";

#[test]
fn a_matching_remote_is_a_suggestion_and_never_a_link() {
    let machine = unlocked();
    let mut workspace = machine.open();
    let original = machine.repository("shop");
    git(&original, &["remote", "add", "origin", REMOTE]);
    let project = add(&mut workspace, &original);
    let found = workspace.detect(&original).unwrap();
    let result = workspace.add_project(&found, None);
    assert!(matches!(result, Err(Error::AlreadyLinked(_, name)) if name == "shop"));

    let other = machine.repository("untrusted");
    git(&other, &["remote", "add", "origin", REMOTE]);
    let Err(Error::NotLinked(folder, candidates)) = workspace.project_at(&other) else {
        panic!("the folder was linked by its remote");
    };
    assert_eq!(folder, other);
    assert_eq!(candidates.signal, Some(Signal::Remote));
    assert_eq!(candidates.names, ["shop"]);

    let found = workspace.detect(&other).unwrap();
    assert_eq!(
        found.matched,
        Match::Candidate(Signal::Remote, project.clone())
    );
    let result = workspace.add_project(&found, None);
    assert!(matches!(result, Err(Error::LooksKnown(..))));
    workspace.link_project(&found, project.id).unwrap();
    assert_eq!(workspace.project_at(&other).unwrap().1.id, project.id);
    let result = workspace.project_at(&original);
    assert!(matches!(result, Err(Error::CopiedFolder(..))));
}

#[test]
fn subfolders_belong_to_the_project_and_loose_folders_to_none() {
    let machine = unlocked();
    let mut workspace = machine.open();
    let folder = machine.repository("shop");
    let project = add(&mut workspace, &folder);
    let inner = machine.folder("shop/src/main");
    assert_eq!(workspace.project_at(&inner).unwrap(), (folder, project));
    let loose = machine.folder("loose");
    let result = workspace.project_at(&loose);
    assert!(matches!(result, Err(Error::NotAProject(_))), "{result:?}");
}

#[test]
fn repositories_inside_a_linked_folder_are_not_part_of_it() {
    let machine = unlocked();
    let mut workspace = machine.open();
    let outer = machine.folder("outer");
    add(&mut workspace, &outer);
    let clone = machine.repository("outer/clone");
    let inner = machine.folder("outer/clone/src");
    let result = workspace.project_at(&inner);
    assert!(matches!(result, Err(Error::NotLinked(folder, _)) if folder == clone));
    workspace.project_at(&outer).unwrap();
}

#[test]
fn moved_folders_are_followed_and_copies_are_reported() {
    let machine = unlocked();
    let mut workspace = machine.open();
    let folder = machine.folder("shop");
    let project = add(&mut workspace, &folder);
    let moved = machine.folder("elsewhere").join("renamed");
    fs::rename(&folder, &moved).unwrap();
    workspace.project_at(&moved).unwrap();
    let listed = workspace.list_projects().unwrap();
    assert_eq!(listed[0].1.as_ref(), Some(&moved));

    let copy = machine.folder("copy");
    fs::copy(moved.join(".kryv-id"), copy.join(".kryv-id")).unwrap();
    let result = workspace.project_at(&copy);
    assert!(matches!(result, Err(Error::CopiedFolder(..))));
    workspace.project_at(&moved).unwrap();

    let found = workspace.detect(&copy).unwrap();
    let result = workspace.add_project(&found, None);
    assert!(matches!(result, Err(Error::CopiedFolder(..))));
    let second = workspace.create_project(&found, Some("second")).unwrap();
    assert_ne!(second.id, project.id);
    assert_eq!(workspace.project_at(&copy).unwrap().1, second);
}

#[test]
fn worktrees_are_one_project() {
    let machine = unlocked();
    let mut workspace = machine.open();
    let folder = machine.repository("shop");
    git(&folder, &["commit", "-q", "--allow-empty", "-m", "first"]);
    let project = add(&mut workspace, &folder);
    git(&folder, &["worktree", "add", "-q", "../tree", "-b", "tree"]);
    let tree = machine.dir.path().join("tree");
    let (root, found) = workspace.project_at(&tree).unwrap();
    assert_eq!((root, found.id), (tree, project.id));
    workspace.project_at(&folder).unwrap();
}

#[test]
fn new_remotes_and_commits_are_learned() {
    let machine = unlocked();
    let mut workspace = machine.open();
    let folder = machine.repository("shop");
    let project = add(&mut workspace, &folder);
    assert_eq!(project.data.remote, None);
    git(&folder, &["remote", "add", "origin", REMOTE]);
    git(&folder, &["commit", "-q", "--allow-empty", "-m", "first"]);
    let project = workspace.refresh_project(&folder, project).unwrap();
    assert_eq!(project.data.remote.as_deref(), Some("github.com/acme/shop"));
    assert!(project.data.root_commit.is_some());
    let again = workspace.refresh_project(&folder, project.clone()).unwrap();
    assert_eq!(again.rev, project.rev);
}

#[test]
fn projects_are_found_by_name_or_id() {
    let machine = unlocked();
    let mut workspace = machine.open();
    let project = add(&mut workspace, &machine.folder("a/Shop"));
    assert_eq!(workspace.find_project("shop").unwrap(), project);
    let id = project.id.to_string();
    assert_eq!(workspace.find_project(&id[..8]).unwrap(), project);
    let missing = workspace.find_project("other");
    assert!(matches!(missing, Err(Error::ProjectNotFound(_))));
    add(&mut workspace, &machine.folder("b/shop"));
    let several = workspace.find_project("SHOP");
    assert!(matches!(several, Err(Error::AmbiguousProject(_, ids)) if ids.len() == 2));
}

#[test]
fn removed_projects_can_be_restored() {
    let machine = unlocked();
    let mut workspace = machine.open();
    let folder = machine.repository("shop");
    fs::write(folder.join(".env"), "KEY=fake\n").unwrap();
    let project = add(&mut workspace, &folder);
    common::push(&mut workspace, &folder, &project);

    workspace.remove_project(&project).unwrap();
    assert!(workspace.list_projects().unwrap().is_empty());
    assert_eq!(workspace.list_deleted_projects().unwrap().len(), 1);
    let result = workspace.project_at(&folder);
    assert!(matches!(result, Err(Error::NotLinked(..))));

    let (restored, unsure) = workspace.restore_project("shop").unwrap();
    assert!(unsure.is_empty());
    assert_eq!(restored.id, project.id);
    assert_eq!(workspace.project_at(&folder).unwrap().1, restored);
    assert_eq!(workspace.variables(project.id, &[]).unwrap().len(), 1);
}

#[test]
fn watched_folders_are_searched_again() {
    let machine = unlocked();
    let mut workspace = machine.open();
    let root = machine.folder("work");
    workspace.add_root(&root, 2).unwrap();
    let shop = machine.repository("work/shop");
    let project = add(&mut workspace, &shop);
    machine.repository("work/group/other");
    machine.repository("work/group/deep/hidden");

    let moved = root.join("renamed");
    fs::rename(&shop, &moved).unwrap();
    let found = workspace.scan_roots().unwrap();
    let folders: Vec<_> = found.iter().map(|found| found.folder.clone()).collect();
    assert_eq!(folders, [root.join("group").join("other"), moved.clone()]);
    assert_eq!(found[0].matched, Match::Unknown);
    assert_eq!(found[1].matched, Match::Known(project));
    assert_eq!(workspace.list_projects().unwrap()[0].1, Some(moved));

    fs::remove_dir_all(&root).unwrap();
    assert!(workspace.scan_roots().unwrap().is_empty());
}
