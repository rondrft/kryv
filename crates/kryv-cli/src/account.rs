//! Commands that use an account of a server.

use std::env;
use std::path::Path;

use kryv_core::{
    Access, AccountProof, AccountStatus, Cancel, Device, Error, KeyChange, Limit, NextStep, Plan,
    ProjectSync, Provider, RecoveryKey, SecretKey, SignIn, SyncError, SyncReport, Workspace,
    check_recovery_kit, save_recovery_kit,
};
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};

use crate::Result;
use crate::args::{AccountCommand, DevicesCommand, LoginOptions, Method, Side, SignInCommand};
use crate::commands::{Context, count, date, label};
use crate::failure::Failure;

/// Characters of an id that are shown, enough to tell a few apart.
const SHORT_ID: usize = 8;

const NOT_YOURS: &str = "The server never receives your password, your Secret Key or anything \
    readable.";

/// What the user has of a vault key that another computer made.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NewKeyProof {
    SecretKey,
    PasswordAlone,
    Recovery,
}

impl From<Method> for Provider {
    fn from(method: Method) -> Self {
        match method {
            Method::Github => Self::GitHub,
            Method::Passkey => Self::Passkey,
            Method::RecoveryCode => Self::Recovery,
        }
    }
}

impl Context<'_> {
    pub(crate) fn login(&mut self, options: &LoginOptions) -> Result<()> {
        self.check_kit(options.kit.as_deref())?;
        // Fails before opening the browser if the vault is locked.
        let mut workspace = match self.kryv.exists()? {
            true => Some(self.kryv.open()?),
            false => None,
        };
        let known = match &mut workspace {
            Some(workspace) => workspace.account_status()?.map(|status| status.server),
            None => None,
        };
        let server = options
            .server
            .clone()
            .or_else(|| env::var("KRYV_SERVER").ok().filter(|it| !it.is_empty()))
            .or(known)
            .ok_or(Failure::Usage(
                "say which server to use with `--server https://...` or with KRYV_SERVER",
            ))?;
        let name = options.name.clone().unwrap_or_else(computer_name);
        let sign_in = self.kryv.sign_in(&server, options.method.into(), &name)?;
        let mut access = self.finish_in_browser(sign_in)?;
        self.say(&format!(
            "Signed in as {} on {}.",
            access.login(),
            access.server()
        ));
        match (self.kryv.next_step(&access)?, &mut workspace) {
            (NextStep::Reconnect, Some(workspace)) => self.kryv.reconnect(workspace, access)?,
            (NextStep::TurnOn, Some(workspace)) => {
                self.turn_on(workspace, &mut access, options)?;
            }
            (
                NextStep::Join {
                    needs_secret_key,
                    replaces,
                },
                _,
            ) => {
                // The new vault cannot take the place of one that is open.
                workspace = None;
                self.join(&mut access, needs_secret_key, replaces, options)?;
            }
            (_, None) => return Err(Error::NoVault.into()),
        }
        drop(workspace);
        self.synchronize(false)
    }

    /// Waits for the user in the browser, and makes room for this computer if there is none.
    fn finish_in_browser(&mut self, mut sign_in: SignIn) -> Result<Access> {
        let url = sign_in.url().to_owned();
        self.browse(&url, " in this computer");
        sign_in.wait(&Cancel::default())?;
        match sign_in.finish(None) {
            Err(Error::Sync(SyncError::TooManyDevices { most, devices })) => {
                let device = self.choose_device(most, devices)?;
                Ok(sign_in.finish(Some(&device))?)
            }
            result => Ok(result?),
        }
    }

    /// Opens a page. Its address has a line of its own, to copy it if the browser does not open.
    fn browse(&mut self, url: &str, hint: &str) {
        self.say(&format!(
            "Continue in your browser. If it does not open, go to this page{hint}:"
        ));
        self.say("");
        self.show(&format!("  {url}"));
        self.say("");
        // The address is already on the screen.
        let _ = self.terminal.browse(url);
    }

    fn choose_device(&mut self, most: u32, mut devices: Vec<Device>) -> Result<[u8; 16]> {
        let text = count(most as usize, "computer");
        self.say(&format!(
            "Your plan includes {text}, and they are all in use."
        ));
        devices.sort_by_key(|device| device.seen);
        for device in &devices {
            let question = format!(
                "Remove {}, last used on {}, to make room for this one?",
                device.name,
                date(device.seen)
            );
            let answer = self.terminal.confirm(&question);
            if answer.map_err(Failure::Console)? == Some(true) {
                return Ok(device.id);
            }
        }
        Err(Error::Sync(SyncError::TooManyDevices { most, devices }).into())
    }

    /// Sends this vault for the first time.
    fn turn_on(
        &mut self,
        workspace: &mut Workspace,
        access: &mut Access,
        options: &LoginOptions,
    ) -> Result<()> {
        self.say(&format!(
            "The account has no vault yet, so it will keep this one. {NOT_YOURS}"
        ));
        let password = self.ask("Master password: ")?;
        let (server, login) = (access.server().to_owned(), access.login().to_owned());
        let uses_key = !options.no_secret_key;
        let secret_key = self.kryv.turn_on(workspace, access, &password, uses_key)?;
        match secret_key {
            Some(key) => self.show_secret_key(&server, &login, &key, options.kit.as_deref()),
            None => Ok(()),
        }
    }

    /// Later it would be too late, because the Secret Key would already be in use.
    fn check_kit(&self, kit: Option<&Path>) -> Result<()> {
        match kit {
            Some(kit) => Ok(check_recovery_kit(&self.folder.join(kit))?),
            None => Ok(()),
        }
    }

    fn show_secret_key(
        &mut self,
        server: &str,
        login: &str,
        key: &SecretString,
        kit: Option<&Path>,
    ) -> Result<()> {
        self.terminal.print("\nYour Secret Key is:\n");
        self.terminal.verbatim(key.expose_secret());
        self.terminal.print(
            "\nYou need it, together with your password, to open the vault in another computer. \
             Without it, nobody who gets the copy of the server can even try passwords. It is not \
             shown again.",
        );
        self.save_kit(server, login, key, kit)?;
        let question = "Have you saved the Secret Key outside this computer?";
        if self.terminal.confirm(question).map_err(Failure::Console)? == Some(true) {
            self.kryv.open()?.secret_key_saved(key)?;
        } else {
            self.note(
                "Save it now, before closing this window. If you lose it, create another with \
                 `kryv account secret-key` while you still have this computer.",
            );
        }
        Ok(())
    }

    fn save_kit(
        &mut self,
        server: &str,
        login: &str,
        key: &SecretString,
        kit: Option<&Path>,
    ) -> Result<()> {
        if let Some(kit) = kit {
            let path = self.folder.join(kit);
            save_recovery_kit(&path, server, login, key)?;
            self.say(&format!(
                "Recovery kit saved to {}. Print it or keep it somewhere else, and delete it from \
                 this computer.",
                path.display()
            ));
        }
        Ok(())
    }

    /// Continues from wherever the change of the vault key is.
    fn new_key(
        &mut self,
        workspace: &mut Workspace,
        proof: NewKeyProof,
        kit: Option<&Path>,
        method: Method,
    ) -> Result<()> {
        let mut status = workspace.account_status()?.ok_or(Error::NotSignedIn)?;
        if status.key_change != Some(KeyChange::Sent) && !status.is_key_changed {
            // This may be the computer that has to accept the key of another one, and does not know yet.
            match self.kryv.look_for_new_key(workspace) {
                Err(Error::Sync(SyncError::Rotated) | Error::PasswordElsewhere) => {}
                result => result?,
            }
            status = workspace.account_status()?.ok_or(Error::NotSignedIn)?;
        }
        if status.is_key_changed && status.key_change != Some(KeyChange::Sent) {
            return self.accept_key(workspace, &status, proof, kit);
        }
        if proof == NewKeyProof::Recovery {
            return Err(Error::KeyNotChanged.into());
        }
        if status.is_password_elsewhere {
            self.note(
                "The password or the Secret Key of the account was changed in another computer. If you go \
                 on, the account will have the password of this computer.",
            );
        }
        if matches!(status.key_change, None | Some(KeyChange::Prepared)) {
            self.check_kit(kit)?;
            self.terminal.print(
                "Everything will be encrypted again with a new key. A computer that you removed keeps \
                 what it had, and cannot read anything that comes later. The password is the one of this \
                 computer. Your other computers will ask for it once, with the new Secret Key.",
            );
            let password = self.ask("Master password: ")?;
            let secrets = self.kryv.prepare_new_key(workspace, &password)?;
            self.terminal.print("\nYour new Secret Key is:\n");
            self.terminal.verbatim(secrets.secret_key.expose_secret());
            self.terminal.print("\nYour new recovery key is:\n");
            self.terminal.verbatim(secrets.recovery_key.expose_secret());
            self.terminal.print(
                "\nThey take the place of the ones that you have when the change ends. Backups made \
                 before keep opening with the previous recovery key.",
            );
            self.save_kit(&status.server, &status.login, &secrets.secret_key, kit)?;
            let question = "Have you saved both outside this computer?";
            if self.terminal.confirm(question).map_err(Failure::Console)? != Some(true) {
                self.terminal.print(
                    "Nothing has changed. Run `kryv account new-key` to see them again and continue, \
                     or `kryv account new-key --cancel` to forget them.",
                );
                return Ok(());
            }
            self.kryv.new_key_saved(workspace)?;
        }
        let report = self.with_recent_sign_in(workspace, method, |context, workspace| {
            context.kryv.finish_new_key(workspace)
        })?;
        self.terminal.print(
            "The key was changed. Use the new Secret Key and the new recovery key from now on. In each \
             of your other computers, run `kryv account new-key`. A backup made now is the first one \
             that opens with the new recovery key.",
        );
        self.describe_sync(&report);
        Ok(())
    }

    /// Receives the key that another computer put in the account.
    fn accept_key(
        &mut self,
        workspace: &mut Workspace,
        status: &AccountStatus,
        proof: NewKeyProof,
        kit: Option<&Path>,
    ) -> Result<()> {
        self.terminal.print(
            "Another computer changed the key of the account. If it was not you, stop: somebody else \
             may be using your account.",
        );
        if proof == NewKeyProof::Recovery {
            self.check_kit(kit)?;
            let text = self.ask("New recovery key: ")?;
            let recovery =
                RecoveryKey::parse(text.expose_secret()).map_err(|_| Error::WrongAccountSecret)?;
            let password = self.ask_new_password()?;
            let (report, key) = self
                .kryv
                .accept_new_key_with_recovery(workspace, &recovery, &password)?;
            self.terminal.print(
                "This computer has the new key. The account and this vault open with the new password.",
            );
            if let Some(key) = key {
                self.show_secret_key(&status.server, &status.login, &key, kit)?;
            }
            self.describe_sync(&report);
            return Ok(());
        }
        let is_without_secret_key = proof == NewKeyProof::PasswordAlone;
        let password = self.ask("Master password of the account: ")?;
        let secret_key = match is_without_secret_key {
            true => None,
            false => {
                let text = self.ask("New Secret Key: ")?;
                let key = SecretKey::parse(text.expose_secret());
                Some(key.map_err(|_| Error::WrongAccountSecret)?)
            }
        };
        let report = self.kryv.accept_new_key(
            workspace,
            &password,
            secret_key.as_ref(),
            is_without_secret_key,
        )?;
        self.terminal.print(
            "This computer has the new key. Its vault opens with the password of the account and with \
             the new recovery key.",
        );
        self.describe_sync(&report);
        Ok(())
    }

    /// Brings the vault of the account here.
    fn join(
        &mut self,
        access: &mut Access,
        needs_secret_key: bool,
        replaces: bool,
        options: &LoginOptions,
    ) -> Result<()> {
        if replaces && !options.replace_vault {
            return Err(Failure::Usage(
                "the account has another vault, and this computer has its own; to put this one \
                 aside and use the one of the account, add `--replace-vault`",
            ));
        }
        // It is what a server would say to give a vault of its own.
        if !needs_secret_key && !options.no_secret_key && !options.recovery_key {
            return Err(Error::UnexpectedlyNoSecretKey.into());
        }
        let proof = if options.recovery_key {
            let text = self.ask("Recovery key: ")?;
            AccountProof::Recovery {
                recovery: RecoveryKey::parse(text.expose_secret())
                    .map_err(|_| Error::WrongAccountSecret)?,
                new_password: self.ask_new_password()?,
            }
        } else {
            let password = self.ask("Master password of the account: ")?;
            let secret_key = match needs_secret_key {
                true => {
                    let text = self.ask("Secret Key: ")?;
                    let key = SecretKey::parse(text.expose_secret());
                    // A typo is a wrong key like any other.
                    Some(key.map_err(|_| Error::WrongAccountSecret)?)
                }
                false => None,
            };
            AccountProof::Password {
                password,
                secret_key,
                is_without_secret_key: options.no_secret_key,
            }
        };
        let (server, login) = (access.server().to_owned(), access.login().to_owned());
        let joined = self.kryv.join(access, &proof, replaces)?;
        if let Some(previous) = joined.previous {
            self.say(&format!(
                "The vault that was here is now {}.",
                previous.display()
            ));
        }
        if let Some(key) = joined.secret_key {
            self.show_secret_key(&server, &login, &key, options.kit.as_deref())?;
        }
        self.terminal.print(
            "This computer now has the vault of your account. To find the folders of its projects, \
             use `kryv project scan FOLDER`, and then `kryv project link NAME` and `kryv pull` in \
             each one.",
        );
        Ok(())
    }

    pub(crate) fn logout(&mut self) -> Result<()> {
        let mut workspace = self.kryv.open()?;
        let is_known = self.kryv.sign_out(&mut workspace)?;
        self.terminal
            .print("Signed out. Your projects are still in this computer.");
        if !is_known {
            self.terminal.warn(
                "The server could not be told, so this computer keeps its place in the account \
                 until you remove it from another one with `kryv devices remove`.",
            );
        }
        Ok(())
    }

    pub(crate) fn synchronize(&mut self, json: bool) -> Result<()> {
        let mut workspace = self.kryv.open()?;
        let report = self.kryv.sync(&mut workspace)?;
        if json {
            self.print_json(&json!({
                "received": report.received,
                "sent": report.sent,
                "conflicts": report.conflicts,
                "replaced": report.replaced,
                "notRestored": report.not_restored,
                "leftOut": report.left_out,
                "full": report.is_full,
                "passwordChangedElsewhere": report.is_password_elsewhere,
            }));
            return Ok(());
        }
        self.describe_sync(&report);
        let status = workspace.account_status()?.ok_or(Error::NotSignedIn)?;
        self.warn_about(&status);
        Ok(())
    }

    fn describe_sync(&mut self, report: &SyncReport) {
        let text = match (report.received, report.sent) {
            (0, 0) => "Everything is up to date.".to_owned(),
            (received, 0) => format!("Received {}.", count(received, "change")),
            (0, sent) => format!("Sent {}.", count(sent, "change")),
            (received, sent) => {
                let received = count(received, "change");
                format!("Received {received} and sent {sent}.")
            }
        };
        self.say(&text);
        if report.replaced > 0 {
            self.note(&format!(
                "{} changed here and in another computer, and the ones of the other computer stay.",
                count(report.replaced, "name or setting")
            ));
        }
        if !report.not_restored.is_empty() {
            self.note(&format!(
                "A change brought back something that was deleted, but the last value of {} is not \
                 known for sure, so it stays deleted. See what there is with `kryv history NAME`.",
                report.not_restored.join(", ")
            ));
        }
        if !report.left_out.is_empty() {
            self.note(&format!(
                "Your plan has no room for {}, so it stays only in this computer. To choose which \
                 ones are synchronized, use `kryv account exclude` and `kryv account include`.",
                report.left_out.join(", ")
            ));
        }
        if report.is_full {
            self.note("The account has no space left, so some changes stay only in this computer.");
        }
        if report.is_password_elsewhere {
            self.note_password_elsewhere();
        }
    }

    fn note_rotation_due(&mut self) {
        self.note(
            "A computer that was removed still has the key of the vault. So that it cannot read \
             anything new, not even with a copy of the server, change it with `kryv account new-key`.",
        );
    }

    /// Says what is left to do about the vault key.
    fn note_key(&mut self, status: &AccountStatus) {
        if status.key_change == Some(KeyChange::Sent) {
            self.note(
                "The change of the key was cut before the server answered. `kryv sync` continues it.",
            );
        } else if status.is_key_changed {
            self.note(
                "Another computer changed the key of the account. To go on synchronizing, run `kryv \
                 account new-key`, with your password and the new Secret Key.",
            );
        } else if status.key_change.is_some() {
            self.note(
                "A change of the key has not ended. Continue it with `kryv account new-key`, or forget \
                 it with `kryv account new-key --cancel`.",
            );
        } else if status.is_rotation_due {
            self.note_rotation_due();
        }
    }

    fn note_password_elsewhere(&mut self) {
        self.note(
            "Another computer changed the password or the Secret Key of the account first. The new \
             password of this computer only opens the vault here, and a Secret Key that you had just \
             created here does not work. To use the password for the account too, run `kryv account \
             secret-key`, which gives you another key.",
        );
    }

    fn warn_about(&mut self, status: &AccountStatus) {
        self.note_key(status);
        for (project, what) in &status.too_large {
            self.note(&format!(
                "{what} in {project} is too large to synchronize, so it stays only in this computer."
            ));
        }
        if status.conflicts > 0 {
            let conflicts = count(status.conflicts, "variable");
            self.note(&format!(
                "{conflicts} changed here and in another computer. See them with `kryv account \
                 conflicts`."
            ));
        }
    }

    pub(crate) fn devices(&mut self, command: Option<DevicesCommand>) -> Result<()> {
        let mut workspace = self.kryv.open()?;
        let devices = self.kryv.devices(&mut workspace)?;
        match command.unwrap_or(DevicesCommand::List { json: false }) {
            DevicesCommand::List { json: true } => {
                let devices = devices.iter().map(|it| {
                    json!({
                        "id": hex(&it.id),
                        "name": it.name,
                        "created": it.created,
                        "seen": it.seen,
                        "current": it.is_current,
                    })
                });
                self.print_json(&Value::from(devices.collect::<Vec<_>>()));
            }
            DevicesCommand::List { json: false } => {
                for device in devices {
                    let state = match device.is_current {
                        true => "this computer".to_owned(),
                        false => format!("last used on {}", date(device.seen)),
                    };
                    let id = short(&device.id);
                    self.say(&format!("{} [{id}]  {state}", device.name));
                }
            }
            DevicesCommand::Remove {
                device,
                yes,
                method,
            } => {
                let wanted = device.to_lowercase();
                let found: Vec<_> = devices
                    .into_iter()
                    .filter(|it| it.name == device || hex(&it.id).starts_with(&wanted))
                    .collect();
                let [device] = found.as_slice() else {
                    return Err(Failure::Usage(match found.is_empty() {
                        true => "no computer has that name or id; see them with `kryv devices`",
                        false => "several computers match; use the start of the id",
                    }));
                };
                if device.is_current {
                    return Err(Failure::Usage("to remove this computer, use `kryv logout`"));
                }
                let question = format!("Remove {} from the account?", device.name);
                self.confirm(&question, yes)?;
                self.with_recent_sign_in(&mut workspace, method, |context, workspace| {
                    context.kryv.revoke_device(workspace, &device.id)
                })?;
                self.say(&format!(
                    "Removed {}. It cannot synchronize any more, but it keeps the copy of the vault \
                     that it had. If it was stolen, change the values of your variables, look for \
                     passkeys that are not yours with `kryv account sign-in`, and create new recovery \
                     codes.",
                    device.name
                ));
                self.note_rotation_due();
            }
        }
        Ok(())
    }

    /// Does something that the server only accepts right after signing in.
    fn with_recent_sign_in<T>(
        &mut self,
        workspace: &mut Workspace,
        method: Method,
        action: impl Fn(&Self, &mut Workspace) -> kryv_core::Result<T>,
    ) -> Result<T> {
        match action(self, workspace) {
            Err(Error::Sync(SyncError::SignInAgain)) => {}
            result => return Ok(result?),
        }
        self.terminal
            .print("The server needs to know that it is really you.");
        let name = computer_name();
        let sign_in = self.kryv.sign_in_again(workspace, method.into(), &name)?;
        let access = self.finish_in_browser(sign_in)?;
        self.kryv.reconnect(workspace, access)?;
        Ok(action(self, workspace)?)
    }

    pub(crate) fn account(&mut self, command: Option<AccountCommand>) -> Result<()> {
        let mut workspace = self.kryv.open()?;
        match command.unwrap_or(AccountCommand::Show { json: false }) {
            AccountCommand::Show { json } => {
                let status = workspace.account_status()?.ok_or(Error::NotSignedIn)?;
                if json {
                    self.print_json(&status_json(&status));
                } else {
                    self.show_account(&status);
                }
            }
            AccountCommand::SignIn { command } => {
                self.ways_in(&mut workspace, command.unwrap_or(SignInCommand::List))?;
            }
            AccountCommand::SecretKey { off, kit } => {
                let status = workspace.account_status()?.ok_or(Error::NotSignedIn)?;
                self.check_kit(kit.as_deref())?;
                let password = self.ask("Master password: ")?;
                let changed = self
                    .kryv
                    .change_secret_key(&mut workspace, &password, !off)?;
                match changed {
                    Some(key) => {
                        self.terminal.print(
                            "The account now uses the password of this computer and a new Secret \
                             Key. The previous ones do not open it any more.",
                        );
                        let (server, login) = (&status.server, &status.login);
                        self.show_secret_key(server, login, &key, kit.as_deref())?;
                    }
                    None => self.terminal.print(
                        "The account now opens with the password of this computer alone. Whoever \
                         gets the copy of the server can try passwords, so keep it long.",
                    ),
                }
            }
            AccountCommand::NewKey { cancel: true, .. } => {
                let status = workspace.account_status()?.ok_or(Error::NotSignedIn)?;
                if status.key_change.is_none() {
                    return Err(Failure::Usage("there is no change of the key to cancel"));
                }
                self.kryv.cancel_new_key(&mut workspace)?;
                self.terminal.print(
                    "Nothing has changed. The new Secret Key and the new recovery key are not valid, \
                     so throw them away and keep the ones that you had.",
                );
            }
            AccountCommand::NewKey {
                no_secret_key,
                recovery_key,
                kit,
                method,
                ..
            } => {
                let proof = match (recovery_key, no_secret_key) {
                    (true, _) => NewKeyProof::Recovery,
                    (_, true) => NewKeyProof::PasswordAlone,
                    _ => NewKeyProof::SecretKey,
                };
                self.new_key(&mut workspace, proof, kit.as_deref(), method)?;
            }
            AccountCommand::Include { project } => {
                let project = workspace.find_project(&project)?;
                workspace.set_project_synced(project.id, true)?;
                let text = format!(
                    "{} will be synchronized. Next: `kryv sync`.",
                    label(&project)
                );
                self.say(&text);
            }
            AccountCommand::Exclude { project } => {
                let project = workspace.find_project(&project)?;
                workspace.set_project_synced(project.id, false)?;
                self.say(&format!(
                    "{} stays in each computer that has it, and `kryv sync` will remove it from the \
                     server.",
                    label(&project)
                ));
            }
            AccountCommand::Conflicts { values, json } => {
                self.conflicts(&mut workspace, values, json)?;
            }
            AccountCommand::Resolve { variable, keep } => {
                let wanted = variable.to_lowercase();
                let conflicts = workspace.conflicts()?;
                let mut found = conflicts
                    .into_iter()
                    .filter(|it| it.id.to_string().starts_with(&wanted));
                let (Some(conflict), None) = (found.next(), found.next()) else {
                    return Err(Failure::Usage(
                        "no conflict has that id; see them with `kryv account conflicts`",
                    ));
                };
                workspace.resolve_conflict(conflict.id, keep == Side::Mine)?;
                self.say(&format!(
                    "{} in {} has the value of {}. The other one is in `kryv history {}`.",
                    conflict.theirs.key,
                    conflict.project,
                    match keep {
                        Side::Mine => "this computer",
                        Side::Theirs => "the other computer",
                    },
                    conflict.theirs.key
                ));
            }
            AccountCommand::Delete { yes, method } => {
                let status = workspace.account_status()?.ok_or(Error::NotSignedIn)?;
                let question = format!(
                    "Delete the account of {} on {}, with everything that the server has? Your \
                     projects stay in the computers that have them.",
                    status.login, status.server
                );
                self.confirm(&question, yes)?;
                self.with_recent_sign_in(&mut workspace, method, |context, workspace| {
                    context.kryv.delete_account(workspace)
                })?;
                self.terminal
                    .print("Account deleted. Your projects are still in this computer.");
            }
        }
        Ok(())
    }

    fn ways_in(&mut self, workspace: &mut Workspace, command: SignInCommand) -> Result<()> {
        match command {
            SignInCommand::List => {
                let ways = self.kryv.ways_in(workspace)?;
                self.terminal.print(match ways.has_github {
                    true => "GitHub",
                    false => "GitHub is disconnected",
                });
                for passkey in &ways.passkeys {
                    let (id, added) = (short(&passkey.id), date(passkey.created));
                    self.say(&format!(
                        "{} [{id}]  passkey, added on {added}",
                        passkey.name
                    ));
                }
                let codes = count(ways.recovery_codes as usize, "recovery code");
                self.say(&format!("{codes} left"));
            }
            SignInCommand::AddPasskey { name, method } => {
                let page = self.with_recent_sign_in(workspace, method, |context, workspace| {
                    context.kryv.add_passkey(workspace, &name)
                })?;
                self.browse(&page, ", which works once");
            }
            SignInCommand::RemovePasskey { passkey, method } => {
                let wanted = passkey.to_lowercase();
                let passkeys = self.kryv.ways_in(workspace)?.passkeys;
                let mut found = passkeys
                    .into_iter()
                    .filter(|it| it.name == passkey || hex(&it.id).starts_with(&wanted));
                let (Some(passkey), None) = (found.next(), found.next()) else {
                    return Err(Failure::Usage(
                        "use the name or the start of the id of one passkey; see them with `kryv \
                         account sign-in`",
                    ));
                };
                self.with_recent_sign_in(workspace, method, |context, workspace| {
                    context.kryv.remove_passkey(workspace, &passkey.id)
                })?;
                self.say(&format!("Removed {}.", passkey.name));
            }
            SignInCommand::RecoveryCodes { method } => {
                let codes = self.with_recent_sign_in(workspace, method, |context, workspace| {
                    context.kryv.create_recovery_codes(workspace)
                })?;
                for code in codes {
                    self.terminal.verbatim(code.expose_secret());
                }
                self.say(
                    "Each one signs in once, and they are not shown again. The previous ones stop \
                     working. They do not open the vault: for that you still need your password.",
                );
            }
            SignInCommand::DisconnectGithub { method } => {
                self.with_recent_sign_in(workspace, method, |context, workspace| {
                    context.kryv.disconnect_github(workspace)
                })?;
                self.terminal
                    .print("GitHub does not sign in to this account any more.");
            }
        }
        Ok(())
    }

    fn show_account(&mut self, status: &AccountStatus) {
        self.say(&format!("{} on {}", status.login, status.server));
        if !status.is_signed_in {
            self.say("  This computer is signed out. Use `kryv login` to continue.");
        }
        let plan = &status.entitlements;
        self.say(&format!(
            "  Plan: {}, with {} and {}, and previous values for {}",
            plan_name(plan.plan),
            amount(plan.projects, "project"),
            amount(plan.devices, "computer"),
            amount(plan.history_days, "day"),
        ));
        self.say(match status.has_secret_key {
            true => "  Secret Key: on",
            false => "  Secret Key: off",
        });
        if status.is_key_unsaved {
            self.note(
                "You have not said that you saved the Secret Key of this account. If you do not have \
                 it, create another with `kryv account secret-key`.",
            );
        }
        if status.is_password_elsewhere {
            self.note_password_elsewhere();
        }
        self.say(&match status.last_sync {
            Some(at) => format!("  Last synchronization: {}", date(at)),
            None => "  Not synchronized yet".to_owned(),
        });
        if let Some((at, is_here)) = status.last_change {
            let place = match is_here {
                true => "this computer",
                false => "another computer",
            };
            self.say(&format!("  Last change: {}, in {place}", date(at)));
        }
        if status.is_password_pending {
            self.say("  The new password has not reached the server yet");
        }
        self.say("Projects:");
        for (_, name, state) in &status.projects {
            let state = match state {
                ProjectSync::Synced => "synchronized",
                ProjectSync::Pending => "has changes to send",
                ProjectSync::New => "only in this computer, not sent yet",
                ProjectSync::Excluded => "only in this computer, because you chose it",
            };
            self.say(&format!("  {name}: {state}"));
        }
        self.warn_about(status);
    }

    fn conflicts(&mut self, workspace: &mut Workspace, values: bool, json: bool) -> Result<()> {
        let conflicts = workspace.conflicts()?;
        if json {
            let conflicts = conflicts.iter().map(|it| {
                let mut value = json!({
                    "id": it.id.to_string(),
                    "project": it.project,
                    "file": it.file,
                    "key": it.theirs.key,
                    "found": it.found_at,
                });
                if values {
                    value["mine"] = it.mine.value.expose_secret().into();
                    value["theirs"] = it.theirs.value.expose_secret().into();
                }
                value
            });
            self.print_json(&Value::from(conflicts.collect::<Vec<_>>()));
            return Ok(());
        }
        if conflicts.is_empty() {
            self.terminal.print("No conflicts.");
            return Ok(());
        }
        for conflict in &conflicts {
            let id: String = conflict.id.to_string().chars().take(SHORT_ID).collect();
            self.say(&format!(
                "[{id}] {} in {} of {}, found on {}",
                conflict.theirs.key,
                conflict.file,
                conflict.project,
                date(conflict.found_at)
            ));
            if conflict.mine.key != conflict.theirs.key {
                self.say(&format!("  here it was called {}", conflict.mine.key));
            }
            if values {
                self.show(&format!(
                    "  this computer:  {}",
                    conflict.mine.value.expose_secret()
                ));
                self.show(&format!(
                    "  other computer: {}",
                    conflict.theirs.value.expose_secret()
                ));
            }
        }
        self.terminal.print(
            "The value of the other computer is in use. Choose with `kryv account resolve ID --keep \
             mine` or `--keep theirs`.",
        );
        Ok(())
    }
}

fn status_json(status: &AccountStatus) -> Value {
    let limit = |limit: Limit| match limit {
        Limit::Unlimited => Value::Null,
        Limit::AtMost(most) => most.into(),
    };
    let projects = status.projects.iter().map(|(id, name, state)| {
        let state = match state {
            ProjectSync::Synced => "synced",
            ProjectSync::Pending => "pending",
            ProjectSync::New => "new",
            ProjectSync::Excluded => "excluded",
        };
        json!({ "id": id.to_string(), "name": name, "state": state })
    });
    json!({
        "server": status.server,
        "login": status.login,
        "signedIn": status.is_signed_in,
        "secretKey": status.has_secret_key,
        "secretKeyUnsaved": status.is_key_unsaved,
        "passwordChangedElsewhere": status.is_password_elsewhere,
        "keyChangedElsewhere": status.is_key_changed,
        "keyChangeDue": status.is_rotation_due,
        "keyChange": status.key_change.map(|change| match change {
            KeyChange::Prepared => "prepared",
            KeyChange::Saved => "saved",
            KeyChange::Sent => "sent",
        }),
        "plan": plan_name(status.entitlements.plan),
        "limits": {
            "projects": limit(status.entitlements.projects),
            "devices": limit(status.entitlements.devices),
            "historyDays": limit(status.entitlements.history_days),
        },
        "lastSync": status.last_sync,
        "pending": status.pending,
        "conflicts": status.conflicts,
        "projects": projects.collect::<Vec<_>>(),
    })
}

fn plan_name(plan: Plan) -> &'static str {
    match plan {
        Plan::Local => "local",
        Plan::Free => "free",
        Plan::Paid => "pro",
    }
}

fn amount(limit: Limit, noun: &str) -> String {
    match limit {
        Limit::Unlimited => format!("any number of {noun}s"),
        Limit::AtMost(most) => count(most as usize, noun),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn short(id: &[u8]) -> String {
    hex(&id[..SHORT_ID / 2])
}

fn computer_name() -> String {
    let variable = if cfg!(windows) {
        "COMPUTERNAME"
    } else {
        "HOSTNAME"
    };
    env::var(variable).unwrap_or_default()
}
