//! Changes to single variables. They only touch the vault: the file on disk gets them with the next
//! [`Workspace::pull`].

use kryv_vault::{EnvFileId, ProjectId, Variable, VariableData, VariableId, Vault, VersionId};
use secrecy::{ExposeSecret, SecretString};

use crate::sync::stored_files;
use crate::{Error, Result, Workspace};

/// A change to one variable, with what is needed to undo it. Holds no values: they stay encrypted
/// in the history of the variable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// Project of the variable.
    pub project: ProjectId,
    /// Name of the variable.
    pub key: String,
    /// What was done.
    pub kind: EditKind,
    variable: VariableId,
    /// Revision that the change left.
    rev: u32,
}

/// What an [`Edit`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditKind {
    /// The variable is new.
    Added,
    /// The value, the description or both are different.
    Changed(Previous),
    /// The variable was deleted.
    Deleted(Deleted),
}

/// What a variable had before a change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Previous {
    /// Where the history has the previous value, if it changed.
    value: Option<VersionId>,
    description: Option<String>,
}

/// Where the history has the value of a deleted variable. Others can arrive later from another
/// computer, and look newer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deleted(VersionId);

impl EditKind {
    /// A change of the value that has just been made, with the description that there was.
    pub(crate) fn replaced(
        vault: &mut Vault,
        id: VariableId,
        description: Option<String>,
    ) -> Result<Self> {
        Ok(Self::Changed(Previous {
            value: last_version(vault, id)?,
            description,
        }))
    }
}

impl Workspace {
    /// Adds a variable to an env file that is already in the vault. Fails if the file has one with
    /// that name.
    pub fn add_variable(
        &mut self,
        file: EnvFileId,
        key: &str,
        value: &SecretString,
        description: &str,
    ) -> Result<Edit> {
        self.edit(|vault| {
            let known = vault.variables().list(file)?;
            if known.iter().any(|variable| variable.data.key == key) {
                return Err(Error::DuplicateVariable(key.to_owned()));
            }
            let data = VariableData {
                key: key.to_owned(),
                value: value.clone(),
                description: clean(description),
                is_secret: true,
            };
            let variable = vault.variables().create(file, data)?;
            Ok(Some((variable, EditKind::Added)))
        })?
        .ok_or(Error::ChangedMeanwhile)
    }

    /// Changes the value, the description or both, and keeps the previous value in the history. An
    /// empty description removes it. Fails if the variable is not at `rev` any more, because the
    /// user did not see its contents. Returns nothing if everything was already like that.
    pub fn edit_variable(
        &mut self,
        id: VariableId,
        rev: u32,
        value: Option<&SecretString>,
        description: Option<&str>,
    ) -> Result<Option<Edit>> {
        self.edit(|vault| {
            let Variable {
                rev: current,
                data: old,
                ..
            } = vault.variables().get(id)?;
            if current != rev {
                return Err(Error::ChangedMeanwhile);
            }
            let new = VariableData {
                value: value.unwrap_or(&old.value).clone(),
                description: description.map_or_else(|| old.description.clone(), clean),
                ..old.clone()
            };
            let is_same_value = new.value.expose_secret() == old.value.expose_secret();
            if is_same_value && new.description == old.description {
                return Ok(None);
            }
            let variable = vault.variables().update(id, rev, new)?;
            let previous = Previous {
                value: if is_same_value {
                    None
                } else {
                    last_version(vault, id)?
                },
                description: old.description,
            };
            Ok(Some((variable, EditKind::Changed(previous))))
        })
    }

    /// Deletes a variable that is still at `rev`. Its value stays in the history.
    pub fn delete_variable(&mut self, id: VariableId, rev: u32) -> Result<Edit> {
        self.edit(|vault| {
            let variable = vault.variables().get(id)?;
            vault.variables().delete(id, rev)?;
            let variable = Variable {
                rev: rev + 1,
                ..variable
            };
            let value = last_version(vault, id)?.ok_or(kryv_vault::Error::NotFound)?;
            Ok(Some((variable, EditKind::Deleted(Deleted(value)))))
        })?
        .ok_or(Error::ChangedMeanwhile)
    }

    /// Undoes an edit, as one more revision. Fails if the variable changed after it.
    pub fn undo(&mut self, edit: &Edit) -> Result<()> {
        self.edit(|vault| {
            let id = edit.variable;
            let variable = match &edit.kind {
                EditKind::Added => {
                    let variable = vault.variables().get(id)?;
                    vault.variables().delete(id, edit.rev)?;
                    variable
                }
                EditKind::Changed(previous) => {
                    let current = vault.variables().get(id)?.data;
                    let value = match previous.value {
                        None => current.value.clone(),
                        Some(version) => {
                            let history = vault.variables().history(id)?;
                            let old = history.into_iter().find(|old| old.id == version);
                            old.ok_or(kryv_vault::Error::NotFound)?.value
                        }
                    };
                    let data = VariableData {
                        value,
                        description: previous.description.clone(),
                        ..current
                    };
                    vault.variables().update(id, edit.rev, data)?
                }
                EditKind::Deleted(Deleted(value)) => {
                    let variable = vault.variables().restore(id, edit.rev, *value)?;
                    let file = variable.env_file_id;
                    let same_key = vault.variables().list(file)?.into_iter();
                    if same_key.filter(|other| other.data.key == edit.key).count() > 1 {
                        return Err(Error::DuplicateVariable(edit.key.clone()));
                    }
                    variable
                }
            };
            // Nobody undoes an undo, so what this returns does not matter.
            Ok(Some((variable, EditKind::Added)))
        })?;
        Ok(())
    }

    /// Makes a change and checks that the file can still be written, or changes nothing.
    pub(crate) fn edit(
        &mut self,
        change: impl FnOnce(&mut Vault) -> Result<Option<(Variable, EditKind)>>,
    ) -> Result<Option<Edit>> {
        let device = self.device;
        self.vault.atomically(|vault| {
            let Some((variable, kind)) = change(vault)? else {
                return Ok(None);
            };
            let project = vault.env_files().get(variable.env_file_id)?.project_id;
            let stored = stored_files(vault, project, device)?;
            let stored = stored.iter().find(|it| it.file.id == variable.env_file_id);
            stored.ok_or(kryv_vault::Error::NotFound)?.render()?;
            Ok(Some(Edit {
                project,
                key: variable.data.key,
                kind,
                variable: variable.id,
                rev: variable.rev,
            }))
        })
    }
}

/// The value that a variable had before the last change.
fn last_version(vault: &mut Vault, id: VariableId) -> Result<Option<VersionId>> {
    let history = vault.variables().history(id)?;
    Ok(history.first().map(|version| version.id))
}

/// Descriptions become a comment of one line when the file is written.
fn clean(description: &str) -> Option<String> {
    let text = description.replace(|c: char| c.is_control(), " ");
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}
