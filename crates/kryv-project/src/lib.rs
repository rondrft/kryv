//! Project detection and identification.
//!
//! A project is recognized by the `kryv-id` file in its folder, which survives renames and
//! moves, and otherwise by its git remote or first commit, which survive a new clone.

#![forbid(unsafe_code)]

mod error;
pub mod git;
mod identify;
mod kryv_id;
mod network;
mod remote;
mod scan;
mod stack;
#[cfg(feature = "watch")]
mod watch;

pub use error::{Error, Result};
pub use identify::{Match, Signal, Signals, identify, inspect, inspect_all};
pub use kryv_id::{id_file, read_id, write_id};
pub use network::{exists, is_in_repository};
pub use remote::normalize_remote;
pub use scan::{is_project, scan, subfolders};
pub use stack::{Stack, stack};
#[cfg(feature = "watch")]
pub use watch::Watcher;

/// Reads arbitrary bytes as the files that describe a project: its id and its manifests. Only
/// exists in fuzzing builds.
#[cfg(fuzzing)]
pub fn fuzz_signals(bytes: &[u8]) {
    let folder = std::env::temp_dir().join(format!("kryv-fuzz-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("the temporary folder is writable");
    for name in [
        ".kryv-id",
        "package.json",
        "pom.xml",
        "build.gradle",
        "pyproject.toml",
    ] {
        std::fs::write(folder.join(name), bytes).expect("the temporary folder is writable");
    }
    if let Some(id) = read_id(&folder).expect("a malformed id counts as none") {
        assert_eq!(
            id.to_string().parse().ok(),
            Some(id),
            "the id does not read back"
        );
    }
    stack(&folder);
}

/// Reads arbitrary text as the settings and alternates of a repository. Only exists in fuzzing builds.
#[cfg(fuzzing)]
pub fn fuzz_settings(text: &str) {
    network::fuzz(text);
}

/// Normalizes an arbitrary remote URL. Only exists in fuzzing builds.
#[cfg(fuzzing)]
pub fn fuzz_remote(url: &str) {
    let Some(normal) = normalize_remote(url) else {
        return;
    };
    let host = normal.split('/').next().unwrap_or_default();
    assert!(!host.contains('@'), "credentials were kept");
    assert!(!normal.contains(|c: char| c.is_whitespace() || c.is_control()));
    assert!(
        normal
            .split('/')
            .all(|part| !matches!(part, "" | "." | ".."))
    );
}
