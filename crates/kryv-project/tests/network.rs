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
    for (key, base) in [("core.excludesFile", ""), ("diff.orderFile", "sub/")] {
        let (_dir, folder) = repository();
        fs::create_dir(folder.join("sub")).unwrap();
        symlink_file(&link, folder.join(base).join("rules")).unwrap();
        git_ok(&folder, &["config", key, &format!("{base}rules")]);
        assert!(is_refused(&folder), "{key}");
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

/// Each of these leads git to a file with this text, which names the server.
fn hidden_settings() -> String {
    format!("[include]\npath = {}/x\n", SHARE.replace('\\', "/"))
}

#[test]
fn settings_that_git_finds_in_unusual_places_are_checked() {
    let (dir, folder) = repository();
    let hidden = dir.path().join("hidden.inc");
    fs::write(&hidden, hidden_settings()).unwrap();
    let full = hidden.to_str().unwrap().replace('\\', "/");
    let outside_drive = &full[2..];
    fs::write(folder.join("near.inc"), hidden_settings()).unwrap();
    fs::write(folder.join(".git/inc\u{e9}"), hidden_settings()).unwrap();
    let home = std::env::home_dir().unwrap();
    let up = "../".repeat(home.components().count() - 2);
    for path in [
        format!("~/{up}{}", &outside_drive[1..]).into_bytes(),
        format!("%(prefix)/../../../../../..{outside_drive}").into_bytes(),
        // In the current folder of the drive, which is the one where git runs.
        format!("{}near.inc", &full[..2]).into_bytes(),
        // Git reads a byte that is not UTF-8 as the letter that it was in the old encoding.
        b"inc\xe9".to_vec(),
    ] {
        let config = folder.join(".git/config");
        let original = fs::read(&config).unwrap();
        let text = [&original, &b"[include]\npath = "[..], &path, b"\n"].concat();
        fs::write(&config, text).unwrap();
        let name = String::from_utf8_lossy(&path).into_owned();
        assert!(is_not_opened(&folder), "{name}");
        fs::write(&config, original).unwrap();
    }
    assert!(!is_not_opened(&folder));
}

/// Whether git is not started in a folder, whatever the reason.
fn is_not_opened(folder: &Path) -> bool {
    let tracked = git::is_tracked(folder, Path::new(".env"));
    matches!(tracked, Err(Error::NetworkPath | Error::GitFailed))
}

#[test]
fn other_ways_to_write_a_network_path_are_refused() {
    let slashes = SHARE.replace('\\', "/");
    for setting in [
        format!("[extensions]\nrefStorage = files://{slashes}\n"),
        "[core]\nexcludesFile = \\\\??\\\\UNC\\\\kryv-test.invalid\\\\x\n".to_owned(),
    ] {
        let (_dir, folder) = repository();
        append(folder.join(".git/config"), &setting);
        assert!(is_refused(&folder), "{setting}");
    }
}

#[test]
fn everything_that_git_may_take_for_a_repository_is_checked() {
    // Git does not accept the empty `.git`, and looks at the folder itself and then at its parents.
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join(".git")).unwrap();
    fs::write(dir.path().join("HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(dir.path().join("commondir"), SHARE).unwrap();
    assert!(is_refused(dir.path()));

    let (_dir, folder) = repository();
    append(folder.join(".git/config"), &hidden_settings());
    let inside = folder.join("app");
    fs::create_dir_all(inside.join(".git")).unwrap();
    assert!(is_refused(&inside));

    let (_dir, folder) = repository();
    let worktree = folder.join(".git/worktrees/x");
    fs::create_dir_all(&worktree).unwrap();
    fs::write(worktree.join("commondir"), SHARE).unwrap();
    assert!(is_refused(&folder));
}

#[test]
fn settings_that_include_each_other_many_times_end_soon() {
    let (_dir, folder) = repository();
    append(folder.join(".git/config"), "[include]\npath = 0\n");
    for level in 0..9 {
        let include = format!("[include]\npath = {}\n", level + 1);
        fs::write(folder.join(format!(".git/{level}")), include.repeat(8)).unwrap();
    }
    fs::write(folder.join(".git/9"), "").unwrap();
    let start = std::time::Instant::now();
    assert!(inspect(&folder).unwrap().git_unavailable);
    assert!(start.elapsed().as_secs() < 5);
}

#[test]
fn the_parents_of_the_real_folder_are_checked() {
    let (dir, folder) = repository();
    append(folder.join(".git/config"), &hidden_settings());
    fs::create_dir(folder.join("app")).unwrap();
    let link = dir.path().join("link");
    let made = Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .args([&link, &folder.join("app")])
        .output()
        .unwrap();
    assert!(made.status.success());
    assert!(is_not_opened(&link));
}
