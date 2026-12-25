#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::fs;

use common::{add, git, push, unlocked};
use kryv_core::{Delivery, Error, Signal, Status};
use secrecy::ExposeSecret;

const REMOTE: &str = "https://github.com/acme/shop.git";

#[test]
fn a_project_is_described_without_its_values() {
    let machine = unlocked();
    let mut workspace = machine.open();
    let folder = machine.repository("shop");
    git(&folder, &["remote", "add", "origin", REMOTE]);
    fs::write(folder.join("pom.xml"), "<a>spring-boot-starter</a>").unwrap();
    fs::write(folder.join(".env"), "HOST=fake-host\n").unwrap();
    fs::write(
        folder.join(".env.example"),
        "# Where it runs\nHOST=\nPORT=\n",
    )
    .unwrap();
    let project = add(&mut workspace, &folder);
    push(&mut workspace, &folder, &project);
    fs::write(folder.join(".env"), "HOST=other-fake\n").unwrap();
    push(&mut workspace, &folder, &project);

    let detail = workspace.detail(project.id).unwrap();
    assert!(!format!("{detail:?}").contains("fake"));
    assert_eq!(detail.stack.unwrap().label, "Spring Boot · Java");
    assert_eq!(detail.signal, Some(Signal::Remote));
    assert_eq!(detail.last_change.unwrap().0, "HOST");
    let variable = &detail.files[0].variables[0];
    assert_eq!(variable.description.as_deref(), Some("Where it runs"));
    let value = workspace.reveal(variable.id).unwrap();
    assert_eq!(value.expose_secret(), "other-fake");
    assert_eq!(
        detail.summary.status,
        Status::Missing(vec!["PORT".to_owned()])
    );

    workspace.set_delivery(project.id, Delivery::Run).unwrap();
    let detail = workspace.detail(project.id).unwrap();
    assert_eq!(detail.summary.project.data.delivery, Delivery::Run);
}

#[test]
fn the_status_names_what_needs_attention() {
    let machine = unlocked();
    let mut workspace = machine.open();
    let folder = machine.repository("shop");
    let project = add(&mut workspace, &folder);
    let mut status = || workspace.summaries().unwrap().remove(0).status;
    assert_eq!(status(), Status::Empty);
    let files = vec![".env".to_owned()];
    fs::write(folder.join(".env"), "A=1\n").unwrap();
    assert_eq!(status(), Status::NotStored(files.clone()));
    push(&mut workspace, &folder, &project);
    let mut status = || workspace.summaries().unwrap().remove(0).status;
    assert_eq!(status(), Status::UpToDate);
    fs::write(folder.join(".env"), "A=2\n").unwrap();
    assert_eq!(status(), Status::Different(files.clone()));
    fs::remove_file(folder.join(".env")).unwrap();
    assert_eq!(status(), Status::NotWritten(files));
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(status(), Status::NoFolder);
    let result = workspace.folder_of(project.id);
    assert!(matches!(result, Err(Error::NoFolder(_))));
}

#[test]
fn a_new_clone_is_suggested_and_loaded_only_as_the_user_saw_it() {
    let machine = unlocked();
    let mut workspace = machine.open();
    let folder = machine.repository("old/shop");
    git(&folder, &["remote", "add", "origin", REMOTE]);
    fs::write(folder.join(".env"), "A=1\n").unwrap();
    let project = add(&mut workspace, &folder);
    push(&mut workspace, &folder, &project);
    let root = machine.folder("work");
    workspace.add_root(&root, 3).unwrap();
    assert!(workspace.suggestions().unwrap().is_empty());

    fs::remove_dir_all(&folder).unwrap();
    assert!(workspace.suggestions().unwrap()[0].folders.is_empty());
    let clone = machine.repository("work/shop");
    git(&clone, &["remote", "add", "origin", REMOTE]);
    let suggestion = workspace.suggestions().unwrap().remove(0);
    assert_eq!(suggestion.files, [".env"]);
    let [(Signal::Remote, found)] = suggestion.folders.as_slice() else {
        panic!("{suggestion:?}");
    };
    assert!(!clone.join(".env").exists(), "written without asking");

    git(
        &clone,
        &["remote", "set-url", "origin", "https://x.example/a"],
    );
    let result = workspace.accept(found, project.id);
    assert!(matches!(result, Err(Error::ChangedMeanwhile)));
    git(&clone, &["remote", "set-url", "origin", REMOTE]);
    let report = workspace.accept(found, project.id).unwrap();
    assert_eq!(report.written.len(), 1);
    assert_eq!(fs::read_to_string(clone.join(".env")).unwrap(), "A=1\n");
    assert!(workspace.suggestions().unwrap().is_empty());

    let folders = workspace.watched_folders().unwrap();
    assert_eq!(folders, [root], "the project is inside the root");
}

#[test]
fn a_review_changes_with_the_files_and_the_vault() {
    let machine = unlocked();
    let mut workspace = machine.open();
    let folder = machine.repository("shop");
    fs::write(folder.join(".env"), "A=1\n").unwrap();
    let project = add(&mut workspace, &folder);
    let mut review = || {
        let plan = workspace.plan_push(&folder, project.id, &[], false, false);
        plan.unwrap().review()
    };
    let first = review();
    assert_eq!(review(), first);
    fs::write(folder.join(".env"), "A=2\n").unwrap();
    assert_ne!(review(), first);
}

#[cfg(windows)]
#[test]
fn values_are_not_exported_into_a_repository_through_a_link() {
    let machine = unlocked();
    let shop = machine.repository("shop");
    fs::write(shop.join(".env"), "KEY=fake-value\n").unwrap();
    let mut workspace = machine.open();
    let project = add(&mut workspace, &shop);
    push(&mut workspace, &shop, &project);
    fs::create_dir(shop.join("out")).unwrap();
    let link = machine.dir.path().join("link");
    // A junction, because creating a symbolic link needs a privilege.
    let made = std::process::Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/J"])
        .args([&link, &shop.join("out")])
        .output()
        .unwrap();
    assert!(made.status.success());
    let result = workspace.export_variables(
        project.id,
        &[],
        kryv_core::Format::Json,
        &link.join("secrets.json"),
    );
    assert!(matches!(result, Err(Error::NotIgnored(_))), "{result:?}");
    assert_eq!(fs::read_dir(shop.join("out")).unwrap().count(), 0);
}
