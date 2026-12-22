//! Previous values of a variable.

use kryv_vault::{Error as VaultError, ProjectId, VariableData, VariableId, VersionId};
use secrecy::{ExposeSecret, SecretString};

use crate::edit::{Edit, EditKind};
use crate::sync::{DEFAULT_FILES, same_name};
use crate::{Error, Result, Workspace};

/// A variable, deleted or not, as found by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundVariable {
    /// Its id.
    pub id: VariableId,
    /// Revision, which a change has to name.
    pub rev: u32,
    /// Its name.
    pub key: String,
    /// Its file.
    pub file: String,
    /// When it was deleted, in Unix milliseconds.
    pub deleted_at: Option<i64>,
}

/// A value that a variable had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version {
    /// Its id.
    pub id: VersionId,
    /// Until when the variable had it, in Unix milliseconds.
    pub until: i64,
}

impl Workspace {
    /// Finds a variable by name in a file or, without one, in `.env.local` and then `.env`, which
    /// is the one that a program would get. Finds a deleted one only if there is no other.
    pub fn find_variable(
        &mut self,
        project: ProjectId,
        file: Option<&str>,
        key: &str,
    ) -> Result<FoundVariable> {
        let files = self.vault.env_files().list(project)?;
        let names: Vec<&str> = match file {
            Some(file) => vec![file],
            None => DEFAULT_FILES.iter().rev().copied().collect(),
        };
        let files: Vec<_> = names
            .iter()
            .filter_map(|name| files.iter().find(|file| same_name(&file.data.path, name)))
            .collect();
        if files.is_empty() {
            return Err(Error::FileNotInVault(names[names.len() - 1].to_owned()));
        }
        for file in &files {
            let variables = self.vault.variables().list(file.id)?;
            if let Some(found) = variables.into_iter().find(|it| it.data.key == key) {
                return Ok(FoundVariable {
                    id: found.id,
                    rev: found.rev,
                    key: found.data.key,
                    file: file.data.path.clone(),
                    deleted_at: None,
                });
            }
        }
        for file in &files {
            let deleted = self.vault.variables().list_deleted(file.id)?.into_iter();
            let last = deleted
                .filter(|it| it.key == key)
                .max_by_key(|it| it.deleted_at);
            if let Some(found) = last {
                return Ok(FoundVariable {
                    id: found.id,
                    rev: found.rev,
                    key: found.key,
                    file: file.data.path.clone(),
                    deleted_at: Some(found.deleted_at),
                });
            }
        }
        Err(Error::VariableNotFound(key.to_owned()))
    }

    /// Lists the previous values of a variable, from new to old, without the values.
    pub fn history(&mut self, id: VariableId) -> Result<Vec<Version>> {
        let history = self.vault.variables().history(id)?.into_iter();
        Ok(history
            .map(|version| Version {
                id: version.id,
                until: version.changed_at,
            })
            .collect())
    }

    /// Returns one previous value, for the user to see.
    pub fn reveal_version(&mut self, id: VariableId, version: VersionId) -> Result<SecretString> {
        let history = self.vault.variables().history(id)?.into_iter();
        let mut found = history.filter(|old| old.id == version);
        Ok(found.next().ok_or(VaultError::NotFound)?.value)
    }

    /// Gives a variable a value that it had, and brings it back if it was deleted. The current value
    /// goes to the history. Fails if the variable is not at `rev` any more. Returns nothing if it
    /// already has that value.
    pub fn restore_version(
        &mut self,
        id: VariableId,
        rev: u32,
        version: VersionId,
    ) -> Result<Option<Edit>> {
        self.edit(|vault| {
            let current = match vault.variables().get(id) {
                Ok(current) => Some(current),
                Err(VaultError::NotFound) => None,
                Err(error) => return Err(error.into()),
            };
            if let Some(current) = &current {
                let history = vault.variables().history(id)?;
                let old = history.iter().find(|old| old.id == version);
                let old = old.ok_or(VaultError::NotFound)?;
                if old.value.expose_secret() == current.data.value.expose_secret() {
                    return Ok(None);
                }
            }
            let variable = vault.variables().restore(id, rev, version)?;
            let VariableData { key, .. } = &variable.data;
            let same_key = vault.variables().list(variable.env_file_id)?.into_iter();
            if same_key.filter(|other| other.data.key == *key).count() > 1 {
                return Err(Error::DuplicateVariable(key.clone()));
            }
            let kind = match current {
                Some(current) => EditKind::replaced(vault, id, current.data.description)?,
                None => EditKind::Added,
            };
            Ok(Some((variable, kind)))
        })
    }
}
