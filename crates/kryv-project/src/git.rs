//! Read-only git queries that are safe to run inside an untrusted repository.
//!
//! A cloned or downloaded folder controls its own `.git/config`, and several settings there name
//! programs to run. Every call overrides those settings, ignores inherited `GIT_*` variables,
//! refuses network access and passes fixed arguments without a shell. A repository that leads git to
//! a network path is refused before git runs.

use std::env;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::{Error, Result, network};

#[cfg(windows)]
const PROGRAM: &str = "git.exe";
#[cfg(not(windows))]
const PROGRAM: &str = "git";

#[cfg(windows)]
const NO_HOOKS: &str = "core.hooksPath=NUL";
#[cfg(not(windows))]
const NO_HOOKS: &str = "core.hooksPath=/dev/null";

/// Settings from the repository that could start a program, replaced by harmless values.
const OVERRIDES: [&str; 11] = [
    "core.fsmonitor=false",
    NO_HOOKS,
    "core.pager=",
    "core.editor=false",
    "core.sshCommand=false",
    "core.askPass=",
    "credential.helper=",
    "diff.external=",
    "gpg.program=false",
    "protocol.allow=never",
    "safe.bareRepository=explicit",
];

const ENVIRONMENT: [(&str, &str); 7] = [
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_OPTIONAL_LOCKS", "0"),
    // A partial clone would otherwise contact its remote to fetch missing objects.
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_ALLOW_PROTOCOL", "none"),
    ("GIT_NO_REPLACE_OBJECTS", "1"),
    ("LC_ALL", "C"),
];

/// Returns the version of git, such as `2.47.1`.
pub fn version() -> Result<String> {
    // Works in any folder, and asks nothing about this one.
    let output = command_in(&env::temp_dir(), &["--version"].map(OsStr::new))?.output()?;
    first_line(&output.stdout)
        .and_then(|line| Some(line.strip_prefix("git version ")?.to_owned()))
        .ok_or(Error::GitFailed)
}

/// Returns the URL of `origin`, if there is one.
pub fn origin_url(folder: &Path) -> Result<Option<String>> {
    let output = run(
        folder,
        &["config", "--local", "--get", "remote.origin.url"].map(OsStr::new),
    )?;
    match output.code {
        0 => Ok(first_line(&output.stdout)),
        1 => Ok(None),
        _ => Err(Error::GitFailed),
    }
}

/// Returns the hash of the first commit, following the main line of history. There is none in an
/// empty repository, nor in a shallow clone, where the oldest commit present is not the first.
pub fn root_commit(folder: &Path) -> Result<Option<String>> {
    let shallow = run(
        folder,
        &["rev-parse", "--is-shallow-repository"].map(OsStr::new),
    )?;
    match (shallow.code, first_line(&shallow.stdout).as_deref()) {
        (0, Some("false")) => {}
        (0, _) => return Ok(None),
        _ => return Err(Error::GitFailed),
    }
    let output = run(
        folder,
        &[
            "rev-list",
            "--first-parent",
            "--max-parents=0",
            "HEAD",
            "--",
        ]
        .map(OsStr::new),
    )?;
    // Fails when HEAD points to a branch without commits.
    Ok((output.code == 0)
        .then(|| first_line(&output.stdout))
        .flatten())
}

/// Returns the directory shared by all the worktrees of a repository.
pub fn common_dir(folder: &Path) -> Result<PathBuf> {
    let output = run(folder, &["rev-parse", "--git-common-dir"].map(OsStr::new))?;
    match (output.code, first_line(&output.stdout)) {
        (0, Some(path)) => Ok(folder.join(path)),
        _ => Err(Error::GitFailed),
    }
}

/// Returns the directory of the repository that `folder` uses, as an absolute path.
pub fn git_dir(folder: &Path) -> Result<PathBuf> {
    let output = run(folder, &["rev-parse", "--absolute-git-dir"].map(OsStr::new))?;
    match (output.code, first_line(&output.stdout)) {
        (0, Some(path)) => Ok(PathBuf::from(path)),
        _ => Err(Error::GitFailed),
    }
}

/// Returns the `core.worktree` setting of the repository that `folder` uses, if there is one.
pub fn worktree_setting(folder: &Path) -> Result<Option<String>> {
    let output = run(
        folder,
        &["config", "--local", "--get", "core.worktree"].map(OsStr::new),
    )?;
    match output.code {
        0 => Ok(first_line(&output.stdout)),
        1 => Ok(None),
        _ => Err(Error::GitFailed),
    }
}

/// Whether a file, relative to `folder`, is in the index. On Windows its case does not matter,
/// because `.env` and `.ENV` are the same file there.
pub fn is_tracked(folder: &Path, file: &Path) -> Result<bool> {
    // The name must not be read as a pattern.
    let mut pathspec = OsString::from(if cfg!(windows) {
        ":(literal,icase)"
    } else {
        ":(literal)"
    });
    pathspec.push(file);
    let [command, flag, end] = ["ls-files", "--error-unmatch", "--"].map(OsStr::new);
    match run(folder, &[command, flag, end, &pathspec])?.code {
        0 => Ok(true),
        1 => Ok(false),
        _ => Err(Error::GitFailed),
    }
}

/// Whether a file, relative to `folder`, is covered by an ignore rule.
pub fn is_ignored(folder: &Path, file: &Path) -> Result<bool> {
    // This command rejects `--literal-pathspecs`; the prefix stops a leading `:` from being magic.
    let file = Path::new(".").join(file);
    let [command, flag, end] = ["check-ignore", "--quiet", "--"].map(OsStr::new);
    match run(folder, &[command, flag, end, file.as_os_str()])?.code {
        0 => Ok(true),
        1 => Ok(false),
        _ => Err(Error::GitFailed),
    }
}

struct Output {
    code: i32,
    stdout: Vec<u8>,
}

fn run(folder: &Path, arguments: &[&OsStr]) -> Result<Output> {
    let output = command(folder, arguments)?.output()?;
    Ok(Output {
        code: output.status.code().unwrap_or(-1),
        stdout: output.stdout,
    })
}

fn command(folder: &Path, arguments: &[&OsStr]) -> Result<Command> {
    network::check(folder)?;
    command_in(folder, arguments)
}

fn command_in(folder: &Path, arguments: &[&OsStr]) -> Result<Command> {
    let mut command = Command::new(find_git().ok_or(Error::GitMissing)?);
    for (name, _) in env::vars_os() {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(name);
        }
    }
    command
        .envs(ENVIRONMENT)
        .args(["--no-pager", "--no-optional-locks"])
        .args(OVERRIDES.iter().flat_map(|setting| ["-c", setting]))
        .args(arguments)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        // Keeps a graphical caller from flashing a console window.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    }
    Ok(command)
}

/// Looks only in the absolute entries of `PATH`, so a `git.exe` inside the project is never run.
fn find_git() -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(PROGRAM))
        .find(|program| program.is_file())
}

fn first_line(output: &[u8]) -> Option<String> {
    let line = std::str::from_utf8(output).ok()?.lines().next()?;
    (!line.is_empty()).then(|| line.to_owned())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A partial clone makes git contact the remote when an object is missing, and the `ext`
    /// transport turns that into running any command.
    #[test]
    fn missing_objects_are_never_fetched() {
        let dir = tempfile::tempdir().unwrap();
        let mark = dir.path().join("mark");
        let target = mark.display().to_string().replace('\\', "/");
        let plain = |arguments: &[&str]| {
            let mut command = Command::new("git");
            command.args(arguments).current_dir(dir.path());
            command.stdin(Stdio::null()).output().unwrap()
        };
        assert!(plain(&["init", "-q"]).status.success());
        for (key, value) in [
            ("core.repositoryFormatVersion", "1"),
            ("extensions.partialClone", "origin"),
            ("protocol.allow", "always"),
            ("protocol.ext.allow", "always"),
            ("remote.origin.promisor", "true"),
            ("remote.origin.url", &format!("ext::touch {target}")),
        ] {
            assert!(plain(&["config", key, value]).status.success());
        }
        let query = ["cat-file", "-p", "1111111111111111111111111111111111111111"];

        let output = plain(&query);
        assert!(
            mark.exists(),
            "plain git does not fetch, so this test proves nothing: {output:?}"
        );
        std::fs::remove_file(&mark).unwrap();

        assert_ne!(run(dir.path(), &query.map(OsStr::new)).unwrap().code, 0);
        assert!(!mark.exists());
    }
}
