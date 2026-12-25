//! A report for whoever has to find out what goes wrong. It never has names, values, paths or accounts: it is not a text
//! with some parts removed, but is made only of fixed texts and of numbers.

use std::error::Error as _;
use std::fmt::Write as _;
use std::path::Path;
use std::{fs, io};

use kryv_vault::Error as VaultError;

use crate::{Check, Error, Kryv, Level, Result, Workspace};

impl Kryv {
    /// Writes the report about `checks`, which [`diagnose`](Self::diagnose) returns. `facts` are about the
    /// program, and must not have anything of the user either.
    pub fn report(&self, checks: &[Check], facts: &[(&'static str, String)]) -> String {
        let mut text = String::from(
            "Kryv diagnostic report\nIt has no values, no names, no folders and no accounts.\n\n",
        );
        let mut line = |name: &str, value: &str| {
            let _ = writeln!(text, "{name}: {value}");
        };
        line("Version", env!("CARGO_PKG_VERSION"));
        line("System", &kryv_platform::system_version());
        for (name, value) in facts {
            line(name, value);
        }
        line("Vault file", &size(&self.home().join("vault.db")));
        line(
            "Changes not merged yet",
            &size(&self.home().join("vault.db-wal")),
        );
        match self.peek() {
            Ok((mut workspace, _)) => match numbers(&mut workspace) {
                Ok(numbers) => {
                    for (name, number) in numbers {
                        line(name, &number.to_string());
                    }
                }
                Err(error) => line("Contents", &describe(&error)),
            },
            Err(error) => line("Contents", &describe(&error)),
        }
        text.push('\n');
        for check in checks {
            let level = match check.level {
                Level::Good => "ok",
                Level::Note => "note",
                Level::Problem => "problem",
            };
            let _ = write!(text, "{}: {level}", check.name);
            if let Some(cause) = check.cause {
                let _ = write!(text, " ({cause})");
            }
            text.push('\n');
        }
        text
    }
}

fn size(path: &Path) -> String {
    match fs::metadata(path) {
        Ok(found) => format!("{} KiB", found.len().div_ceil(1024)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => "none".to_owned(),
        Err(error) => system_error(&error),
    }
}

fn numbers(workspace: &mut Workspace) -> Result<Vec<(&'static str, usize)>> {
    let summaries = workspace.summaries()?;
    let largest = summaries.iter().map(|summary| summary.variables).max();
    let account = workspace.account_status()?;
    let conflicts = match account {
        Some(_) => workspace.conflicts()?.len(),
        None => 0,
    };
    Ok(vec![
        ("Projects", summaries.len()),
        (
            "Projects with a folder here",
            summaries.iter().filter(|it| it.folder.is_some()).count(),
        ),
        ("Files", summaries.iter().map(|it| it.files.len()).sum()),
        ("Variables", summaries.iter().map(|it| it.variables).sum()),
        ("Variables of the largest project", largest.unwrap_or(0)),
        ("Has an account", usize::from(account.is_some())),
        (
            "Can synchronize now",
            usize::from(account.is_some_and(|it| it.is_signed_in)),
        ),
        ("Variables to decide", conflicts),
    ])
}

/// What failed, without the text of the error, which can have a name or a path.
fn describe(error: &Error) -> String {
    let kind = match error {
        Error::NoVault => "there is no vault",
        Error::Locked | Error::SessionExpired => "locked",
        Error::OtherComputer => "the data folder comes from another computer",
        Error::Vault(error) => match error {
            VaultError::NotAVault => "the file is not a vault",
            VaultError::UnsupportedVersion => "the vault needs a newer version",
            VaultError::Integrity { .. } => "a record was modified or is corrupt",
            VaultError::KeyChanged => "the vault key was changed",
            VaultError::Database(_) => "database error",
            VaultError::Crypto(_) => "cryptographic error",
            VaultError::Io(_) => "cannot access the vault file",
            _ => "another failure of the vault",
        },
        Error::Io(_) => "file error",
        _ => "another failure",
    };
    let mut source = error.source();
    while let Some(error) = source {
        if let Some(error) = error.downcast_ref::<io::Error>() {
            return format!("{kind}, {}", system_error(error));
        }
        source = error.source();
    }
    kind.to_owned()
}

fn system_error(error: &io::Error) -> String {
    match error.raw_os_error() {
        Some(code) => format!("error {code} of the system"),
        None => format!("{:?}", error.kind()),
    }
}
