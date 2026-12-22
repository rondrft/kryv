//! Compares the variables of two environments by name. Values are only looked at to know whether
//! they are the same.

use std::collections::BTreeSet;

use kryv_vault::{EnvFileId, ProjectId, VariableId};
use secrecy::ExposeSecret;

use crate::{Result, Workspace};

/// A set of variables: files of a project, where later ones win, as in [`Workspace::variables`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Environment {
    /// The project.
    pub project: ProjectId,
    /// Its files. With none, `.env` and then `.env.local`.
    pub files: Vec<String>,
}

/// A variable that is not the same in both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    /// Its name.
    pub key: String,
    /// The one of the first environment, if it has it.
    pub left: Option<VariableId>,
    /// The one of the second environment, if it has it.
    pub right: Option<VariableId>,
}

/// How two environments compare.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Comparison {
    /// Names with the same value in both.
    pub same: Vec<String>,
    /// Everything else, by name.
    pub differences: Vec<Difference>,
}

impl Workspace {
    /// The environment that a single file is.
    pub fn environment(&mut self, file: EnvFileId) -> Result<Environment> {
        let file = self.vault.env_files().get(file)?;
        Ok(Environment {
            project: file.project_id,
            files: vec![file.data.path],
        })
    }

    /// Compares two environments, of one project or of two.
    pub fn compare(&mut self, left: &Environment, right: &Environment) -> Result<Comparison> {
        let left = self.merged(left.project, &left.files)?;
        let right = self.merged(right.project, &right.files)?;
        let keys: BTreeSet<&String> = left.keys().chain(right.keys()).collect();
        let mut comparison = Comparison::default();
        for key in keys {
            let pair = (left.get(key), right.get(key));
            if let (Some(left), Some(right)) = pair
                && left.data.value.expose_secret() == right.data.value.expose_secret()
            {
                comparison.same.push(key.clone());
            } else {
                comparison.differences.push(Difference {
                    key: key.clone(),
                    left: pair.0.map(|variable| variable.id),
                    right: pair.1.map(|variable| variable.id),
                });
            }
        }
        Ok(comparison)
    }
}
