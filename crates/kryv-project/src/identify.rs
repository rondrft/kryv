use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use kryv_vault::{Project, ProjectId, Vault};

use crate::kryv_id::read_id;
use crate::{Error, Result, exists, git, normalize_remote};

/// More than these would only make the computer less responsive.
const MAX_WORKERS: usize = 8;

/// What a folder says about which project it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Signals {
    /// Id written by Kryv.
    pub kryv_id: Option<ProjectId>,
    /// Normalized `origin` remote.
    pub remote: Option<String>,
    /// Hash of the first commit.
    pub root_commit: Option<String>,
    /// The folder is a repository but git is missing, refused to read it, or would have been led
    /// to a network path.
    pub git_unavailable: bool,
}

/// The signal that identified a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// Normalized git remote.
    Remote,
    /// First commit.
    RootCommit,
}

/// Which project a folder belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Match {
    /// The folder carries the id of this project.
    Known(Project),
    /// A single project matches. The user has to confirm it, because anyone can create a
    /// repository with the same remote and history.
    Candidate(Signal, Project),
    /// Several projects match, such as forks that share their first commit.
    Ambiguous(Signal, Vec<Project>),
    /// Nothing matches.
    Unknown,
}

/// Reads the signals of a folder.
pub fn inspect(folder: &Path) -> Result<Signals> {
    let mut signals = Signals {
        kryv_id: read_id(folder)?,
        ..Signals::default()
    };
    if exists(&folder.join(".git")) {
        match git_signals(folder) {
            Ok((remote, root_commit)) => {
                signals.remote = remote;
                signals.root_commit = root_commit;
            }
            Err(Error::GitMissing | Error::GitFailed | Error::NetworkPath) => {
                signals.git_unavailable = true
            }
            Err(error) => return Err(error),
        }
    }
    Ok(signals)
}

/// Reads the signals of many folders, in the same order. Several at a time, because nearly all of it
/// is waiting for git.
pub fn inspect_all(folders: &[PathBuf]) -> Vec<Result<Signals>> {
    let workers = thread::available_parallelism().map_or(1, NonZero::get);
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(folder) = folders.get(at) else {
                return done;
            };
            done.push((at, inspect(folder)));
        }
    };
    let mut results = thread::scope(|scope| {
        let workers: Vec<_> = (0..workers.min(MAX_WORKERS).min(folders.len()))
            .map(|_| scope.spawn(work))
            .collect();
        let results = workers.into_iter().flat_map(|worker| match worker.join() {
            Ok(done) => done,
            Err(panic) => std::panic::resume_unwind(panic),
        });
        results.collect::<Vec<_>>()
    });
    results.sort_by_key(|(at, _)| *at);
    results.into_iter().map(|(_, signals)| signals).collect()
}

fn git_signals(folder: &Path) -> Result<(Option<String>, Option<String>)> {
    let remote = git::origin_url(folder)?;
    let remote = remote.as_deref().and_then(normalize_remote);
    Ok((remote, git::root_commit(folder)?))
}

/// Finds the project a folder belongs to: first by id, then by remote, then by first commit.
pub fn identify(vault: &mut Vault, signals: &Signals) -> Result<Match> {
    let projects = vault.projects();
    if let Some(id) = signals.kryv_id {
        match projects.get(id) {
            Ok(project) => return Ok(Match::Known(project)),
            // Deleted, or from another vault.
            Err(kryv_vault::Error::NotFound) => {}
            Err(error) => return Err(error.into()),
        }
    }
    if let Some(remote) = &signals.remote {
        let found = projects.find_by_remote(remote)?;
        if !found.is_empty() {
            return Ok(candidates(Signal::Remote, found));
        }
    }
    if let Some(hash) = &signals.root_commit {
        let found = projects.find_by_root_commit(hash)?;
        if !found.is_empty() {
            return Ok(candidates(Signal::RootCommit, found));
        }
    }
    Ok(Match::Unknown)
}

fn candidates(signal: Signal, mut found: Vec<Project>) -> Match {
    if found.len() > 1 {
        return Match::Ambiguous(signal, found);
    }
    found
        .pop()
        .map_or(Match::Unknown, |project| Match::Candidate(signal, project))
}
