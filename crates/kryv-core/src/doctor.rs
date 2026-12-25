//! Looks for what could be wrong with the installation, the vault and the projects. It repairs
//! nothing, and works with a locked vault or without one.

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use kryv_inject::leftovers;
use kryv_project::git;

use crate::home::is_same_vault_file;
use crate::{Error, Kryv, Result, Workspace};

/// How serious something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// It works.
    Good,
    /// Worth knowing, but nothing is broken.
    Note,
    /// Something needs attention.
    Problem,
}

/// Something that was looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// What it is about, in one word or two.
    pub name: &'static str,
    /// How it is.
    pub level: Level,
    /// What was found.
    pub text: String,
    /// What to do about it.
    pub advice: Option<&'static str>,
    /// Why it is not good, without anything of the user, for the report.
    pub cause: Option<&'static str>,
}

impl Check {
    fn good(name: &'static str, text: impl Into<String>) -> Self {
        Self {
            name,
            level: Level::Good,
            text: text.into(),
            advice: None,
            cause: None,
        }
    }

    fn note(name: &'static str, text: impl Into<String>, advice: &'static str) -> Self {
        Self {
            level: Level::Note,
            advice: Some(advice),
            ..Self::good(name, text)
        }
    }

    fn because(self, cause: &'static str) -> Self {
        Self {
            cause: Some(cause),
            ..self
        }
    }

    fn problem(name: &'static str, text: impl Into<String>, advice: &'static str) -> Self {
        Self {
            level: Level::Problem,
            ..Self::note(name, text, advice)
        }
    }
}

impl Kryv {
    /// Checks everything. `program` is the command that is running, and `path` the value of
    /// `PATH`.
    pub fn diagnose(&self, program: &Path, path: Option<&OsStr>) -> Vec<Check> {
        let mut checks = vec![command(program, path), git_program()];
        checks.push(data_folder(self.home(), &synced_folders()));
        match self.exists() {
            Ok(true) => {}
            Ok(false) => {
                checks.push(Check::note(
                    "Vault",
                    "there is none yet",
                    "create one with `kryv init`, or restore a backup with `kryv import`",
                ));
                return checks;
            }
            Err(error) => {
                let text = with_sources(&error);
                let advice = "check that you can open the data folder";
                checks.push(Check::problem("Vault", text, advice));
                return checks;
            }
        }
        checks.push(self.permissions());
        let session = self.peek();
        checks.push(session_state(&session));
        match session {
            Ok((mut workspace, _)) => {
                checks.push(integrity(workspace.verify(), true));
                checks.extend(projects(&mut workspace));
            }
            Err(_) => checks.push(integrity(self.check_structure(), false)),
        }
        checks.extend(self.other_files());
        checks
    }

    fn permissions(&self) -> Check {
        let files = self.vault_files();
        let exposed = files.iter().find(|path| {
            // One that disappears in the meantime exposes nothing.
            path.exists() && !kryv_platform::is_private(path).unwrap_or(false)
        });
        match exposed {
            None => Check::good("Permissions", "only you can open the vault"),
            Some(path) => Check::problem(
                "Permissions",
                format!("other users of this computer can open {}", path.display()),
                "it is encrypted, but its permissions should be private; `kryv export` and then \
                 `kryv import --replace` create it again with the right ones",
            ),
        }
    }

    /// Files next to the vault that some interrupted operation left, or that the user may have
    /// forgotten.
    fn other_files(&self) -> Vec<Check> {
        let entries = fs::read_dir(self.home()).into_iter().flatten().flatten();
        let (names, others): (Vec<_>, Vec<_>) = entries
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .partition(|name| is_same_vault_file(name));
        let find = |prefix: &str| {
            let found = names.iter().filter(|name| name.starts_with(prefix));
            found.map(String::as_str).collect::<Vec<_>>().join(", ")
        };
        let mut checks = Vec::new();
        let replaced = find("replaced-");
        if !replaced.is_empty() {
            checks.push(Check::note(
                "Old vaults",
                replaced,
                "they open with the password they had; delete them from the data folder when you \
                 do not need them",
            ));
        }
        let before = find("before-format-");
        if !before.is_empty() {
            checks.push(Check::note(
                "Older format",
                before,
                "copies of the vault from before an update of Kryv, which open with the password \
                 they had; delete them from the data folder when everything works",
            ));
        }
        let partial = others.iter().filter(|name| name.contains(".partial"));
        let partial: Vec<_> = partial.map(String::as_str).collect();
        if !partial.is_empty() {
            checks.push(Check::note(
                "Unfinished copy",
                partial.join(", "),
                "making a copy of the vault was interrupted; if Kryv is not doing it now, you can \
                 delete these files from the data folder",
            ));
        }
        let incoming = find("incoming-");
        if !incoming.is_empty() {
            checks.push(Check::note(
                "Unfinished restore",
                incoming,
                "a restore was interrupted; you can delete these files from the data folder",
            ));
        }
        checks
    }
}

/// Folders that OneDrive copies to other computers. Others do not say where theirs are.
fn synced_folders() -> Vec<PathBuf> {
    ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"]
        .iter()
        .filter_map(env::var_os)
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .collect()
}

fn data_folder(home: &Path, synced: &[PathBuf]) -> Check {
    let name = "Data folder";
    let text = home.display().to_string();
    let advice = "copies made while Kryv works can damage the vault; use a folder of this computer, and an account or \
                  `kryv export` to take the vault elsewhere";
    if kryv_platform::is_remote(home) {
        Check::problem(name, format!("{text} is in the network"), advice).because("network")
    } else if synced.iter().any(|folder| home.starts_with(folder)) {
        Check::problem(name, format!("{text} is in a folder of OneDrive"), advice)
            .because("OneDrive")
    } else {
        Check::good(name, text)
    }
}

fn command(program: &Path, path: Option<&OsStr>) -> Check {
    const NAME: &str = "Command";
    let Some(file) = program.file_name() else {
        return Check::good(NAME, program.display().to_string());
    };
    let version = env!("CARGO_PKG_VERSION");
    let text = format!("version {version}, in {}", program.display());
    let first = path.and_then(|path| {
        env::split_paths(path)
            .filter(|folder| folder.is_absolute())
            .map(|folder| folder.join(file))
            .find(|candidate| candidate.is_file())
    });
    let real = |path: &Path| fs::canonicalize(path).ok();
    match first {
        None => Check::note(
            NAME,
            format!("{text}, which is not in PATH"),
            "run the installer again and tick \"Add kryv to PATH\", or add the folder yourself",
        ),
        Some(first) if real(&first).is_some() && real(&first) == real(program) => {
            Check::good(NAME, format!("{text}, which is in PATH"))
        }
        Some(first) => Check::problem(
            NAME,
            format!("{text}, but PATH finds {} first", first.display()),
            "typing `kryv` runs the other one; remove it or its entry in PATH if you did not put \
             it there",
        )
        .because("another one is first"),
    }
}

fn git_program() -> Check {
    match git::version() {
        Ok(version) => Check::good("Git", format!("version {version}")),
        Err(_) => Check::note(
            "Git",
            "not found in PATH",
            "without it Kryv does not recognize clones, and does not write files inside \
             repositories",
        ),
    }
}

fn session_state(session: &Result<(Workspace, Duration)>) -> Check {
    const NAME: &str = "Session";
    match session {
        Ok((_, remaining)) => {
            let minutes = remaining.as_secs().div_ceil(60);
            Check::good(
                NAME,
                format!("unlocked, for {minutes} more minutes at most"),
            )
        }
        Err(Error::Locked | Error::SessionExpired) => Check::good(NAME, "locked"),
        Err(error) => Check::problem(
            NAME,
            with_sources(error),
            "lock the vault with `kryv lock` and unlock it again",
        ),
    }
}

fn integrity(result: Result<()>, is_unlocked: bool) -> Check {
    const NAME: &str = "Vault";
    match result {
        Ok(()) if is_unlocked => Check::good(NAME, "every record decrypts and is authentic"),
        Ok(()) => Check::note(
            NAME,
            "its structure is right",
            "unlock it with `kryv unlock` to check also what it holds",
        ),
        Err(error) => Check::problem(
            NAME,
            with_sources(&error),
            "keep a copy of the data folder, and restore a backup with `kryv import --replace`",
        ),
    }
}

fn projects(workspace: &mut Workspace) -> Vec<Check> {
    const NAME: &str = "Projects";
    let projects = match workspace.list_projects() {
        Ok(projects) => projects,
        // The check of the vault has already said why.
        Err(_) => return Vec::new(),
    };
    let mut checks = Vec::new();
    let (mut missing, mut unfinished): (Vec<String>, Vec<PathBuf>) = Default::default();
    for (project, folder) in &projects {
        match folder {
            Some(folder) if folder.is_dir() => {
                let files = leftovers(folder).unwrap_or_default();
                unfinished.extend(files.iter().map(|file| folder.join(file)));
            }
            Some(_) => missing.push(project.data.name.clone()),
            None => {}
        }
    }
    if missing.is_empty() {
        checks.push(Check::good(
            NAME,
            format!("{} in the vault", projects.len()),
        ));
    } else {
        checks.push(Check::note(
            NAME,
            format!("the folder of {} is not there any more", missing.join(", ")),
            "link the new folder with `kryv project link NAME`, or delete the project with `kryv \
             project remove NAME`",
        ));
    }
    if !unfinished.is_empty() {
        let files = unfinished.iter().map(|path| path.display().to_string());
        checks.push(Check::problem(
            "Unfinished files",
            files.collect::<Vec<_>>().join(", "),
            "writing them was interrupted; they hold values and nothing uses them, so delete them",
        ));
    }
    checks
}

fn with_sources(error: &Error) -> String {
    let mut text = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(error) = source {
        text.push_str(&format!(": {error}"));
        source = error.source();
    }
    text
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_vault_that_something_else_copies_is_a_problem() {
        let synced = [PathBuf::from(r"C:\Users\Ana\OneDrive")];
        let level = |home: &str| data_folder(Path::new(home), &synced).level;
        assert_eq!(level(r"C:\Users\Ana\Kryv"), Level::Good);
        assert_eq!(level(r"C:\Users\Ana\OneDrive\Kryv"), Level::Problem);
        assert_eq!(level(r"C:\Users\Ana\OneDrive 2\Kryv"), Level::Good);
        assert_eq!(level(r"\\server\share\Kryv"), Level::Problem);
    }
}
