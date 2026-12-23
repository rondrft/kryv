//! Refuses repositories whose files lead git to a network path.
//!
//! Opening `\\server\share` makes Windows sign in to that server with the account of the user, which
//! hands out a response that can be attacked offline. The settings, alternates and links of a cloned
//! or downloaded folder can name such a path, and folders are looked at without asking, so
//! everything that git would open is checked before it runs.
//!
//! A program that changes the repository between the check and git can still win. It is already
//! running on the computer, and does not need git to open a network path.

use std::collections::HashSet;
use std::env;
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Component, Path, PathBuf};

use crate::{Error, Result};

/// Git gives up after as many included files.
const MAX_INCLUDES: usize = 10;
/// Far more settings files than any repository needs. Without a limit, a few files that include each
/// other several times would keep Kryv, and then git, busy for ever.
const MAX_SETTINGS: usize = 100;
/// Git gives up after as many repositories that borrow objects from each other.
const MAX_ALTERNATES: usize = 5;
/// Far more than any chain of links or names of branches needs.
const MAX_LINKS: usize = 40;
const MAX_DEPTH: usize = 24;
/// Far more than any of these files needs.
const MAX_FILE: u64 = 1024 * 1024;

/// Settings that hold the address of a repository, which these queries never contact.
const ADDRESSES: [&str; 7] = [
    "url",
    "pushurl",
    "insteadof",
    "pushinsteadof",
    "remote",
    "pushremote",
    "pushdefault",
];

/// Whether something is there, without following it if it is a link.
pub fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// Whether a folder is inside a repository. A folder that is reached through a link is also inside
/// those that contain the real one, which is where git looks.
pub fn is_in_repository(folder: &Path) -> bool {
    let has_repository = |folder: &Path| {
        let mut parents = folder.ancestors();
        parents.any(|parent| exists(&parent.join(".git")))
    };
    has_repository(folder) || fs::canonicalize(folder).is_ok_and(|real| has_repository(&real))
}

/// Fails if git would open a network path to work in `folder`. A repository that is itself on a
/// server may name paths of that server.
pub(crate) fn check(folder: &Path) -> Result<()> {
    let folder = std::path::absolute(folder)?;
    check_parents(&folder)?;
    // Git looks in the parents of the real folder, which are others if there is a link in between.
    match fs::canonicalize(&folder) {
        Ok(real)
            if real.to_string_lossy().trim_start_matches(r"\\?\") != folder.to_string_lossy() =>
        {
            check_parents(&real)
        }
        _ => Ok(()),
    }
}

fn check_parents(folder: &Path) -> Result<()> {
    let mut check = Check {
        home: server(&folder.to_string_lossy()),
        work: folder.to_owned(),
        seen: HashSet::new(),
        settings: 0,
    };
    // Every parent and not only the nearest repository: git goes on to the next one when it does not
    // accept what it finds, and what it accepts depends on its version.
    let checked = folder.ancestors().try_for_each(|parent| {
        let entry = parent.join(".git");
        if exists(&entry) {
            check.repository(&entry)?;
        }
        check.bare(parent)
    });
    checked.map_err(|error| match error {
        // The folder decides which files are read here, so one that cannot be read is its fault.
        Error::Io(_) => Error::GitFailed,
        error => error,
    })
}

struct Check {
    /// Server of the folder, if it is on one.
    home: Option<String>,
    /// Where git runs, and where the relative paths of its settings start.
    work: PathBuf,
    seen: HashSet<PathBuf>,
    /// How many files with settings were read.
    settings: usize,
}

impl Check {
    /// Checks what git opens to see whether a folder without a `.git` is itself a repository. It does
    /// that before it refuses to use one.
    fn bare(&self, folder: &Path) -> Result<()> {
        if !exists(&folder.join("HEAD")) {
            return Ok(());
        }
        for name in ["HEAD", "objects", "refs"] {
            self.local(&folder.join(name))?;
        }
        if let Some(common) = self.read(&folder.join("commondir"))? {
            let common = self.named(&folder.join("commondir"), common.trim())?;
            self.local(&common.join("objects"))?;
            self.local(&common.join("refs"))?;
        }
        Ok(())
    }

    fn repository(&mut self, entry: &Path) -> Result<()> {
        let real = self.local(entry)?;
        let folder = if real.is_dir() {
            real
        } else {
            let text = self.read(entry)?.unwrap_or_default();
            let target = text.trim().strip_prefix("gitdir:").unwrap_or_default();
            self.named(entry, target.trim())?
        };
        self.folder(&folder)?;
        // Kryv reads this one, to see whether the repository names the folder back.
        if let Some(back) = self.read(&folder.join("gitdir"))? {
            self.named(&folder.join("gitdir"), back.trim())?;
        }
        if let Some(common) = self.read(&folder.join("commondir"))? {
            let common = self.named(&folder.join("commondir"), common.trim())?;
            self.folder(&common)?;
        }
        Ok(())
    }

    fn folder(&mut self, folder: &Path) -> Result<()> {
        self.links(folder, 0)?;
        for name in ["refs", "info", "reftable", "worktrees"] {
            self.links(&folder.join(name), MAX_DEPTH)?;
        }
        for name in ["config", "config.worktree"] {
            self.settings(&folder.join(name), 0)?;
        }
        // The other worktrees, whose commits count as part of the history.
        let worktrees = self.local(&folder.join("worktrees"))?;
        for worktree in fs::read_dir(worktrees).into_iter().flatten().flatten() {
            for name in ["commondir", "gitdir"] {
                let file = worktree.path().join(name);
                if let Some(text) = self.read(&file)? {
                    self.named(&file, text.trim())?;
                }
            }
        }
        self.objects(&folder.join("objects"), 0)
    }

    /// Checks the links of a folder and of `depth` levels below it.
    fn links(&mut self, folder: &Path, depth: usize) -> Result<()> {
        let folder = self.local(folder)?;
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                self.local(&entry.path())?;
            } else if kind.is_dir() && depth > 0 {
                self.links(&entry.path(), depth - 1)?;
            }
        }
        Ok(())
    }

    fn settings(&mut self, file: &Path, depth: usize) -> Result<()> {
        if depth > MAX_INCLUDES {
            return Err(Error::GitFailed);
        }
        let Some(text) = self.read(file)? else {
            return Ok(());
        };
        self.settings += 1;
        if self.settings > MAX_SETTINGS {
            return Err(Error::GitFailed);
        }
        let parent = file.parent().unwrap_or(file);
        for setting in parse(&text).ok_or(Error::GitFailed)? {
            let value = setting.value.as_str();
            let value = value.strip_prefix(":(optional)").unwrap_or(value);
            if value.is_empty() || ADDRESSES.contains(&setting.key.as_str()) {
                continue;
            }
            // Such as `files:////server/share`, which says where the branches are.
            let inner = value.split_once("://").map_or("", |(_, inner)| inner);
            if self.is_foreign(value) || self.is_foreign(inner) {
                return Err(Error::NetworkPath);
            }
            match (setting.section.as_str(), setting.key.as_str()) {
                ("include" | "includeif", "path") => {
                    for path in expand(value)? {
                        self.settings(&parent.join(path), depth + 1)?;
                    }
                }
                ("core", "excludesfile" | "attributesfile" | "worktree")
                | ("diff", "orderfile")
                | ("mailmap", "file") => {
                    for path in expand(value)? {
                        self.local(&self.work.join(&path))?;
                        self.local(&parent.join(path))?;
                    }
                }
                // Those branches would need the same checks as the ones of the repository.
                ("extensions", "refstorage") if !inner.is_empty() => return Err(Error::GitFailed),
                _ => {}
            }
        }
        Ok(())
    }

    fn objects(&mut self, folder: &Path, depth: usize) -> Result<()> {
        if depth > MAX_ALTERNATES || !self.seen.insert(folder.to_owned()) {
            return Ok(());
        }
        self.links(folder, 1)?;
        let Some(text) = self.read(&folder.join("info/alternates"))? else {
            return Ok(());
        };
        for line in text.lines().filter(|line| !line.starts_with('#')) {
            let line = unquote(line);
            if !line.is_empty() {
                // Relative paths start in the folder of the objects.
                let other = self.named(&folder.join("info"), &line)?;
                self.objects(&other, depth + 1)?;
            }
        }
        Ok(())
    }

    /// Resolves a path that a file names, relative to the folder of that file.
    fn named(&self, file: &Path, name: &str) -> Result<PathBuf> {
        if self.is_foreign(name) {
            return Err(Error::NetworkPath);
        }
        if !is_certain(name) {
            return Err(Error::GitFailed);
        }
        self.local(&file.parent().unwrap_or(file).join(name))
    }

    /// Resolves the links of a path one by one, without opening any that leads to the network.
    fn local(&self, path: &Path) -> Result<PathBuf> {
        let mut pending: Vec<PathBuf> = parts(path);
        let mut real = PathBuf::new();
        let mut links = 0;
        while let Some(part) = pending.pop() {
            if part == Path::new("..") {
                real.pop();
                continue;
            }
            real.push(part);
            if self.is_foreign(&real.to_string_lossy()) {
                return Err(Error::NetworkPath);
            }
            if fs::symlink_metadata(&real).is_ok_and(|entry| entry.file_type().is_symlink()) {
                links += 1;
                if links > MAX_LINKS {
                    return Err(Error::GitFailed);
                }
                let target = fs::read_link(&real)?;
                if self.is_foreign(&target.to_string_lossy()) {
                    return Err(Error::NetworkPath);
                }
                real.pop();
                pending.extend(parts(&target));
            }
        }
        Ok(real)
    }

    fn read(&self, file: &Path) -> Result<Option<String>> {
        let file = match File::open(self.local(file)?) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            // Such as a folder. Git cannot read it either.
            Err(error) if error.kind() == ErrorKind::PermissionDenied => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Vec::new();
        file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(Error::GitFailed);
        }
        Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
    }

    fn is_foreign(&self, path: &str) -> bool {
        server(path).is_some_and(|server| Some(server) != self.home)
    }
}

/// The files that a setting can mean. Git takes the home of the user from several places.
fn expand(value: &str) -> Result<Vec<PathBuf>> {
    if let Some(rest) = value.strip_prefix("~/") {
        let drive = env::var_os("HOMEDRIVE").zip(env::var_os("HOMEPATH"));
        let drive = drive.map(|(mut drive, path)| {
            drive.push(path);
            drive
        });
        let homes = [env::var_os("HOME"), drive, env::var_os("USERPROFILE")];
        let homes = homes.into_iter().flatten();
        return Ok(homes.map(|home| PathBuf::from(home).join(rest)).collect());
    }
    // The home of another user, and the folder of git, which is not known here.
    if value.starts_with('~') || value.starts_with("%(prefix)") || !is_certain(value) {
        return Err(Error::GitFailed);
    }
    Ok(vec![PathBuf::from(value)])
}

/// Whether git opens the same path as Kryv. It does not if there are bytes that are not UTF-8, which
/// each one reads in its own way, or in a path such as `C:x`, which starts in the current folder.
fn is_certain(path: &str) -> bool {
    let bytes = path.as_bytes();
    let is_relative_to_drive =
        cfg!(windows) && bytes.get(1) == Some(&b':') && !matches!(bytes.get(2), Some(b'/' | b'\\'));
    !is_relative_to_drive && !path.contains('\u{fffd}')
}

/// The components of a path, in reverse order. The prefix and the root stay together.
fn parts(path: &Path) -> Vec<PathBuf> {
    let mut parts: Vec<PathBuf> = Vec::new();
    for component in path.components() {
        match (component, parts.last_mut()) {
            (Component::RootDir, Some(prefix)) => prefix.push(component),
            (Component::CurDir, _) => {}
            _ => parts.push(PathBuf::from(component.as_os_str())),
        }
    }
    parts.reverse();
    parts
}

/// The server of a network path, in lower case. Every other path that starts with two slashes, such
/// as `\\.\pipe`, counts as one, except for the long form of a local path.
fn server(path: &str) -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    let path = path.replace('/', "\\").to_lowercase();
    // The names of the kernel, which Windows accepts too, start with `\??\`.
    let kernel = path
        .strip_prefix('\\')
        .filter(|rest| rest.starts_with(r"??\"));
    let rest = match kernel {
        Some(kernel) => &kernel[1..],
        None => path.strip_prefix(r"\\")?,
    };
    let rest = match rest.strip_prefix(r"?\") {
        Some(long) if long.as_bytes().get(1) == Some(&b':') || long.starts_with("volume{") => {
            return None;
        }
        Some(long) => long.strip_prefix(r"unc\").unwrap_or(long),
        None => rest,
    };
    Some(rest.split('\\').next().unwrap_or_default().to_owned())
}

struct Setting {
    /// In lower case, without the part in quotes.
    section: String,
    /// In lower case.
    key: String,
    value: String,
}

/// Reads the settings of a git configuration file like git does. Returns nothing if git would not
/// accept the file.
fn parse(text: &str) -> Option<Vec<Setting>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    // Git reads this pair as one line break.
    let text = text.replace("\r\n", "\n");
    let mut chars = text.chars().peekable();
    let mut settings = Vec::new();
    let mut section = String::new();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_ascii_whitespace() || c == '\x0b' => {}
            '#' | ';' => while chars.next_if(|c| *c != '\n').is_some() {},
            '[' => {
                section.clear();
                let mut is_quoted = false;
                let mut is_name = true;
                loop {
                    match chars.next()? {
                        '\n' => return None,
                        ']' if !is_quoted => break,
                        '"' => is_quoted = !is_quoted,
                        '\\' if is_quoted => {
                            chars.next()?;
                        }
                        '.' | ' ' | '\t' => is_name = false,
                        c if is_name && !is_quoted => section.push(c.to_ascii_lowercase()),
                        _ => {}
                    }
                }
            }
            c if c.is_ascii_alphabetic() => {
                let mut key = String::from(c.to_ascii_lowercase());
                while let Some(c) = chars.next_if(|c| c.is_ascii_alphanumeric() || *c == '-') {
                    key.push(c.to_ascii_lowercase());
                }
                while chars.next_if(|c| matches!(c, ' ' | '\t')).is_some() {}
                let value = match chars.next() {
                    None | Some('\n') => String::new(),
                    Some('=') => value(&mut chars)?,
                    Some(_) => return None,
                };
                let section = section.clone();
                settings.push(Setting {
                    section,
                    key,
                    value,
                });
            }
            _ => return None,
        }
    }
    Some(settings)
}

fn value(chars: &mut impl Iterator<Item = char>) -> Option<String> {
    let mut value = String::new();
    // Length without the spaces at the end, which only count inside quotes.
    let mut end = 0;
    let (mut is_quoted, mut is_comment) = (false, false);
    loop {
        match chars.next() {
            None | Some('\n') if is_quoted => return None,
            None | Some('\n') => break,
            Some(_) if is_comment => {}
            Some('#' | ';') if !is_quoted => is_comment = true,
            Some(c) if c.is_ascii_whitespace() && !is_quoted => {
                if !value.is_empty() {
                    value.push(c);
                }
            }
            Some('"') => {
                is_quoted = !is_quoted;
                end = value.len();
            }
            Some('\\') => {
                match chars.next()? {
                    '\n' => continue,
                    't' => value.push('\t'),
                    'b' => value.push('\x08'),
                    'n' => value.push('\n'),
                    c @ ('\\' | '"') => value.push(c),
                    _ => return None,
                }
                end = value.len();
            }
            Some(c) => {
                value.push(c);
                end = value.len();
            }
        }
    }
    value.truncate(end);
    Some(value)
}

/// Undoes the quotes that git accepts around a path of the alternates.
fn unquote(line: &str) -> String {
    let Some(quoted) = line.strip_prefix('"') else {
        return line.to_owned();
    };
    let mut bytes = Vec::new();
    let mut rest = quoted.bytes().peekable();
    while let Some(byte) = rest.next() {
        match byte {
            b'"' => break,
            b'\\' => match rest.next() {
                Some(digit @ b'0'..=b'3') => {
                    let mut code = digit - b'0';
                    for _ in 0..2 {
                        let digit = rest.next_if(|byte| matches!(byte, b'0'..=b'7'));
                        code = (code << 3) | digit.map_or(0, |digit| digit - b'0');
                    }
                    bytes.push(code);
                }
                Some(b'n') => bytes.push(b'\n'),
                Some(b't') => bytes.push(b'\t'),
                Some(other) => bytes.push(other),
                None => {}
            },
            byte => bytes.push(byte),
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Reads arbitrary text as the files that this module understands.
#[cfg(fuzzing)]
pub(crate) fn fuzz(text: &str) {
    for setting in parse(text).into_iter().flatten() {
        assert!(!setting.key.is_empty());
        server(&setting.value);
    }
    text.lines().for_each(|line| drop(unquote(line)));
}

#[cfg(all(test, windows))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn network_paths_are_told_apart() {
        for (path, expected) in [
            (r"\\Server\share\x", Some("server")),
            ("//server/share", Some("server")),
            (r"/\server\share", Some("server")),
            (r"\\?\UNC\server\share", Some("server")),
            ("//?/unc/server/share", Some("server")),
            (r"\\.\pipe\x", Some(".")),
            (r"\\?\GLOBALROOT\Device\Mup\server", Some("globalroot")),
            (r"\\?\C:\x", None),
            (r"\??\UNC\server\share", Some("server")),
            (r"\??\C:\x", None),
            (r"C:\x", None),
            ("/usr/share", None),
            ("../x", None),
            ("https://server/x", None),
        ] {
            assert_eq!(server(path).as_deref(), expected, "{path}");
        }
    }

    #[test]
    fn settings_are_read_like_git_does() {
        let text = "[Core] a = 1\n\tb = \"x # y\" z  ; no\n[remote \"o]r\\\"n\"]\n url=\\\\\\\\s\\\\x\n\
                    c\n[includeIf.x]\nPath = //ser\\\nver/\"a\"b\r\n";
        let found: Vec<_> = parse(text).unwrap();
        let found: Vec<_> = found
            .iter()
            .map(|it| (it.section.as_str(), it.key.as_str(), it.value.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("core", "a", "1"),
                ("core", "b", "x # y z"),
                ("remote", "url", r"\\s\x"),
                ("remote", "c", ""),
                ("includeif", "path", "//server/ab"),
            ]
        );
        for text in ["[core", "a = \"b", "a = \\x", "= 1", "a b"] {
            assert!(parse(text).is_none(), "{text:?}");
        }
    }

    #[test]
    fn quoted_alternates_are_read() {
        assert_eq!(unquote(r#""\\\\server\\x" "#), r"\\server\x");
        assert_eq!(unquote(r#""\057/server""#), "//server");
        assert_eq!(unquote("/plain \"x"), "/plain \"x");
    }

    proptest! {
        #[test]
        fn arbitrary_text_never_panics(text in "[\\[\\]\"\\\\a-c=#; \r\n0-9/é]{0,60}") {
            for setting in parse(&text).into_iter().flatten() {
                prop_assert!(!setting.key.is_empty());
            }
            unquote(&text);
        }
    }
}
