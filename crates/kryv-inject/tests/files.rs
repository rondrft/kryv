#![allow(clippy::unwrap_used, missing_docs)]

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use kryv_inject::{
    Error, Guard, digest, discover, guard, is_env_name, read_example, read_file, write_private,
};
use secrecy::{ExposeSecret, SecretString};

fn git(folder: &Path, arguments: &[&str]) {
    let status = Command::new("git")
        .args(["-c", "core.excludesFile="])
        .args(arguments)
        .current_dir(folder)
        .stdin(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn private_names_are_told_apart_from_templates() {
    for name in [".env", ".env.local", ".ENV.production", "api.env"] {
        assert!(is_env_name(name), "{name}");
    }
    for name in [
        ".env.example",
        ".env.sample",
        ".env.local.example",
        ".envrc",
        "env",
        "build.rs",
        "environment",
    ] {
        assert!(!is_env_name(name), "{name}");
    }
}

#[test]
fn files_are_written_and_replaced_whole() {
    let dir = tempfile::tempdir().unwrap();
    let (first, second) = (
        SecretString::from("KEY=a much longer first version\n"),
        SecretString::from("KEY=ñ\n"),
    );
    write_private(dir.path(), "apps/api/.env", &first).unwrap();
    let written = write_private(dir.path(), "apps/api/.env", &second).unwrap();
    assert_eq!(written, digest(&second));
    assert_ne!(written, digest(&first));
    let read = read_file(dir.path(), "apps/api/.env").unwrap().unwrap();
    assert_eq!(read.expose_secret(), second.expose_secret());
    let names = fs::read_dir(dir.path().join("apps/api")).unwrap();
    assert_eq!(names.count(), 1, "a temporary file was left behind");
    assert!(read_file(dir.path(), ".env").unwrap().is_none());
}

#[test]
fn a_failed_write_keeps_the_old_file_and_no_leftovers() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join(".env")).unwrap();
    let text = SecretString::from("KEY=fake\n");
    assert!(write_private(dir.path(), ".env", &text).is_err());
    let names: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
    assert_eq!(names.len(), 1);
}

#[test]
fn paths_cannot_leave_the_project_or_name_other_files() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir(&project).unwrap();
    let text = SecretString::from("KEY=fake\n");
    for file in [
        "",
        "../.env",
        "a/../../.env",
        "/.env",
        "a//.env",
        "./.env",
        r"..\.env",
        r"C:\.env",
        "C:.env",
        ".env:stream",
        ".env.",
        ".env ",
        ".env.a\nb",
        ".git/.env",
        ".GIT/.env",
        "build.rs",
        ".git/hooks/pre-commit",
        ".env/run.cmd",
        ".env.example",
        "nul.env",
        "COM1.env",
        "con/.env",
        "Lpt9/.env",
        "aux .env",
        "com³.env",
        "CONOUT$.env",
    ] {
        let result = write_private(&project, file, &text);
        assert!(matches!(result, Err(Error::InvalidPath(_))), "{file:?}");
        assert!(matches!(
            read_file(&project, file),
            Err(Error::InvalidPath(_))
        ));
        assert!(guard(&project, file).is_err());
    }
    assert_eq!(fs::read_dir(&project).unwrap().count(), 0);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn paths_longer_than_the_old_windows_limit_work() {
    let dir = tempfile::tempdir().unwrap();
    let file = format!("{}/.env", vec!["deep-folder-name".repeat(8); 3].join("/"));
    assert!(dir.path().join(&file).as_os_str().len() > 300);
    let text = SecretString::from("KEY=fake\n");
    write_private(dir.path(), &file, &text).unwrap();
    let read = read_file(dir.path(), &file).unwrap().unwrap();
    assert_eq!(read.expose_secret(), text.expose_secret());
    assert_eq!(discover(dir.path()).unwrap(), [file]);
}

#[test]
fn a_hard_link_is_replaced_and_its_target_kept() {
    let dir = tempfile::tempdir().unwrap();
    let elsewhere = dir.path().join("elsewhere.txt");
    fs::write(&elsewhere, "not a project file").unwrap();
    let project = dir.path().join("project");
    fs::create_dir(&project).unwrap();
    fs::hard_link(&elsewhere, project.join(".env")).unwrap();
    write_private(&project, ".env", &SecretString::from("KEY=fake\n")).unwrap();
    assert_eq!(fs::read_to_string(elsewhere).unwrap(), "not a project file");
}

#[cfg(windows)]
#[test]
fn links_are_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let (project, outside) = (dir.path().join("project"), dir.path().join("outside"));
    fs::create_dir(&project).unwrap();
    fs::create_dir(&outside).unwrap();
    // A junction, because creating a symbolic link needs a privilege.
    let status = Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/J"])
        .args([project.join("link"), outside.clone()])
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    let text = SecretString::from("KEY=fake\n");
    let result = write_private(&project, "link/.env", &text);
    assert!(matches!(result, Err(Error::Link(_))));
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    fs::write(outside.join(".env"), "KEY=fake").unwrap();
    assert!(matches!(
        read_file(&project, "link/.env"),
        Err(Error::Link(_))
    ));
    assert!(discover(&project).unwrap().is_empty());
}

#[test]
fn binary_and_huge_files_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    for content in [vec![0xff, 0xfe, 0x41], vec![b'a'; 1024 * 1024 + 1]] {
        fs::write(dir.path().join(".env"), content).unwrap();
        assert!(matches!(
            read_file(dir.path(), ".env"),
            Err(Error::NotText(_))
        ));
    }
}

#[test]
fn private_files_are_found_in_subfolders() {
    let dir = tempfile::tempdir().unwrap();
    for folder in ["apps/api", "node_modules/x", "other/.git"] {
        fs::create_dir_all(dir.path().join(folder)).unwrap();
    }
    for file in [
        ".env",
        ".env.example",
        ".env.local",
        "apps/api/.env",
        "node_modules/x/.env",
        "other/.env",
    ] {
        fs::write(dir.path().join(file), "").unwrap();
    }
    assert_eq!(
        discover(dir.path()).unwrap(),
        [".env", ".env.local", "apps/api/.env"]
    );
}

#[test]
fn git_ignores_private_files_before_they_are_written() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir(&project).unwrap();
    assert_eq!(guard(&project, ".env").unwrap(), Guard::NoRepository);
    assert!(!project.join(".gitignore").exists());

    git(&project, &["init", "-q"]);
    fs::write(project.join(".gitignore"), "*.log").unwrap();
    assert_eq!(guard(&project, ".env.staging").unwrap(), Guard::Added);
    assert_eq!(guard(&project, ".env.staging").unwrap(), Guard::Ignored);
    assert_eq!(guard(&project, "a/[b]/.env.x").unwrap(), Guard::Added);
    let rules = fs::read_to_string(project.join(".gitignore")).unwrap();
    assert_eq!(rules, "*.log\n/.env.staging\n/a/\\[b\\]/.env.x\n");

    fs::write(project.join(".env.tracked"), "KEY=fake").unwrap();
    git(&project, &["add", "-f", ".env.tracked"]);
    assert_eq!(guard(&project, ".env.tracked").unwrap(), Guard::Tracked);

    fs::write(project.join(".gitignore"), "/nested/.gitignore\n").unwrap();
    fs::create_dir(project.join("nested")).unwrap();
    fs::write(project.join("nested/.gitignore"), "!.env.forced\n").unwrap();
    assert!(matches!(
        guard(&project, "nested/.env.forced"),
        Err(Error::NotIgnored(_))
    ));

    let package = project.join("package");
    fs::create_dir(&package).unwrap();
    assert_eq!(guard(&package, ".env.inner").unwrap(), Guard::Added);
    assert!(package.join(".gitignore").exists());
}

#[test]
fn files_inside_another_repository_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    let nested = dir.path().join("services/api");
    fs::create_dir_all(nested.join("src")).unwrap();
    git(&nested, &["init", "-q"]);
    fs::write(nested.join(".env"), "KEY=fake").unwrap();
    git(&nested, &["add", "-f", ".env"]);
    for file in ["services/api/.env", "services/api/src/.env"] {
        assert!(
            matches!(guard(dir.path(), file), Err(Error::OtherRepository(_))),
            "{file}"
        );
    }
    assert!(!dir.path().join(".gitignore").exists());
    assert_eq!(guard(dir.path(), "services/.env").unwrap(), Guard::Added);
}

#[cfg(windows)]
#[test]
fn a_tracked_file_is_found_whatever_its_case() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    fs::create_dir(dir.path().join("Api")).unwrap();
    for file in [".ENV", "Api/.Env.Local"] {
        fs::write(dir.path().join(file), "KEY=fake").unwrap();
        git(dir.path(), &["add", "-f", file]);
    }
    for file in [".env", "api/.env.local"] {
        assert_eq!(guard(dir.path(), file).unwrap(), Guard::Tracked, "{file}");
    }
    assert_eq!(guard(dir.path(), ".env.other").unwrap(), Guard::Added);
}

/// The same with the links that everybody can create outside Windows.
#[cfg(unix)]
#[test]
fn symbolic_links_are_not_followed() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let (project, outside) = (dir.path().join("project"), dir.path().join("outside"));
    fs::create_dir(&project).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join(".env"), "KEY=outside\n").unwrap();
    symlink(&outside, project.join("folder")).unwrap();
    symlink(outside.join(".env"), project.join(".env.link")).unwrap();
    assert!(discover(&project).unwrap().is_empty());
    let text = SecretString::from("KEY=fake\n");
    assert!(write_private(&project, "folder/.env", &text).is_err());
    // Writing replaces a link, and never what it names.
    let _ = write_private(&project, ".env.link", &text);
    let kept = fs::read_to_string(outside.join(".env")).unwrap();
    assert_eq!(kept, "KEY=outside\n");

    write_private(&project, ".env", &text).unwrap();
    let mode = fs::metadata(project.join(".env"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn copies_left_by_an_interrupted_write_are_not_project_files() {
    let dir = tempfile::tempdir().unwrap();
    for name in [".env", ".env.kryv-0123456789abcdef", ".env.kryv-staging"] {
        fs::write(dir.path().join(name), "KEY=fake").unwrap();
    }
    assert_eq!(discover(dir.path()).unwrap(), [".env", ".env.kryv-staging"]);
}

#[test]
fn examples_are_read_from_the_same_folder() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("api")).unwrap();
    fs::write(dir.path().join(".env.example"), "not valid").unwrap();
    fs::write(dir.path().join("api/.env.sample"), "# Port\nPORT=1").unwrap();
    assert!(read_example(dir.path(), ".env").is_none());
    let example = read_example(dir.path(), "api/.env.local").unwrap();
    assert!(example.get("PORT").is_some());
}

#[cfg(windows)]
#[test]
fn short_names_do_not_hide_what_a_path_is() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path();
    fs::create_dir(project.join(".git")).unwrap();
    fs::write(project.join("production-values.env"), "KEY=fake\n").unwrap();
    for (file, short) in [(".git", "GIT~1"), ("production-values.env", "PRODUC~1.ENV")] {
        let mut fsutil = Command::new("fsutil");
        fsutil.args(["file", "setshortname"]);
        fsutil.arg(project.join(file)).arg(short);
        // Needs an administrator and a volume that has short names.
        if !fsutil.output().is_ok_and(|output| output.status.success()) {
            return;
        }
        assert!(project.join(short).exists());
    }
    let text = SecretString::from("KEY=new\n");
    for file in ["GIT~1/x.env", "git~1/x.env", "PRODUC~1.ENV"] {
        let result = write_private(project, file, &text);
        assert!(matches!(result, Err(Error::InvalidPath(_))), "{file}");
    }
    assert_eq!(fs::read_dir(project.join(".git")).unwrap().count(), 0);

    // An ordinary name with the same character.
    fs::write(project.join("copy~1.env"), "KEY=old\n").unwrap();
    write_private(project, "copy~1.env", &text).unwrap();
    write_private(project, "new~1.env", &text).unwrap();
}
