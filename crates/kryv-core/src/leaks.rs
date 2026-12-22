//! Looks for the values of a project in what its repository has: the files that git tracks and every
//! version of every file in the history.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use kryv_inject::{Scanner, read_example};
use kryv_project::{exists, git};
use kryv_vault::ProjectId;
use secrecy::{ExposeSecret, SecretString};

use crate::{Error, Result, Workspace};

/// A value of the vault that the repository has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leak {
    /// Env file of the variable.
    pub file: String,
    /// Its name.
    pub key: String,
    /// File of the repository, from its root.
    pub path: String,
    /// Whether the version of the file that git tracks now has it. Otherwise only the history does.
    pub is_tracked: bool,
    /// The first commit that has it, and its date. Nothing if it was never committed.
    pub commit: Option<(String, String)>,
}

/// What a search found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LeakReport {
    /// Values that the repository has.
    pub leaks: Vec<Leak>,
    /// Names of the variables that were not searched for, because their values are too short or too
    /// common for a match to mean anything, or are in the example file.
    pub skipped: Vec<String>,
    /// How many versions of files were read.
    pub versions: usize,
    /// Whether the clone lacks part of the history, which was not searched.
    pub is_incomplete: bool,
}

/// A search that is ready to run. It holds no values, so the vault does not have to stay open.
pub struct LeakSearch {
    folder: PathBuf,
    scanner: Scanner,
    /// File and name of each value that the scanner looks for.
    names: Vec<(String, String)>,
    skipped: Vec<String>,
}

impl Workspace {
    /// Prepares the search of the values of a project in the repository of its folder.
    pub fn leak_search(&mut self, folder: &Path, project: ProjectId) -> Result<LeakSearch> {
        if !folder.ancestors().any(|it| exists(&it.join(".git"))) {
            return Err(Error::NoRepository(folder.to_owned()));
        }
        let mut search = LeakSearch {
            folder: folder.to_owned(),
            scanner: Scanner::new()?,
            names: Vec::new(),
            skipped: Vec::new(),
        };
        for stored in self.stored_files(project)? {
            let file = stored.file.data.path;
            let example = read_example(folder, &file);
            for variable in stored.variables {
                let data = variable.data;
                // Whoever wrote the example decided that this value can be seen.
                let is_public = |value: &SecretString| {
                    let entry = example.as_ref().and_then(|example| example.get(&data.key));
                    entry.is_some_and(|it| it.value().expose_secret() == value.expose_secret())
                };
                if !is_public(&data.value) && search.scanner.add(&data.value).is_some() {
                    search.names.push((file.clone(), data.key));
                } else if !data.value.expose_secret().is_empty() {
                    search.skipped.push(data.key);
                }
            }
        }
        search.skipped.sort();
        search.skipped.dedup();
        Ok(search)
    }
}

impl LeakSearch {
    /// Reads the repository. It can take a while if the history is long.
    pub fn run(self) -> Result<LeakReport> {
        /// Where a value is: whether git tracks that version, and its last one in the list of git,
        /// which goes from new to old.
        #[derive(Default)]
        struct Place {
            is_tracked: bool,
            oldest: Option<usize>,
        }

        let mut report = LeakReport {
            skipped: self.skipped,
            ..LeakReport::default()
        };
        if self.names.is_empty() {
            return Ok(report);
        }
        let (blobs, is_incomplete) = git::blobs(&self.folder)?;
        report.is_incomplete = is_incomplete;
        let mut positions: HashMap<&str, Vec<usize>> = HashMap::new();
        for (at, blob) in blobs.iter().enumerate() {
            positions.entry(&blob.id).or_default().push(at);
        }
        let mut places: BTreeMap<(usize, &str), Place> = BTreeMap::new();
        let mut versions = 0;
        let ids: Vec<&str> = positions.keys().copied().collect();
        git::read_blobs(&self.folder, &ids, |id, content| {
            versions += 1;
            for number in self.scanner.find(content) {
                for &at in positions.get(id).into_iter().flatten() {
                    let place = places.entry((number, &blobs[at].path)).or_default();
                    if blobs[at].is_tracked {
                        place.is_tracked = true;
                    } else {
                        place.oldest = place.oldest.max(Some(at));
                    }
                }
            }
        })?;
        report.versions = versions;
        let oldest = places.values().filter_map(|place| place.oldest);
        let oldest: BTreeSet<&str> = oldest.map(|at| blobs[at].id.as_str()).collect();
        let oldest: Vec<&str> = oldest.into_iter().collect();
        let commits = git::first_commits(&self.folder, &oldest)?;
        for ((number, path), place) in places {
            let (file, key) = &self.names[number];
            let oldest = place.oldest.map(|at| blobs[at].id.as_str());
            report.leaks.push(Leak {
                file: file.clone(),
                key: key.clone(),
                path: path.to_owned(),
                is_tracked: place.is_tracked,
                commit: oldest.and_then(|id| commits.get(id)).cloned(),
            });
        }
        Ok(report)
    }
}
