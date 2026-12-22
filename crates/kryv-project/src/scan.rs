use std::fs;
use std::path::{Path, PathBuf};

use crate::{Result, exists};

pub(crate) const MARKERS: [&str; 7] = [
    ".git",
    ".kryv-id",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "package.json",
    "Cargo.toml",
];

/// Folders full of other people's manifests.
const SKIPPED: [&str; 6] = ["node_modules", "target", "build", "dist", "vendor", "venv"];

pub(crate) fn is_skipped(name: &str) -> bool {
    SKIPPED.contains(&name)
}

/// Whether a folder looks like the root of a project.
pub fn is_project(folder: &Path) -> bool {
    MARKERS.iter().any(|marker| exists(&folder.join(marker))) || has_solution(folder)
}

/// Finds the projects in `root` and up to `depth` levels below it. Does not look for projects
/// inside other projects, and does not follow links.
pub fn scan(root: &Path, depth: u32) -> Result<Vec<PathBuf>> {
    fs::metadata(root)?;
    let mut found = Vec::new();
    let mut pending = vec![(root.to_owned(), depth)];
    while let Some((folder, depth)) = pending.pop() {
        if is_project(&folder) {
            found.push(folder);
        } else if depth > 0 {
            let children = subfolders(&folder).into_iter();
            pending.extend(children.map(|child| (child, depth - 1)));
        }
    }
    found.sort();
    Ok(found)
}

/// Returns the folders worth searching directly inside `folder`: no links, hidden folders or
/// build output. A folder that cannot be read has none, so one does not stop a whole scan.
pub fn subfolders(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            // `file_type` does not follow links, so links and junctions are not folders here.
            entry.file_type().is_ok_and(|kind| kind.is_dir())
                && !name.starts_with('.')
                && !is_skipped(&name)
        })
        .map(|entry| entry.path())
        .collect()
}

pub(crate) fn has_solution(folder: &Path) -> bool {
    let mut entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.any(|entry| {
        let path = entry.path();
        path.extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("sln"))
    })
}
