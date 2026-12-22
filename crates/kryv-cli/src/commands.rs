use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use kryv_core::{
    Candidates, Credential, Error, FilePlan, FileState, Guard, Kryv, Level, Match, OldKey, Project,
    RecoveryKey, SecretStore, VaultError, check_password, display_text, run,
};
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};

use crate::args::{Args, Command, PasswordCommand, ProjectCommand};
use crate::failure::{Failure, code, describe_candidates, join};
use crate::{Result, Terminal, json};

/// Characters of an id that are shown, enough to tell projects apart.
const SHORT_ID: usize = 8;

pub fn dispatch(
    args: Args,
    home: Option<PathBuf>,
    store: Box<dyn SecretStore>,
    terminal: &mut dyn Terminal,
) -> Result<i32> {
    let home = home.ok_or(Failure::Usage(
        "cannot find the data folder; set KRYV_HOME to an absolute path",
    ))?;
    let folder = match args.folder {
        Some(folder) => std::path::absolute(folder)?,
        None => env::current_dir()?,
    };
    let mut context = Context {
        kryv: Kryv::new(home, store),
        folder,
        terminal,
    };
    match args.command {
        Command::Init => context.init()?,
        Command::Unlock { recovery } => context.unlock(recovery)?,
        Command::Lock => {
            context.kryv.lock()?;
            context.terminal.print("Vault locked.");
        }
        Command::Password(PasswordCommand::Change { recovery }) => {
            context.change_password(recovery)?;
        }
        Command::Project(command) => context.project(command)?,
        Command::Doctor { json } => return context.doctor(json),
        Command::Status { json } => context.status(json)?,
        Command::Push {
            files,
            strict,
            force,
            yes,
        } => context.push(&files, strict, force, yes)?,
        Command::Pull { files, force } => context.pull(&files, force)?,
        Command::Run { files, command } => return context.run(&files, &command),
        Command::Export { backup } => {
            let backup = context.folder.join(backup);
            context.kryv.open()?.export(&backup)?;
            let text = format!("Backup saved to {}.", backup.display());
            context.say(&text);
        }
        Command::Import {
            backup,
            replace,
            recovery,
        } => context.import(&backup, replace, recovery)?,
    }
    Ok(code::OK)
}

/// What the user typed to prove who they are.
enum Proof {
    Password(SecretString),
    Recovery(RecoveryKey),
}

impl Proof {
    fn credential(&self) -> Credential<'_> {
        match self {
            Self::Password(password) => Credential::Password(password),
            Self::Recovery(key) => Credential::Recovery(key),
        }
    }
}

struct Context<'a> {
    kryv: Kryv,
    folder: PathBuf,
    terminal: &'a mut dyn Terminal,
}

impl Context<'_> {
    /// Prints one line, which may have names that somebody else chose.
    fn say(&mut self, line: &str) {
        self.terminal.print(&display_text(line));
    }

    /// Like [`say`](Self::say), for notices.
    fn note(&mut self, line: &str) {
        self.terminal.warn(&display_text(line));
    }

    /// Prints data for other programs.
    fn print_json(&mut self, value: &Value) {
        self.terminal.print(&json::text(value));
    }

    fn doctor(&mut self, json: bool) -> Result<i32> {
        let program = env::current_exe()?;
        let checks = self.kryv.diagnose(&program, env::var_os("PATH").as_deref());
        let has_problem = checks.iter().any(|check| check.level == Level::Problem);
        if json {
            let checks = checks.iter().map(|check| {
                let level = match check.level {
                    Level::Good => "ok",
                    Level::Note => "note",
                    Level::Problem => "problem",
                };
                json!({
                    "name": check.name,
                    "level": level,
                    "text": check.text,
                    "advice": check.advice,
                })
            });
            self.print_json(&json!({ "ok": !has_problem, "checks": checks.collect::<Vec<_>>() }));
        } else {
            for check in &checks {
                let level = match check.level {
                    Level::Good => "ok     ",
                    Level::Note => "note   ",
                    Level::Problem => "PROBLEM",
                };
                self.say(&format!("{level}  {}: {}", check.name, check.text));
                if let Some(advice) = check.advice {
                    self.say(&format!("         {advice}"));
                }
            }
        }
        Ok(if has_problem { code::FOUND } else { code::OK })
    }

    fn init(&mut self) -> Result<()> {
        if self.kryv.exists()? {
            return Err(Error::VaultExists.into());
        }
        let password = self.ask_new_password()?;
        let recovery = self.kryv.init(&password)?;
        self.terminal
            .print("Vault created. Your recovery key is:\n");
        self.terminal.print(recovery.to_display().expose_secret());
        self.terminal.print(
            "\nWrite it down and keep it away from this computer. It opens the vault if you \
             forget the\npassword, and it is not shown again. Without one of them, nobody can \
             recover your data.\n\nNext: `kryv unlock`, and then `kryv project add` in a project.",
        );
        Ok(())
    }

    fn change_password(&mut self, recovery: bool) -> Result<()> {
        if !self.kryv.exists()? {
            return Err(Error::NoVault.into());
        }
        let proof = self.prove(recovery)?;
        let password = self.ask_new_password()?;
        let old_key = self.kryv.change_password(proof.credential(), &password)?;
        self.terminal.print(
            "Password changed. Your recovery key is still valid. Backups made before this still \
             open with the old password.",
        );
        if old_key == OldKey::InLog {
            self.terminal.print(
                "Another program was using the vault, so `vault.db-wal` may still hold the key under \
                 the old password. Close the other programs that use Kryv to erase it.",
            );
        }
        Ok(())
    }

    fn ask_new_password(&mut self) -> Result<SecretString> {
        let password = self.ask("New master password: ")?;
        check_password(&password)?;
        if self.ask("Repeat it: ")?.expose_secret() != password.expose_secret() {
            return Err(Failure::Usage("the passwords do not match"));
        }
        Ok(password)
    }

    fn unlock(&mut self, recovery: bool) -> Result<()> {
        if !self.kryv.exists()? {
            return Err(Error::NoVault.into());
        }
        let proof = self.prove(recovery)?;
        self.kryv.unlock(proof.credential())?;
        self.terminal
            .print("Vault unlocked. It locks itself after 15 minutes without use.");
        Ok(())
    }

    fn import(&mut self, backup: &Path, replace: bool, recovery: bool) -> Result<()> {
        if !replace && self.kryv.exists()? {
            return Err(Error::VaultExists.into());
        }
        let backup = self.folder.join(backup);
        // Fails before asking for the password if the file is not there.
        backup.metadata()?;
        let proof = self.prove(recovery)?;
        let report = self.kryv.import(&backup, proof.credential(), replace)?;
        let projects = count(report.projects, "project");
        self.say(&format!("Backup checked and restored: {projects}."));
        if let Some(previous) = report.previous {
            let text = format!("The previous vault is now {}.", previous.display());
            self.say(&text);
        }
        self.terminal
            .print("Next: `kryv unlock`, and then `kryv pull` in each project.");
        Ok(())
    }

    fn project(&mut self, command: ProjectCommand) -> Result<()> {
        match command {
            ProjectCommand::Add { name, new } => self.add(name.as_deref(), new),
            ProjectCommand::List { deleted, json } => self.list(deleted, json),
            ProjectCommand::Link { project } => {
                let mut workspace = self.kryv.open()?;
                let project = workspace.find_project(&project)?;
                let found = workspace.detect(&self.folder)?;
                let project = workspace.link_project(&found, project.id)?;
                let text = format!("Linked {} to {}.", found.folder.display(), label(&project));
                self.say(&text);
                Ok(())
            }
            ProjectCommand::Remove { project, yes } => {
                let mut workspace = self.kryv.open()?;
                let project = workspace.find_project(&project)?;
                let question = format!("Delete {} from the vault?", label(&project));
                self.confirm(&question, yes)?;
                workspace.remove_project(&project)?;
                let name = &project.data.name;
                self.say(&format!(
                    "Deleted {name}. Undo it with `kryv project restore \"{name}\"`."
                ));
                Ok(())
            }
            ProjectCommand::Restore { project } => {
                let project = self.kryv.open()?.restore_project(&project)?;
                self.say(&format!("Restored {}.", label(&project)));
                Ok(())
            }
            ProjectCommand::Scan { root, depth } => self.scan(root.as_deref(), depth),
        }
    }

    fn add(&mut self, name: Option<&str>, new: bool) -> Result<()> {
        let mut workspace = self.kryv.open()?;
        let found = workspace.detect(&self.folder)?;
        let project = if new {
            workspace.create_project(&found, name)?
        } else {
            workspace.add_project(&found, name)?
        };
        let text = format!("Added {}. Next: `kryv push`.", label(&project));
        self.say(&text);
        if found.signals.git_unavailable {
            self.terminal.warn(
                "warning: git is missing or cannot read this repository, so Kryv will not \
                 recognize other clones of it, and `kryv pull` cannot write here",
            );
        }
        Ok(())
    }

    fn list(&mut self, deleted: bool, json: bool) -> Result<()> {
        let mut workspace = self.kryv.open()?;
        if json {
            let projects: Vec<Value> = if deleted {
                let projects = workspace.list_deleted_projects()?;
                projects.iter().map(|it| json::project(it, None)).collect()
            } else {
                let projects = workspace.list_projects()?;
                let folder = |folder: &Option<PathBuf>| folder.clone().filter(|it| it.is_dir());
                projects
                    .iter()
                    .map(|(project, known)| json::project(project, folder(known).as_deref()))
                    .collect()
            };
            self.print_json(&Value::from(projects));
            return Ok(());
        }
        let mut lines = Vec::new();
        if deleted {
            let projects = workspace.list_deleted_projects()?;
            lines.extend(projects.iter().map(label));
        } else {
            for (project, folder) in workspace.list_projects()? {
                let folder = match folder {
                    Some(folder) if folder.is_dir() => folder.display().to_string(),
                    Some(folder) => format!("{} (missing)", folder.display()),
                    None => "(no folder on this computer)".to_owned(),
                };
                lines.push(format!("{}  {folder}", label(&project)));
            }
        }
        if lines.is_empty() {
            lines.push("No projects.".to_owned());
        }
        for line in lines {
            self.say(&line);
        }
        Ok(())
    }

    fn scan(&mut self, root: Option<&Path>, depth: u32) -> Result<()> {
        let mut workspace = self.kryv.open()?;
        if let Some(root) = root {
            workspace.add_root(&self.folder.join(root), depth)?;
        }
        let results = workspace.scan_roots()?;
        if results.is_empty() {
            self.terminal
                .print("No projects found. Watch a folder with `kryv project scan FOLDER`.");
        }
        for found in results {
            let state = match &found.matched {
                Match::Known(project) => format!("linked to {}", label(project)),
                Match::Unknown => "not in the vault".to_owned(),
                matched => describe_candidates(&Candidates::from(matched)).unwrap_or_default(),
            };
            let text = format!("{}: {state}", found.folder.display());
            self.say(&text);
        }
        Ok(())
    }

    fn status(&mut self, json: bool) -> Result<()> {
        let mut workspace = self.kryv.open()?;
        let (folder, project) = workspace.project_at(&self.folder)?;
        let states = workspace.status(&folder, project.id)?;
        if json {
            let files = states.iter().map(|(file, state)| json::state(file, state));
            let mut value = json::project(&project, Some(&folder));
            value["files"] = files.collect();
            self.print_json(&value);
            return Ok(());
        }
        let text = format!("{} in {}", label(&project), folder.display());
        self.say(&text);
        for (file, state) in states {
            let state = match state {
                FileState::Same => "up to date".to_owned(),
                FileState::OnlyOnDisk => "only on disk".to_owned(),
                FileState::OnlyInVault => "only in the vault".to_owned(),
                FileState::DiskChanged(keys) if keys.is_empty() => {
                    "not a valid env file".to_owned()
                }
                FileState::DiskChanged(keys) => format!("edited on disk: {}", keys.join(", ")),
                FileState::VaultChanged(keys) => {
                    format!("newer in the vault: {}", keys.join(", "))
                }
            };
            self.say(&format!("  {file}: {state}"));
        }
        Ok(())
    }

    fn push(&mut self, files: &[String], strict: bool, force: bool, yes: bool) -> Result<()> {
        let mut workspace = self.kryv.open()?;
        let (folder, project) = workspace.project_at(&self.folder)?;
        let project = workspace.refresh_project(&folder, project)?;
        let plan = workspace.plan_push(&folder, project.id, files, strict, force)?;
        for file in &plan.files {
            self.describe(file);
        }
        let removed: usize = plan.files.iter().map(|file| file.removed.len()).sum();
        if removed > 0 {
            let question = format!("Remove {} from the vault?", count(removed, "variable"));
            self.confirm(&question, yes)?;
        }
        workspace.push(&plan)?;
        self.terminal
            .print(if plan.files.iter().all(FilePlan::is_unchanged) {
                "The vault was already up to date."
            } else {
                "Stored in the vault."
            });
        Ok(())
    }

    fn describe(&mut self, plan: &FilePlan) {
        let file = &plan.file;
        if plan.is_unchanged() {
            self.say(&format!("{file}: no changes"));
        } else {
            let new = if plan.is_new { " (new)" } else { "" };
            self.say(&format!("{file}{new}"));
            for (sign, keys) in [
                ("+", &plan.added),
                ("~", &plan.changed),
                ("-", &plan.removed),
            ] {
                for key in keys {
                    self.say(&format!("  {sign} {key}"));
                }
            }
        }
        for duplicate in &plan.duplicates {
            self.note(&format!(
                "warning: {file} assigns {} on lines {}; the last one is used",
                duplicate.key,
                join(&duplicate.lines)
            ));
        }
        if plan.tracked {
            self.note(&format!(
                "warning: git tracks {file}, so its values are in the repository; stop tracking \
                 it with `git rm --cached \"{file}\"` and change them"
            ));
        }
    }

    fn pull(&mut self, files: &[String], force: bool) -> Result<()> {
        let mut workspace = self.kryv.open()?;
        let (folder, project) = workspace.project_at(&self.folder)?;
        let report = workspace.pull(&folder, project.id, files, force)?;
        if report.written.is_empty() && report.unchanged.is_empty() {
            self.terminal
                .print("The vault has no files for this project. Store them with `kryv push`.");
        }
        for file in report.unchanged {
            self.say(&format!("{file}: already up to date"));
        }
        for pulled in report.written {
            let note = match pulled.guard {
                Guard::Added => " (added to .gitignore)",
                _ => "",
            };
            self.say(&format!("{}: written{note}", pulled.file));
        }
        Ok(())
    }

    fn run(&mut self, files: &[String], command: &[OsString]) -> Result<i32> {
        let Some((program, arguments)) = command.split_first() else {
            return Err(Failure::Usage("there is no program to run"));
        };
        let mut workspace = self.kryv.open()?;
        let (_, project) = workspace.project_at(&self.folder)?;
        let variables = workspace.variables(project.id, files)?;
        // The program may run for hours, and the vault must not stay open in the meantime.
        drop(workspace);
        let status = run(program, arguments, &self.folder, variables).map_err(Error::from)?;
        Ok(status.code().unwrap_or(code::RUN))
    }

    fn prove(&mut self, recovery: bool) -> Result<Proof> {
        if !recovery {
            return self.ask("Master password: ").map(Proof::Password);
        }
        let text = self.ask("Recovery key: ")?;
        // A typo in the key is a wrong credential like any other.
        let key = RecoveryKey::parse(text.expose_secret())
            .map_err(|_| Error::Vault(VaultError::InvalidCredentials))?;
        Ok(Proof::Recovery(key))
    }

    fn ask(&mut self, prompt: &str) -> Result<SecretString> {
        self.terminal.secret(prompt).map_err(Failure::Console)
    }

    fn confirm(&mut self, question: &str, yes: bool) -> Result<()> {
        if yes {
            return Ok(());
        }
        match self.terminal.confirm(question).map_err(Failure::Console)? {
            Some(true) => Ok(()),
            Some(false) => Err(Failure::Cancelled),
            None => Err(Failure::Usage(
                "this needs confirmation; run it in a terminal or add `--yes`",
            )),
        }
    }
}

fn label(project: &Project) -> String {
    let id = project.id.to_string();
    format!("{} [{}]", project.data.name, &id[..SHORT_ID])
}

fn count(number: usize, noun: &str) -> String {
    let plural = if number == 1 { "" } else { "s" };
    format!("{number} {noun}{plural}")
}
