//! Read-only git queries that are safe to run inside an untrusted repository.
//!
//! A cloned or downloaded folder controls its own `.git/config`, and several settings there name
//! programs to run. Every call overrides those settings, ignores inherited `GIT_*` variables,
//! refuses network access and passes fixed arguments without a shell. A repository that leads git to
//! a network path is refused before git runs.

use std::collections::HashMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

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

/// Mode of the entries that are other repositories.
const SUBMODULE: &str = "160000";

/// Characters of the name of a commit that are shown.
const SHORT_NAME: usize = 10;

/// Largest version of a file that is read. Secrets are in text files, which are smaller.
const MAX_BLOB: u64 = 5 * 1024 * 1024;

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

/// Whether a file, relative to `folder`, is in the index. On Windows and macOS its case does not
/// matter, because `.env` and `.ENV` are the same file there.
pub fn is_tracked(folder: &Path, file: &Path) -> Result<bool> {
    // The name must not be read as a pattern.
    let mut pathspec = OsString::from(if cfg!(any(windows, target_os = "macos")) {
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

/// A version of a file in a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blob {
    /// Name of the object.
    pub id: String,
    /// Path of the file from the root of the repository.
    pub path: String,
    /// Whether it is the version in the index. The others are in the history.
    pub is_tracked: bool,
}

/// Lists the versions of files that the index and the history of every branch have, from new to
/// old. A version that is in several places is there several times. The largest ones are left out.
///
/// Also says whether something is missing: a shallow or partial clone lacks part of the history,
/// and it is never downloaded.
pub fn blobs(folder: &Path) -> Result<(Vec<Blob>, bool)> {
    let tracked = ["ls-files", "--stage", "--full-name", "-z", "--", ":/"].map(OsStr::new);
    let tracked = run(folder, &tracked)?;
    let limit = format!("--filter=blob:limit={MAX_BLOB}");
    let history = [
        "rev-list",
        "--objects",
        "--all",
        "--missing=print",
        &limit,
        "--",
    ];
    let history = run(folder, &history.map(OsStr::new))?;
    if tracked.code != 0 || history.code != 0 {
        return Err(Error::GitFailed);
    }
    let shallow = run(
        folder,
        &["rev-parse", "--is-shallow-repository"].map(OsStr::new),
    )?;
    let mut is_incomplete = shallow.stdout.starts_with(b"true");
    let mut blobs = Vec::new();
    for entry in tracked.stdout.split(|byte| *byte == 0) {
        let entry = String::from_utf8_lossy(entry);
        // Mode, name and stage, and after a tab the path.
        if let Some((data, path)) = entry.split_once('\t')
            && let Some(id) = data.split(' ').nth(1)
            && !data.starts_with(SUBMODULE)
        {
            blobs.push(Blob {
                id: id.to_owned(),
                path: path.to_owned(),
                is_tracked: true,
            });
        }
    }
    for line in history.stdout.split(|byte| *byte == b'\n') {
        // The name of an object that is not there.
        if line.starts_with(b"?") {
            is_incomplete = true;
            continue;
        }
        let line = String::from_utf8_lossy(line);
        // Commits have no path. Folders do, and are skipped when their contents are read.
        if let Some((id, path)) = line.split_once(' ')
            && !path.is_empty()
        {
            blobs.push(Blob {
                id: id.to_owned(),
                path: path.to_owned(),
                is_tracked: false,
            });
        }
    }
    Ok((blobs, is_incomplete))
}

/// Reads versions of files one by one. Names of anything else, or that are not there, are skipped.
pub fn read_blobs(folder: &Path, ids: &[&str], mut each: impl FnMut(&str, &[u8])) -> Result<()> {
    // Asks for the kinds and sizes first, so that nothing large is ever read.
    let mut wanted = Vec::new();
    let check = "--batch-check=%(objectname) %(objecttype) %(objectsize)";
    batch(folder, check, ids, |output| {
        for line in output.lines() {
            let line = line?;
            let mut words = line.split(' ');
            if let (Some(id), Some("blob"), Some(size)) = (words.next(), words.next(), words.next())
                && size.parse::<u64>().is_ok_and(|size| size <= MAX_BLOB)
            {
                wanted.push(id.to_owned());
            }
        }
        Ok(())
    })?;
    let wanted: Vec<&str> = wanted.iter().map(String::as_str).collect();
    batch(folder, "--batch", &wanted, |output| {
        let mut content = Vec::new();
        let mut header = String::new();
        loop {
            header.clear();
            if output.read_line(&mut header)? == 0 {
                return Ok(());
            }
            let mut words = header.trim_end().split(' ');
            let (Some(id), Some("blob"), Some(size)) = (words.next(), words.next(), words.next())
            else {
                continue;
            };
            let size: u64 = size.parse().map_err(io::Error::other)?;
            if size > MAX_BLOB {
                return Err(ErrorKind::InvalidData.into());
            }
            content.clear();
            // The contents, and the line break after them.
            output.take(size + 1).read_to_end(&mut content)?;
            content.pop();
            each(id, &content);
        }
    })
}

/// Returns the short name and the date of the oldest commit where each version of a file appears.
pub fn first_commits(folder: &Path, ids: &[&str]) -> Result<HashMap<String, (String, String)>> {
    let mut found = HashMap::new();
    // Windows does not accept a command longer than 32 KiB.
    for ids in ids.chunks(200) {
        let objects = ids.iter().map(|id| format!("--find-object={id}"));
        let objects: Vec<String> = objects.collect();
        let mut arguments = [
            "log",
            "--all",
            "-m",
            "--root",
            "--raw",
            "--no-abbrev",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--no-show-signature",
            "--no-color",
            "--format=%h %cs",
        ]
        .map(OsStr::new)
        .to_vec();
        arguments.extend(objects.iter().map(OsStr::new));
        arguments.push(OsStr::new("--"));
        let output = run(folder, &arguments)?;
        let mut commit = None;
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            if let Some(change) = line.strip_prefix(':') {
                // Both modes, and the names before and after.
                if let (Some(id), Some(commit)) = (change.split(' ').nth(3), &commit)
                    && ids.contains(&id)
                {
                    // From new to old, so the last one stays.
                    found.insert(id.to_owned(), Clone::clone(commit));
                }
            } else if let Some((id, date)) = line.split_once(' ') {
                let id = id.chars().take(SHORT_NAME).collect();
                commit = Some((id, date.to_owned()));
            }
        }
    }
    Ok(found)
}

/// Runs `git cat-file` over a list of objects.
fn batch(
    folder: &Path,
    mode: &str,
    ids: &[&str],
    read: impl FnOnce(&mut dyn BufRead) -> io::Result<()>,
) -> Result<()> {
    let mut command = command(folder, &["cat-file", mode].map(OsStr::new))?;
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(Error::GitFailed);
    };
    let result = thread::scope(|scope| {
        // From another thread, because git stops reading while nobody reads what it says.
        scope.spawn(move || {
            for id in ids {
                // Fails if git ended, which the exit code tells.
                if writeln!(input, "{id}").is_err() {
                    break;
                }
            }
        });
        let result = read(&mut BufReader::with_capacity(64 * 1024, output));
        if result.is_err() {
            let _ = child.kill();
        }
        result
    });
    let status = child.wait()?;
    result?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::GitFailed)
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
    #[cfg(unix)]
    kryv_platform::clean_environment(&mut command);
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
