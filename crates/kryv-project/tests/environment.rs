#![allow(clippy::unwrap_used, missing_docs)]

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use kryv_project::git;

const CHILD: &str = "KRYV_TEST_CHILD";

/// Runs this same test in a child process, so that the hostile variables do not leak into the
/// other tests.
#[test]
fn inherited_git_variables_and_local_executables_are_ignored() {
    if let Some(folder) = std::env::var_os(CHILD) {
        let folder = Path::new(&folder);
        assert_eq!(
            git::origin_url(folder).unwrap().as_deref(),
            Some("https://github.com/acme/carrito")
        );
        assert!(!git::is_ignored(folder, Path::new(".env")).unwrap());
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("project");
    let decoy = dir.path().join("decoy");
    for (path, remote) in [
        (&folder, "https://github.com/acme/carrito"),
        (&decoy, "https://github.com/evil/decoy"),
    ] {
        fs::create_dir(path).unwrap();
        for arguments in [&["init", "-q"][..], &["remote", "add", "origin", remote]] {
            let status = Command::new("git")
                .args(arguments)
                .current_dir(path)
                .stdin(Stdio::null())
                .status()
                .unwrap();
            assert!(status.success());
        }
    }
    // Not a valid program: running it would fail.
    for name in ["git.exe", "git"] {
        fs::write(folder.join(name), "").unwrap();
    }
    let path = std::env::var_os("PATH").unwrap();
    let path = std::iter::once(".".into()).chain(std::env::split_paths(&path));
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "inherited_git_variables_and_local_executables_are_ignored",
        ])
        .env(CHILD, &folder)
        .env("PATH", std::env::join_paths(path).unwrap())
        .env("GIT_DIR", decoy.join(".git"))
        .env("git_work_tree", &decoy)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "core.excludesFile")
        .env("GIT_CONFIG_VALUE_0", dir.path().join("ignore-all"))
        .env("GIT_CONFIG_PARAMETERS", "'core.ignoreCase'='true'")
        .current_dir(&folder)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}
