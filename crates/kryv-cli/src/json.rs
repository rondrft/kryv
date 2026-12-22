//! Output for other programs. Keys are stable, and values of variables never appear unless the
//! command says so.

use std::path::Path;

use kryv_core::{ExampleReport, FileState, LeakReport, Project, display_text};
use serde_json::{Value, json};

/// Writes a value so that no name in it can deceive somebody who reads it in a terminal. Programs
/// get the names as they are, because the characters are only written in another way.
pub fn text(value: &Value) -> String {
    let mut text = String::new();
    for c in format!("{value:#}").chars() {
        let is_shown = c == '\n' || display_text(c.encode_utf8(&mut [0; 4])).starts_with(c);
        if is_shown {
            text.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                text.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    text
}

pub fn project(project: &Project, folder: Option<&Path>) -> Value {
    json!({
        "id": project.id.to_string(),
        "name": project.data.name,
        "remote": project.data.remote,
        "folder": folder.map(|folder| folder.display().to_string()),
    })
}

pub fn state(file: &str, state: &FileState) -> Value {
    let (state, keys) = match state {
        FileState::Same => ("same", None),
        FileState::OnlyOnDisk => ("onlyOnDisk", None),
        FileState::OnlyInVault => ("onlyInVault", None),
        FileState::DiskChanged(keys) if keys.is_empty() => ("notValid", None),
        FileState::DiskChanged(keys) => ("diskChanged", Some(keys)),
        FileState::VaultChanged(keys) => ("vaultChanged", Some(keys)),
    };
    json!({ "file": file, "state": state, "keys": keys })
}

pub fn example(report: &ExampleReport) -> Value {
    let invalid = report.invalid.iter().map(|invalid| {
        json!({
            "file": invalid.file,
            "key": invalid.key,
            "issue": invalid.issue.to_string(),
        })
    });
    json!({
        "folder": report.folder,
        "missing": report.missing,
        "extra": report.extra,
        "undocumented": report.undocumented,
        "invalid": invalid.collect::<Vec<_>>(),
    })
}

pub fn leaks(report: &LeakReport) -> Value {
    let leaks = report.leaks.iter().map(|leak| {
        let commit = leak.commit.as_ref();
        json!({
            "file": leak.file,
            "key": leak.key,
            "path": leak.path,
            "tracked": leak.is_tracked,
            "commit": commit.map(|(id, _)| id),
            "date": commit.map(|(_, date)| date),
        })
    });
    json!({
        "leaks": leaks.collect::<Vec<_>>(),
        "skipped": report.skipped,
        "versions": report.versions,
        "incomplete": report.is_incomplete,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn deceptive_names_are_escaped_and_not_lost() {
        let name = "a\u{202e}b\u{e0041}\n\"ñ";
        let shown = text(&json!({ "name": name }));
        assert!(shown.contains(r"a\u202eb\udb40\udc41\n"), "{shown}");
        assert!(shown.contains('ñ'));
        let read: Value = serde_json::from_str(&shown).unwrap();
        assert_eq!(read["name"], name);
    }
}
