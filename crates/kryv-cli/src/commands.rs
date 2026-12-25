use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use clap::CommandFactory;
use clap_complete::generate;
use kryv_core::{
    Candidates, Credential, Environment, Error, FilePlan, FileState, Format, Guard, Invalid, Kryv,
    Level, Match, OldKey, Project, ProjectId, RecoveryKey, SecretStore, VariableId, VaultError,
    Workspace, check_password, display_text, is_env_name, run,
};
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::args::{Args, Command, ExportFormat, PasswordCommand, ProjectCommand};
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
        Command::Doctor { json, report } => return context.doctor(json, report),
        Command::Status { json } => context.status(json)?,
        Command::Diff {
            left,
            right,
            values,
            json,
        } => context.diff(&left, &right, values, json)?,
        Command::Push {
            files,
            strict,
            force,
            yes,
        } => context.push(&files, strict, force, yes)?,
        Command::Pull { files, force } => context.pull(&files, force)?,
        Command::Leaks { json } => return context.leaks(json),
        Command::Run { files, command } => return context.run(&files, &command),
        Command::History {
            key,
            file,
            values,
            restore,
            json,
        } => context.history(&key, file.as_deref(), restore, values, json)?,
        Command::Export {
            target,
            format: Some(format),
            files,
        } => context.export_variables(&target, format, &files)?,
        Command::Export { target, .. } => {
            let backup = context.folder.join(target);
            context.kryv.open()?.export(&backup)?;
            let text = format!("Backup saved to {}.", backup.display());
            context.say(&text);
        }
        Command::Login(options) => context.login(&options)?,
        Command::Logout => context.logout()?,
        Command::Sync { json } => context.synchronize(json)?,
        Command::Devices { command } => context.devices(command)?,
        Command::Account { command } => context.account(command)?,
        Command::Completions { shell } => {
            let mut script = Vec::new();
            generate(shell, &mut Args::command(), "kryv", &mut script);
            let script = String::from_utf8_lossy(&script);
            context.terminal.data(&script).map_err(Failure::Console)?;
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

pub(crate) struct Context<'a> {
    pub(crate) kryv: Kryv,
    pub(crate) folder: PathBuf,
    pub(crate) terminal: &'a mut dyn Terminal,
}

impl Context<'_> {
    /// Prints one line, which may have names that somebody else chose.
    pub(crate) fn say(&mut self, line: &str) {
        self.terminal.print(&display_text(line));
    }

    /// Like [`say`](Self::say), for a value, which has to be copied as it is.
    pub(crate) fn show(&mut self, line: &str) {
        self.terminal.verbatim(&display_text(line));
    }

    /// Like [`say`](Self::say), for notices.
    pub(crate) fn note(&mut self, line: &str) {
        self.terminal.warn(&display_text(line));
    }

    /// Prints data for other programs.
    pub(crate) fn print_json(&mut self, value: &Value) {
        self.terminal.verbatim(&json::text(value));
    }

    fn doctor(&mut self, json: bool, report: bool) -> Result<i32> {
        let program = env::current_exe()?;
        let checks = self.kryv.diagnose(&program, env::var_os("PATH").as_deref());
        let has_problem = checks.iter().any(|check| check.level == Level::Problem);
        if report {
            let report = self.kryv.report(&checks, &[("Program", "kryv".to_owned())]);
            report.lines().for_each(|line| self.say(line));
        } else if json {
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
        self.terminal
            .verbatim(recovery.to_display().expose_secret());
        self.terminal.print(
            "\nWrite it down and keep it away from this computer. It opens the vault if you \
             forget the password, and it is not shown again. Without one of them, nobody can \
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
        let is_pending = match self.kryv.peek() {
            Ok((mut workspace, _)) => workspace.account_status()?.is_some(),
            Err(_) => false,
        };
        if is_pending {
            self.terminal
                .print("Your account still has the old one. Next: `kryv sync`.");
        }
        if old_key == OldKey::InLog {
            self.terminal.print(
                "Another program was using the vault, so `vault.db-wal` may still hold the key under \
                 the old password. Close the other programs that use Kryv to erase it.",
            );
        }
        Ok(())
    }

    pub(crate) fn ask_new_password(&mut self) -> Result<SecretString> {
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
                let (project, unsure) = self.kryv.open()?.restore_project(&project)?;
                self.say(&format!("Restored {}.", label(&project)));
                if !unsure.is_empty() {
                    self.note(&format!(
                        "The last value of {} did not reach this computer before the server \
                         forgot it. Check them: they have an older value, or none.",
                        unsure.join(", ")
                    ));
                }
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
        let examples = workspace.check_example(&folder, project.id)?;
        if json {
            let files = states.iter().map(|(file, state)| json::state(file, state));
            let mut value = json::project(&project, Some(&folder));
            value["files"] = files.collect();
            value["examples"] = examples.iter().map(json::example).collect();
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
        for report in examples {
            let place = match report.folder.as_str() {
                "" => String::new(),
                folder => format!(" in {folder}"),
            };
            for (what, keys) in [
                ("in the example but not here", &report.missing),
                ("not in the example", &report.extra),
                ("in the example without a comment", &report.undocumented),
            ] {
                if !keys.is_empty() {
                    self.say(&format!("  {what}{place}: {}", keys.join(", ")));
                }
            }
            for invalid in &report.invalid {
                self.say(&format!("  {}", describe_invalid(invalid)));
            }
        }
        Ok(())
    }

    /// Warns about the values of the vault that break a rule of the example.
    fn warn_invalid(
        &mut self,
        workspace: &mut Workspace,
        folder: &Path,
        project: ProjectId,
    ) -> Result<()> {
        for report in workspace.check_example(folder, project)? {
            for invalid in &report.invalid {
                self.note(&format!("warning: {}", describe_invalid(invalid)));
            }
        }
        Ok(())
    }

    fn diff(&mut self, left: &str, right: &str, values: bool, json: bool) -> Result<()> {
        let mut workspace = self.kryv.open()?;
        let names = [left, right];
        let [left, right] = [
            self.environment(&mut workspace, left)?,
            self.environment(&mut workspace, right)?,
        ];
        let comparison = workspace.compare(&left, &right)?;
        let mut value = |id: Option<VariableId>| -> Result<Option<SecretString>> {
            match id {
                Some(id) if values => Ok(Some(workspace.reveal(id)?)),
                _ => Ok(None),
            }
        };
        let mut found = Vec::new();
        for difference in &comparison.differences {
            let sign = match (difference.left, difference.right) {
                (_, None) => '-',
                (None, _) => '+',
                _ => '~',
            };
            let pair = (value(difference.left)?, value(difference.right)?);
            found.push((sign, &difference.key, pair));
        }
        if json {
            let differences = found.iter().map(|(sign, key, (left, right))| {
                let state = match sign {
                    '-' => "onlyInLeft",
                    '+' => "onlyInRight",
                    _ => "different",
                };
                let mut entry = json!({ "key": key, "state": state });
                if values {
                    entry["left"] = left.as_ref().map(ExposeSecret::expose_secret).into();
                    entry["right"] = right.as_ref().map(ExposeSecret::expose_secret).into();
                }
                entry
            });
            let differences: Vec<Value> = differences.collect();
            self.print_json(&json!({ "differences": differences, "same": comparison.same }));
            return Ok(());
        }
        self.say(&format!("- {}", names[0]));
        self.say(&format!("+ {}", names[1]));
        for (sign, key, (left, right)) in &found {
            self.say(&format!("  {sign} {key}"));
            for (sign, value) in [('-', left), ('+', right)] {
                if let Some(value) = value {
                    let text = Zeroizing::new(format!("      {sign} {}", value.expose_secret()));
                    self.show(&text);
                }
            }
        }
        let same = count(comparison.same.len(), "variable");
        self.say(&format!("{same} with the same value in both."));
        Ok(())
    }

    /// Finds what `FILE`, `PROJECT` or `PROJECT:FILE` name.
    fn environment(&self, workspace: &mut Workspace, text: &str) -> Result<Environment> {
        let is_file = |text: &str| is_env_name(text.rsplit(['/', '\\']).next().unwrap_or(text));
        let (project, file) = match text.rsplit_once(':') {
            Some((project, file)) if is_file(file) => (Some(project), Some(file)),
            _ if is_file(text) => (None, Some(text)),
            _ => (Some(text), None),
        };
        let project = match project {
            Some(name) => workspace.find_project(name)?,
            None => workspace.project_at(&self.folder)?.1,
        };
        Ok(Environment {
            project: project.id,
            files: file.map(str::to_owned).into_iter().collect(),
        })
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
        self.warn_invalid(&mut workspace, &folder, project.id)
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
        self.warn_invalid(&mut workspace, &folder, project.id)
    }

    fn leaks(&mut self, json: bool) -> Result<i32> {
        let mut workspace = self.kryv.open()?;
        let (folder, project) = workspace.project_at(&self.folder)?;
        let search = workspace.leak_search(&folder, project.id)?;
        // Reading the history may take long, and the vault must not stay open in the meantime.
        drop(workspace);
        let report = search.run()?;
        let code = if report.leaks.is_empty() {
            code::OK
        } else {
            code::FOUND
        };
        if json {
            self.print_json(&json::leaks(&report));
            return Ok(code);
        }
        for leak in &report.leaks {
            let place = if leak.is_tracked {
                "git tracks it now"
            } else {
                "only in the history"
            };
            let commit = leak.commit.as_ref();
            let since = commit.map(|(id, date)| format!(", since {id} of {date}"));
            self.say(&format!(
                "{} of {} is in {} ({place}{})",
                leak.key,
                leak.file,
                leak.path,
                since.unwrap_or_default()
            ));
        }
        let versions = count(report.versions, "version");
        if report.leaks.is_empty() {
            self.say(&format!("No value was found in {versions} of the files."));
        } else {
            self.terminal.print(
                "\nChange these values where they are used, and then in the vault: whoever has a copy \
                 of the repository has them.\nDeleting them from the files is not enough, because they \
                 stay in the history. Rewriting it, for example with `git filter-repo`, does not \
                 reach the copies that others already have.",
            );
        }
        if report.is_incomplete {
            self.note(
                "note: this clone does not have the whole history, and what it lacks was not searched",
            );
        }
        if !report.skipped.is_empty() {
            self.note(&format!(
                "note: not searched, because the value is short, common or in the example file: {}",
                report.skipped.join(", ")
            ));
        }
        Ok(code)
    }

    fn history(
        &mut self,
        key: &str,
        file: Option<&str>,
        restore: Option<usize>,
        values: bool,
        json: bool,
    ) -> Result<()> {
        let mut workspace = self.kryv.open()?;
        let (_, project) = workspace.project_at(&self.folder)?;
        let found = workspace.find_variable(project.id, file, key)?;
        let versions = workspace.history(found.id)?;
        if let Some(number) = restore {
            let version = number.checked_sub(1).and_then(|at| versions.get(at));
            let version = version.ok_or(Failure::Usage(
                "there is no value with that number; see them with `kryv history NAME`",
            ))?;
            let edit = workspace.restore_version(found.id, found.rev, version.id)?;
            self.say(&match edit {
                Some(_) => format!(
                    "Restored {key} of {} in the vault. Next: `kryv pull`.",
                    found.file
                ),
                None => format!("{key} of {} already has that value.", found.file),
            });
            return Ok(());
        }
        let mut lines = Vec::new();
        for (at, version) in versions.iter().enumerate() {
            let value = match values {
                true => Some(workspace.reveal_version(found.id, version.id)?),
                false => None,
            };
            lines.push((at + 1, date(version.until), value));
        }
        if json {
            let versions = lines.iter().map(|(number, until, value)| {
                let mut entry = json!({ "number": number, "until": until });
                if let Some(value) = value {
                    entry["value"] = value.expose_secret().into();
                }
                entry
            });
            self.print_json(&json!({
                "key": found.key,
                "file": found.file,
                "deleted": found.deleted_at.map(date),
                "versions": versions.collect::<Vec<_>>(),
            }));
            return Ok(());
        }
        let deleted = found
            .deleted_at
            .map(|at| format!(", deleted on {}", date(at)));
        self.say(&format!(
            "{key} in {}{}",
            found.file,
            deleted.unwrap_or_default()
        ));
        if lines.is_empty() {
            self.terminal.print("  It never had another value.");
        }
        for (number, until, value) in &lines {
            self.say(&format!("  {number}  until {until}"));
            if let Some(value) = value {
                self.show(&Zeroizing::new(format!("     {}", value.expose_secret())));
            }
        }
        Ok(())
    }

    fn export_variables(
        &mut self,
        target: &Path,
        format: ExportFormat,
        files: &[String],
    ) -> Result<()> {
        let format = match format {
            ExportFormat::Docker => Format::Docker,
            ExportFormat::Json => Format::Json,
            ExportFormat::Shell => Format::Shell,
            ExportFormat::Powershell => Format::PowerShell,
        };
        let to_program = target.as_os_str() == "-";
        if to_program && self.terminal.is_screen() {
            return Err(Failure::Usage(
                "this would show every value on the screen; send it to a program, or to a file by \
                 giving its name instead of `-`",
            ));
        }
        let mut workspace = self.kryv.open()?;
        let (_, project) = workspace.project_at(&self.folder)?;
        if to_program {
            let variables = workspace.variables(project.id, files)?;
            let text = kryv_core::format(&variables, format).map_err(Error::from)?;
            let written = self.terminal.data(text.expose_secret());
            return written.map_err(Failure::Console);
        }
        let target = self.folder.join(target);
        workspace.export_variables(project.id, files, format, &target)?;
        self.say(&format!(
            "Saved to {}, NOT encrypted. Delete it when you do not need it.",
            target.display()
        ));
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

    pub(crate) fn ask(&mut self, prompt: &str) -> Result<SecretString> {
        self.terminal.secret(prompt).map_err(Failure::Console)
    }

    pub(crate) fn confirm(&mut self, question: &str, yes: bool) -> Result<()> {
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

/// Writes Unix milliseconds as a date and time in UTC, such as `2026-01-31 12:05 UTC`.
pub(crate) fn date(at: i64) -> String {
    let minutes = at.div_euclid(60_000);
    let (days, minutes) = (minutes.div_euclid(1440), minutes.rem_euclid(1440));
    // Days since 0000-03-01 in periods of 400 years, which all have the same length. Years that
    // start in March have the leap day at the end.
    let days = days + 719_468;
    let (era, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let shifted = (5 * day + 2) / 153;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year + era * 400 + i64::from(month <= 2);
    let day = day - (153 * shifted + 2) / 5 + 1;
    let (hour, minute) = (minutes / 60, minutes % 60);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

fn describe_invalid(invalid: &Invalid) -> String {
    match &invalid.file {
        Some(file) => format!("{} in {file} {}", invalid.key, invalid.issue),
        None => format!("{} {}", invalid.key, invalid.issue),
    }
}

pub(crate) fn label(project: &Project) -> String {
    let id = project.id.to_string();
    format!("{} [{}]", project.data.name, &id[..SHORT_ID])
}

pub(crate) fn count(number: usize, noun: &str) -> String {
    let plural = if number == 1 { "" } else { "s" };
    format!("{number} {noun}{plural}")
}

#[cfg(test)]
mod tests {
    use super::date;

    #[test]
    fn dates_are_written_in_utc() {
        for (at, expected) in [
            (0, "1970-01-01 00:00 UTC"),
            (951_782_400_000, "2000-02-29 00:00 UTC"),
            (1_798_761_599_000, "2026-12-31 23:59 UTC"),
            (1_709_251_260_000, "2024-03-01 00:01 UTC"),
            (-60_000, "1969-12-31 23:59 UTC"),
        ] {
            assert_eq!(date(at), expected);
        }
    }
}
