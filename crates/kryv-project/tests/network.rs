//! Repositories that lead git to a server. The server does not exist, and the check has to refuse
//! them without looking for it.
#![cfg(windows)]
#![allow(clippy::unwrap_used, missing_docs)]

use std::fs;
use std::os::windows::fs::{symlink_dir, symlink_file};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kryv_project::{Error, git, id_file, inspect, is_project, stack};
use tempfile::TempDir;

const SHARE: &str = r"\\kryv-test.invalid\share";

fn git_ok(folder: &Path, arguments: &[&str]) {
    let status = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(arguments)
        .current_dir(folder)
        .stdin(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
}

fn repository() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("shop");
    fs::create_dir(&folder).unwrap();
    git_ok(&folder, &["init", "-q"]);
    git_ok(&folder, &["commit", "-q", "--allow-empty", "-m", "x"]);
    (dir, folder)
}

fn is_refused(folder: &Path) -> bool {
    let direct = matches!(
        git::is_tracked(folder, Path::new(".env")),
        Err(Error::NetworkPath)
    );
    assert_eq!(inspect(folder).unwrap().git_unavailable, direct);
    direct
}

fn append(file: PathBuf, text: &str) {
    let mut content = fs::read_to_string(&file).unwrap_or_default();
    content.push_str(text);
    fs::write(file, content).unwrap();
}

#[test]
fn settings_that_name_a_server_are_refused() {
    let escaped = SHARE.replace('\\', r"\\");
    let slashes = SHARE.replace('\\', "/");
    for setting in [
        format!("[include]\n\tpath = {escaped}\\\\x\n"),
        format!("[INCLUDE] PATH={slashes}/x\n"),
        format!("[include]\npath = \"/\"/{}\n", &slashes[2..]),
        format!("[include]\npath = /\\\n{}\n", &slashes[1..]),
        format!("[include]\npath = \":(optional){slashes}/x\"\n"),
        format!("[includeIf \"onbranch:none\"]\npath = {slashes}/x\n"),
        format!("[core]\nworktree = {slashes}\n"),
        format!("[core]\nexcludesFile = {slashes}/x\n"),
        format!("[core]\nattributesFile = {slashes}/x\n"),
        format!("[anything]\nnew = {slashes}/x\n"),
        "[include]\npath = //?/UNC/kryv-test.invalid/x\n".to_owned(),
        "[include]\npath = \\\\\\\\.\\\\pipe\\\\x\n".to_owned(),
    ] {
        let (_dir, folder) = repository();
        append(folder.join(".git/config"), &setting);
        assert!(is_refused(&folder), "{setting}");
        // Git looks for the repository in the parents too.
        let inside = folder.join("api");
        fs::create_dir(&inside).unwrap();
        assert!(matches!(
            git::is_ignored(&inside, Path::new(".env")),
            Err(Error::NetworkPath)
        ));
    }
}

#[test]
fn files_that_the_settings_include_are_checked_too() {
    let (_dir, folder) = repository();
    append(
        folder.join(".git/config"),
        "[include]\npath = ../team.inc\n",
    );
    fs::write(folder.join("team.inc"), "[include]\n\tpath = more.inc\n").unwrap();
    assert!(!is_refused(&folder));
    let include = format!("[include]\npath = {}\n", SHARE.replace('\\', "/"));
    fs::write(folder.join("more.inc"), &include).unwrap();
    assert!(is_refused(&folder));

    let (_dir, folder) = repository();
    git_ok(&folder, &["config", "extensions.worktreeConfig", "true"]);
    fs::write(folder.join(".git/config.worktree"), &include).unwrap();
    assert!(is_refused(&folder));

    // One that includes itself ends too, and git refuses it.
    let (_dir, folder) = repository();
    append(folder.join(".git/config"), "[include]\npath = config\n");
    assert!(inspect(&folder).unwrap().git_unavailable);
}

#[test]
fn other_files_that_name_a_server_are_refused() {
    for (file, text) in [
        ("commondir", format!("{SHARE}\n")),
        ("gitdir", format!("{SHARE}\\.git\n")),
        ("objects/info/alternates", format!("# x\n{SHARE}\n")),
        (
            "objects/info/alternates",
            "\"\\057/kryv-test.invalid/x\"\n".to_owned(),
        ),
    ] {
        let (_dir, folder) = repository();
        append(folder.join(".git").join(file), &text);
        assert!(is_refused(&folder), "{file}: {text}");
    }

    let (dir, folder) = repository();
    let other = dir.path().join("other/info");
    fs::create_dir_all(&other).unwrap();
    append(
        folder.join(".git/objects/info/alternates"),
        "../../../other\n",
    );
    assert!(!is_refused(&folder));
    fs::write(other.join("alternates"), SHARE).unwrap();
    assert!(is_refused(&folder));

    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(".git"), format!("gitdir: {SHARE}\\x\n")).unwrap();
    assert!(is_refused(dir.path()));
    assert!(matches!(id_file(dir.path()), Err(Error::NetworkPath)));
}

#[test]
fn links_to_a_server_are_not_followed() {
    let link = format!("{SHARE}\\x");
    let probe = tempfile::tempdir().unwrap();
    if symlink_file(&link, probe.path().join("probe")).is_err() {
        // Windows only lets administrators and developers create links.
        return;
    }
    for name in ["config", "info/exclude", "refs/heads/x", "objects/ab/cd"] {
        let (_dir, folder) = repository();
        let file = folder.join(".git").join(name);
        let _ = fs::remove_file(&file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        symlink_file(&link, file).unwrap();
        assert!(is_refused(&folder), "{name}");
    }
    let (_dir, folder) = repository();
    fs::remove_dir_all(folder.join(".git/refs")).unwrap();
    symlink_dir(&link, folder.join(".git/refs")).unwrap();
    assert!(is_refused(&folder));

    // Files of the project that are looked at without asking.
    let dir = tempfile::tempdir().unwrap();
    for name in ["package.json", "Cargo.toml", "manage.py"] {
        symlink_file(&link, dir.path().join(name)).unwrap();
    }
    assert!(is_project(dir.path()));
    assert_eq!(stack(dir.path()), None);
}

#[test]
fn ordinary_repositories_are_not_refused() {
    let (dir, folder) = repository();
    // The address of a repository is not opened by any of the queries.
    git_ok(&folder, &["remote", "add", "origin", SHARE]);
    let home = "[include]\npath = ~/kryv-test-missing\n[alias]\nx = !echo hi\n";
    append(folder.join(".git/config"), home);
    let long = format!(r"\\?\{}", dir.path().join("missing").display());
    git_ok(&folder, &["config", "core.excludesFile", &long]);
    assert!(!is_refused(&folder));

    let tree = dir.path().join("tree");
    let tree = tree.to_str().unwrap();
    git_ok(&folder, &["worktree", "add", "-q", tree]);
    assert!(!is_refused(Path::new(tree)));
    id_file(Path::new(tree)).unwrap();
}
