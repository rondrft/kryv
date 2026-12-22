//! Compares the variables of a project with what its `.env.example` documents.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use kryv_inject::{Document, Issue, descriptions, read_example, rules};
use kryv_vault::ProjectId;
use secrecy::ExposeSecret;

use crate::sync::Stored;
use crate::{Result, Workspace};

/// How the env files of a folder compare with the example next to them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExampleReport {
    /// Folder relative to the project, empty for the project itself.
    pub folder: String,
    /// Names that the example has and no env file of the folder does. Those marked `@optional`
    /// are left out.
    pub missing: Vec<String>,
    /// Names that the example does not have.
    pub extra: Vec<String>,
    /// Names that the example has without saying what they are for, and which have no
    /// description in the vault either.
    pub undocumented: Vec<String>,
    /// Values that break a rule of the example.
    pub invalid: Vec<Invalid>,
}

impl ExampleReport {
    /// Whether there is nothing to say.
    pub fn is_empty(&self) -> bool {
        self.missing.is_empty()
            && self.extra.is_empty()
            && self.undocumented.is_empty()
            && self.invalid.is_empty()
    }
}

/// A value that breaks a rule of the example.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid {
    /// File of the variable. Nothing if no file has it.
    pub file: Option<String>,
    /// Its name.
    pub key: String,
    /// What is wrong.
    pub issue: Issue,
}

impl Workspace {
    /// Compares what the vault has with the example files of the folder. A folder without an example
    /// has no report.
    pub fn check_example(
        &mut self,
        folder: &Path,
        project: ProjectId,
    ) -> Result<Vec<ExampleReport>> {
        Ok(reports(folder, &self.stored_files(project)?))
    }
}

pub(crate) fn reports(folder: &Path, stored: &[Stored]) -> Vec<ExampleReport> {
    let mut groups: BTreeMap<&str, Vec<&Stored>> = BTreeMap::new();
    for file in stored {
        let path = file.file.data.path.as_str();
        let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent);
        groups.entry(parent).or_default().push(file);
    }
    let reports = groups.into_iter().filter_map(|(parent, files)| {
        let example = read_example(folder, &files.first()?.file.data.path)?;
        Some(report(parent, &files, &example))
    });
    reports.collect()
}

fn report(folder: &str, files: &[&Stored], example: &Document) -> ExampleReport {
    let rules = rules(example);
    let described = descriptions(example);
    let documented: BTreeSet<&str> = example.entries().map(|entry| entry.key()).collect();
    let variables = || {
        let variables = files
            .iter()
            .flat_map(|file| file.variables.iter().map(move |it| (file, it)));
        variables.map(|(file, variable)| (&file.file.data.path, &variable.data))
    };
    let known: BTreeSet<&str> = variables().map(|(_, data)| data.key.as_str()).collect();
    let owned = |keys: BTreeSet<&str>| keys.into_iter().map(str::to_owned).collect::<Vec<_>>();

    let is_required = |key: &str| rules.get(key).and_then(|rule| rule.is_required);
    let (required, missing) = documented
        .difference(&known)
        .filter(|key| is_required(key) != Some(false))
        .partition::<BTreeSet<&str>, _>(|key| is_required(key) == Some(true));
    let undocumented = variables()
        .filter(|(_, data)| data.description.is_none())
        .map(|(_, data)| data.key.as_str())
        .filter(|key| documented.contains(key) && !described.contains_key(*key));

    let mut invalid: Vec<Invalid> = Vec::new();
    for key in &required {
        invalid.push(Invalid {
            file: None,
            key: (*key).to_owned(),
            issue: Issue::Required,
        });
    }
    for (file, data) in variables() {
        let rule = rules.get(&data.key);
        if let Some(issue) = rule.and_then(|rule| rule.check(data.value.expose_secret())) {
            invalid.push(Invalid {
                file: Some(file.clone()),
                key: data.key.clone(),
                issue,
            });
        }
    }
    ExampleReport {
        folder: folder.to_owned(),
        missing: owned(missing.into_iter().chain(required).collect()),
        extra: owned(known.difference(&documented).copied().collect()),
        undocumented: owned(undocumented.collect()),
        invalid,
    }
}
