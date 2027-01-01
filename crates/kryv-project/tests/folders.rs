#![allow(clippy::unwrap_used, missing_docs)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kryv_crypto::KdfParams;
use kryv_project::{
    Error, Match, Signal, git, id_file, identify, inspect, inspect_all, read_id, scan, write_id,
};
use kryv_vault::{LockedVault, ProjectData, ProjectId, Vault};
use secrecy::SecretString;
use tempfile::TempDir;

/// Runs git the ordinary way, isolated from the configuration of the machine.
fn plain_git(folder: &Path, arguments: &[&str]) -> std::process::Output {
    let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
    Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(["-c", "init.defaultBranch=main"])
        .args(arguments)
        .env("GIT_CONFIG_GLOBAL", null)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .current_dir(folder)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn git_ok(folder: &Path, arguments: &[&str]) {
    let output = plain_git(folder, arguments);
    assert!(output.status.success(), "git {arguments:?}: {output:?}");
}

fn repository(parent: &Path, name: &str, remote: Option<&str>) -> PathBuf {
    let folder = parent.join(name);
    fs::create_dir(&folder).unwrap();
    git_ok(&folder, &["init", "-q"]);
    for message in [name, "second"] {
        git_ok(&folder, &["commit", "-q", "--allow-empty", "-m", message]);
    }
    if let Some(remote) = remote {
        git_ok(&folder, &["remote", "add", "origin", remote]);
    }
    folder
}

fn vault(dir: &TempDir) -> Vault {
    let password = SecretString::from("not-a-real-password");
    let params = KdfParams::floor().unwrap();
    let path = dir.path().join("test.kryvdb");
    LockedVault::create_with_params(&path, &password, &params)
        .unwrap()
        .0
}

fn data(name: &str, remote: Option<&str>, root_commit: Option<&str>) -> ProjectData {
    ProjectData {
        name: name.into(),
        remote: remote.map(Into::into),
        root_commit: root_commit.map(Into::into),
        notes: None,
        delivery: Default::default(),
    }
}

#[test]
fn the_id_survives_renaming_and_moving() {
    let dir = tempfile::tempdir().unwrap();
    let folder = repository(dir.path(), "before", None);
    let id = ProjectId::generate().unwrap();
    write_id(&folder, id).unwrap();
    assert!(folder.join(".git/kryv-id").is_file());
    let status = plain_git(&folder, &["status", "--porcelain"]);
    assert!(status.stdout.is_empty(), "the id shows up in git status");

    let elsewhere = dir.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let moved = elsewhere.join("after");
    fs::rename(&folder, &moved).unwrap();
    assert_eq!(read_id(&moved).unwrap(), Some(id));
}

#[test]
fn the_id_moves_into_git_once_there_is_a_repository() {
    let dir = tempfile::tempdir().unwrap();
    let id = ProjectId::generate().unwrap();
    write_id(dir.path(), id).unwrap();
    assert!(dir.path().join(".kryv-id").is_file());

    git_ok(dir.path(), &["init", "-q"]);
    assert_eq!(read_id(dir.path()).unwrap(), Some(id));
    write_id(dir.path(), id).unwrap();
    assert!(!dir.path().join(".kryv-id").exists());
    assert_eq!(read_id(dir.path()).unwrap(), Some(id));
}

#[test]
fn a_committed_id_does_not_count() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = vault(&dir);
    let project = vault.projects().create(data("Shop", None, None)).unwrap();
    let folder = repository(dir.path(), "hostile", None);
    fs::write(folder.join(".kryv-id"), project.id.to_string()).unwrap();
    assert_eq!(read_id(&folder).unwrap(), Some(project.id));
    git_ok(&folder, &["add", "-f", ".kryv-id"]);
    assert_eq!(read_id(&folder).unwrap(), None);
    git_ok(&folder, &["commit", "-q", "-m", "x"]);
    assert_eq!(read_id(&folder).unwrap(), None);

    // Linking the folder is still possible, and moves the id out of the way.
    write_id(&folder, project.id).unwrap();
    assert_eq!(read_id(&folder).unwrap(), Some(project.id));
    assert!(!folder.join(".kryv-id").exists());
}

#[test]
fn worktrees_share_the_id_of_their_repository() {
    let dir = tempfile::tempdir().unwrap();
    let main = repository(dir.path(), "main", None);
    git_ok(&main, &["worktree", "add", "-q", "../other", "-b", "other"]);
    let other = dir.path().join("other");
    let id = ProjectId::generate().unwrap();
    write_id(&main, id).unwrap();
    assert_eq!(read_id(&other).unwrap(), Some(id));
    assert_eq!(
        fs::canonicalize(id_file(&other).unwrap()).unwrap(),
        fs::canonicalize(id_file(&main).unwrap()).unwrap()
    );
}

#[test]
fn submodules_keep_their_id_in_the_parent_repository() {
    let dir = tempfile::tempdir().unwrap();
    let library = repository(dir.path(), "library", None);
    let parent = repository(dir.path(), "parent", None);
    let source = library.display().to_string().replace('\\', "/");
    git_ok(
        &parent,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            &source,
            "vendor/library",
        ],
    );
    let submodule = parent.join("vendor/library");
    let id = ProjectId::generate().unwrap();
    write_id(&submodule, id).unwrap();
    assert_eq!(read_id(&submodule).unwrap(), Some(id));
    assert!(parent.join(".git/modules/vendor/library/kryv-id").is_file());
    assert_eq!(read_id(&library).unwrap(), None);
}

#[test]
fn a_git_file_cannot_borrow_the_id_of_another_project() {
    let dir = tempfile::tempdir().unwrap();
    let victim = repository(dir.path(), "victim", None);
    let id = ProjectId::generate().unwrap();
    write_id(&victim, id).unwrap();
    let hostile = dir.path().join("hostile");
    fs::create_dir(&hostile).unwrap();
    for target in ["../victim/.git", &victim.join(".git").display().to_string()] {
        fs::write(hostile.join(".git"), format!("gitdir: {target}\n")).unwrap();
        assert_eq!(read_id(&hostile).unwrap(), None, "{target}");
        assert!(id_file(&hostile).is_err());
        assert!(write_id(&hostile, ProjectId::generate().unwrap()).is_err());
        assert_eq!(read_id(&victim).unwrap(), Some(id));
    }
}

/// The folder brings its own git directory, which names the folder back as a worktree would and
/// takes the rest from the repository of another project.
#[test]
fn a_made_up_worktree_cannot_borrow_the_id_of_another_project() {
    let dir = tempfile::tempdir().unwrap();
    let victim = repository(dir.path(), "victim", None);
    let id = ProjectId::generate().unwrap();
    write_id(&victim, id).unwrap();
    let hostile = dir.path().join("hostile");
    fs::create_dir_all(hostile.join("fake")).unwrap();
    for (file, text) in [
        (".git", "gitdir: ./fake\n"),
        ("fake/HEAD", "ref: refs/heads/main\n"),
        ("fake/commondir", "../../victim/.git\n"),
        ("fake/gitdir", "../.git\n"),
    ] {
        fs::write(hostile.join(file), text).unwrap();
    }
    assert!(
        git::common_dir(&hostile).is_ok(),
        "git does not accept the folder, so this test proves nothing"
    );
    assert_eq!(read_id(&hostile).unwrap(), None);
    assert!(id_file(&hostile).is_err());
    assert!(write_id(&hostile, ProjectId::generate().unwrap()).is_err());
    assert_eq!(read_id(&victim).unwrap(), Some(id));
}

#[cfg(windows)]
#[test]
fn a_link_cannot_borrow_the_id_of_another_project() {
    let dir = tempfile::tempdir().unwrap();
    let victim = repository(dir.path(), "victim", None);
    let id = ProjectId::generate().unwrap();
    write_id(&victim, id).unwrap();
    let hostile = dir.path().join("hostile");
    fs::create_dir(&hostile).unwrap();
    // A junction, because creating a symbolic link needs a privilege.
    let status = Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/J"])
        .args([hostile.join(".git"), victim.join(".git")])
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(read_id(&hostile).unwrap(), None);
    assert!(id_file(&hostile).is_err());
    assert!(write_id(&hostile, ProjectId::generate().unwrap()).is_err());
    assert_eq!(read_id(&victim).unwrap(), Some(id));

    let loose = dir.path().join("loose");
    fs::create_dir(&loose).unwrap();
    let target = victim.join(".git/kryv-id");
    if std::os::windows::fs::symlink_file(target, loose.join(".kryv-id")).is_ok() {
        assert_eq!(read_id(&loose).unwrap(), None);
    }
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_cannot_borrow_the_id_of_another_project() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let victim = repository(dir.path(), "victim", None);
    let id = ProjectId::generate().unwrap();
    write_id(&victim, id).unwrap();
    let hostile = dir.path().join("hostile");
    fs::create_dir(&hostile).unwrap();
    symlink(victim.join(".git"), hostile.join(".git")).unwrap();
    assert_eq!(read_id(&hostile).unwrap(), None);
    assert!(write_id(&hostile, ProjectId::generate().unwrap()).is_err());
    assert_eq!(read_id(&victim).unwrap(), Some(id));

    let loose = dir.path().join("loose");
    fs::create_dir(&loose).unwrap();
    symlink(victim.join(".git/kryv-id"), loose.join(".kryv-id")).unwrap();
    assert_eq!(read_id(&loose).unwrap(), None);
}

#[test]
fn malformed_ids_are_ignored() {
    let dir = tempfile::tempdir().unwrap();
    for content in [
        "",
        "xyz",
        "+0000000000000000000000000000001",
        "00000000000000000000000000000001ff",
        "é0000000000000000000000000000000",
    ] {
        fs::write(dir.path().join(".kryv-id"), content).unwrap();
        assert_eq!(read_id(dir.path()).unwrap(), None, "{content:?}");
    }
    fs::write(dir.path().join(".kryv-id"), vec![b'0'; 100_000]).unwrap();
    assert_eq!(read_id(dir.path()).unwrap(), None);
}

#[test]
fn projects_are_matched_by_id_then_remote_then_first_commit() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = vault(&dir);
    let folder = repository(dir.path(), "a", Some("git@github.com:acme/carrito.git"));
    let signals = inspect(&folder).unwrap();
    assert_eq!(signals.remote.as_deref(), Some("github.com/acme/carrito"));
    let root = signals.root_commit.clone().unwrap();
    assert_eq!(identify(&mut vault, &signals).unwrap(), Match::Unknown);

    let mut projects = vault.projects();
    let first = projects.create(data("first", None, Some(&root))).unwrap();
    let by_commit = identify(&mut vault, &signals).unwrap();
    assert_eq!(
        by_commit,
        Match::Candidate(Signal::RootCommit, first.clone())
    );

    let mut projects = vault.projects();
    let fork = projects.create(data("fork", None, Some(&root))).unwrap();
    let ambiguous = identify(&mut vault, &signals).unwrap();
    let both = vec![first.clone(), fork];
    assert_eq!(ambiguous, Match::Ambiguous(Signal::RootCommit, both));

    let mut projects = vault.projects();
    let remote = signals.remote.as_deref();
    let origin = projects.create(data("origin", remote, None)).unwrap();
    let by_remote = identify(&mut vault, &signals).unwrap();
    assert_eq!(by_remote, Match::Candidate(Signal::Remote, origin));

    write_id(&folder, first.id).unwrap();
    let signals = inspect(&folder).unwrap();
    let known = identify(&mut vault, &signals).unwrap();
    assert_eq!(known, Match::Known(first.clone()));

    vault.projects().delete(first.id, 1).unwrap();
    let after = identify(&mut vault, &signals).unwrap();
    assert!(matches!(after, Match::Candidate(Signal::Remote, _)));
}

#[test]
fn the_first_commit_is_unknown_in_empty_and_shallow_repositories() {
    let dir = tempfile::tempdir().unwrap();
    let full = repository(dir.path(), "full", None);
    assert!(git::root_commit(&full).unwrap().is_some());

    let url = format!("file://{}", full.display().to_string().replace('\\', "/"));
    git_ok(dir.path(), &["clone", "-q", "--depth=1", &url, "shallow"]);
    assert_eq!(git::root_commit(&dir.path().join("shallow")).unwrap(), None);

    let empty = dir.path().join("empty");
    fs::create_dir(&empty).unwrap();
    git_ok(&empty, &["init", "-q"]);
    assert_eq!(git::root_commit(&empty).unwrap(), None);
    assert_eq!(git::origin_url(&empty).unwrap(), None);
}

#[test]
fn scanning_respects_depth_and_skips_nested_projects() {
    let dir = tempfile::tempdir().unwrap();
    for folder in [
        "a/src",
        "group/b/nested",
        "group/sub/c",
        "node_modules/d",
        ".hidden/e",
        "net",
    ] {
        fs::create_dir_all(dir.path().join(folder)).unwrap();
    }
    for file in [
        "a/package.json",
        "a/src/package.json",
        "group/b/Cargo.toml",
        "group/b/nested/Cargo.toml",
        "group/sub/c/pom.xml",
        "node_modules/d/package.json",
        ".hidden/e/package.json",
        "net/App.sln",
    ] {
        fs::write(dir.path().join(file), "").unwrap();
    }
    let found = |depth| -> Vec<String> {
        let found = scan(dir.path(), depth).unwrap().into_iter();
        let relative = found.map(|path| path.strip_prefix(dir.path()).unwrap().to_owned());
        relative
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .collect()
    };
    assert!(found(0).is_empty());
    assert_eq!(found(1), ["a", "net"]);
    assert_eq!(found(2), ["a", "group/b", "net"]);
    assert_eq!(found(3), ["a", "group/b", "group/sub/c", "net"]);
    assert!(scan(&dir.path().join("missing"), 3).is_err());
}

/// A repository whose configuration runs a program wherever git allows it.
fn hostile_repository(dir: &Path) -> (PathBuf, PathBuf) {
    let folder = repository(dir, "hostile", Some("https://github.com/acme/carrito"));
    let traces = dir.join("traces");
    fs::create_dir(&traces).unwrap();
    let trace = |name: &str| {
        let target = traces.join(name).display().to_string().replace('\\', "/");
        format!("echo ran > '{target}'; false")
    };
    fs::create_dir(folder.join("hooks")).unwrap();
    for hook in [
        "post-index-change",
        "post-checkout",
        "reference-transaction",
    ] {
        let script = format!("#!/bin/sh\n{}\n", trace(hook));
        fs::write(folder.join("hooks").join(hook), script).unwrap();
    }
    fs::write(folder.join(".env"), "KEY=fake\n").unwrap();
    fs::write(folder.join(".gitattributes"), "* filter=evil diff=evil\n").unwrap();
    git_ok(&folder, &["add", ".gitattributes"]);
    for (key, value) in [
        ("core.fsmonitor", trace("fsmonitor")),
        ("core.pager", trace("pager")),
        ("pager.config", trace("pager-config")),
        ("pager.rev-list", trace("pager-rev-list")),
        ("core.editor", trace("editor")),
        ("core.sshCommand", trace("ssh")),
        ("core.gitProxy", trace("proxy")),
        ("core.hooksPath", "hooks".into()),
        ("credential.helper", format!("!{}", trace("credential"))),
        ("diff.external", trace("diff")),
        ("diff.evil.textconv", trace("textconv")),
        ("filter.evil.clean", trace("clean")),
        ("filter.evil.smudge", trace("smudge")),
        ("filter.evil.process", trace("process")),
        ("gpg.program", trace("gpg")),
        ("alias.config", format!("!{}", trace("alias-config"))),
        ("alias.rev-list", format!("!{}", trace("alias-rev-list"))),
        ("uploadpack.packObjectsHook", trace("pack-objects")),
        // Extensions only apply to this format version.
        ("core.repositoryFormatVersion", "1".into()),
        ("extensions.partialClone", "origin".into()),
        ("remote.origin.promisor", "true".into()),
        ("remote.origin.uploadpack", trace("uploadpack")),
        ("remote.origin.vcs", "ext".into()),
        ("protocol.allow", "always".into()),
    ] {
        git_ok(&folder, &["config", key, &value]);
    }
    (folder, traces)
}

fn traces(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    entries
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn a_hostile_configuration_runs_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (folder, marks) = hostile_repository(dir.path());
    let _ = plain_git(&folder, &["status"]);
    assert!(
        traces(&marks).iter().any(|name| name == "fsmonitor"),
        "the repository is not hostile, so this test proves nothing"
    );
    for name in traces(&marks) {
        fs::remove_file(marks.join(name)).unwrap();
    }

    let signals = inspect(&folder).unwrap();
    assert_eq!(signals.remote.as_deref(), Some("github.com/acme/carrito"));
    assert!(signals.root_commit.is_some());
    assert!(!git::is_tracked(&folder, Path::new(".env")).unwrap());
    assert!(git::is_tracked(&folder, Path::new(".gitattributes")).unwrap());
    assert!(!git::is_ignored(&folder, Path::new(".env")).unwrap());
    for name in [":(exclude)x", ":!x", "*"] {
        assert!(!git::is_ignored(&folder, Path::new(name)).unwrap());
        assert!(!git::is_tracked(&folder, Path::new(name)).unwrap());
    }
    git::common_dir(&folder).unwrap();
    assert_eq!(traces(&marks), Vec::<String>::new());
}

#[test]
fn many_folders_are_inspected_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let folders: Vec<PathBuf> = (0..12)
        .map(|number| {
            let remote = format!("https://example.com/acme/r{number}");
            repository(dir.path(), &format!("r{number}"), Some(&remote))
        })
        .collect();
    let all = inspect_all(&folders);
    assert_eq!(all.len(), folders.len());
    for (folder, signals) in folders.iter().zip(all) {
        assert_eq!(signals.unwrap(), inspect(folder).unwrap());
    }
    assert!(inspect_all(&[]).is_empty());
}

#[test]
fn a_committed_id_does_not_count_in_a_part_of_a_repository() {
    let dir = tempfile::tempdir().unwrap();
    let folder = repository(dir.path(), "hostile", None);
    let app = folder.join("app");
    fs::create_dir(&app).unwrap();
    let id = ProjectId::generate().unwrap();
    write_id(&app, id).unwrap();
    assert_eq!(read_id(&app).unwrap(), Some(id));
    git_ok(&folder, &["add", "-f", "app/.kryv-id"]);
    assert_eq!(read_id(&app).unwrap(), None);
    // It would be written and then ignored, without saying why.
    assert!(matches!(write_id(&app, id), Err(Error::TrackedId)));
    git_ok(&folder, &["rm", "-q", "--cached", "app/.kryv-id"]);
    write_id(&app, id).unwrap();
    assert_eq!(read_id(&app).unwrap(), Some(id));
}
