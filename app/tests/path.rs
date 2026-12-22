//! Changes the `Path` value of temporary registry keys, never the real one.

#![cfg(windows)]
#![allow(clippy::unwrap_used, missing_docs)]

use std::borrow::Cow;
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

use kryv_app::path::{add, contains, remove};
use winreg::enums::{HKEY_CURRENT_USER, REG_BINARY, REG_EXPAND_SZ, REG_SZ, RegType};
use winreg::{RegKey, RegValue};

const FOLDER: &str = r"C:\Users\fake\AppData\Local\Programs\Kryv";

struct Environment {
    key: RegKey,
    name: String,
}

impl Environment {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!(r"Software\kryv-test-{}-{next}", std::process::id());
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(&name)
            .unwrap();
        Self { key, name }
    }

    fn with(kind: RegType, text: &str) -> Self {
        let environment = Self::new();
        environment.set(kind, &stored(text));
        environment
    }

    fn set(&self, vtype: RegType, bytes: &[u8]) {
        let bytes = Cow::Borrowed(bytes);
        self.key
            .set_raw_value("Path", &RegValue { vtype, bytes })
            .unwrap();
    }

    fn get(&self) -> Option<(RegType, Vec<u8>)> {
        let value = self.key.get_raw_value("Path").ok()?;
        Some((value.vtype, value.bytes.into_owned()))
    }

    fn add(&self) -> bool {
        add(&self.key, Path::new(FOLDER)).unwrap()
    }

    fn remove(&self) -> bool {
        remove(&self.key, OsStr::new(FOLDER)).unwrap()
    }
}

impl Drop for Environment {
    fn drop(&mut self) {
        RegKey::predef(HKEY_CURRENT_USER)
            .delete_subkey_all(&self.name)
            .unwrap();
    }
}

fn stored(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[test]
fn adding_and_removing_leaves_the_value_as_it_was() {
    let long = (0..700)
        .map(|n| format!(r"C:\tools\number {n}\bin"))
        .collect::<Vec<_>>()
        .join(";");
    assert!(long.len() > 15_000);
    for text in [
        r"C:\one",
        r"C:\one;D:\two",
        r"C:\one;D:\two;",
        r"%USERPROFILE%\bin;%NOT_DEFINED%;C:\ñandú",
        r#""C:\with;separator";C:\one;;C:\one"#,
        &long,
    ] {
        for kind in [REG_SZ, REG_EXPAND_SZ] {
            let environment = Environment::with(kind.clone(), text);
            assert!(environment.add());
            let (new_kind, bytes) = environment.get().unwrap();
            assert_eq!(new_kind, kind);
            let expected = match text.strip_suffix(';') {
                Some(_) => format!("{text}{FOLDER};"),
                None => format!("{text};{FOLDER}"),
            };
            assert!(bytes == stored(&expected), "{text:.80}");
            assert!(environment.remove());
            assert!(
                environment.get() == Some((kind, stored(text))),
                "{text:.80}"
            );
        }
    }
}

#[test]
fn an_empty_or_missing_path_holds_only_the_folder() {
    let environment = Environment::new();
    assert!(!environment.remove());
    assert!(environment.add());
    assert_eq!(environment.get(), Some((REG_EXPAND_SZ, stored(FOLDER))));
    assert!(environment.remove());
    assert_eq!(environment.get(), None);

    for bytes in [stored(""), Vec::new()] {
        let environment = Environment::new();
        environment.set(REG_SZ, &bytes);
        assert!(environment.add());
        assert_eq!(environment.get(), Some((REG_SZ, stored(FOLDER))));
    }
}

#[test]
fn a_folder_that_is_already_there_is_not_added_again() {
    let environment = Environment::with(REG_EXPAND_SZ, r"C:\one");
    assert!(environment.add());
    let once = environment.get();
    assert!(!environment.add());
    assert_eq!(environment.get(), once);

    // The same folder, as a user may have written it.
    let profile = std::env::var("USERPROFILE").unwrap();
    let folder = format!(r"{profile}\Kryv");
    for text in [
        folder.to_uppercase(),
        format!(r"C:\one;{folder}\;D:\two"),
        format!(r#"C:\one;"{folder}""#),
        folder.replace('\\', "/"),
        r"C:\one; %UserProfile%\Kryv".to_owned(),
    ] {
        let environment = Environment::with(REG_EXPAND_SZ, &text);
        assert!(
            !add(&environment.key, Path::new(&folder)).unwrap(),
            "{text}"
        );
        assert!(contains(&environment.key, Path::new(&folder)).unwrap());
        assert!(!contains(&environment.key, Path::new(FOLDER)).unwrap());
        assert_eq!(environment.get(), Some((REG_EXPAND_SZ, stored(&text))));
    }
    let missing = Environment::new();
    assert!(!contains(&missing.key, Path::new(FOLDER)).unwrap());
}

#[test]
fn only_the_entry_itself_is_removed() {
    for (before, after) in [
        (format!(r"{FOLDER};C:\one"), r"C:\one".to_owned()),
        (
            format!(r"C:\one;{FOLDER};D:\two"),
            r"C:\one;D:\two".to_owned(),
        ),
        // The user added these by hand.
        (
            format!(r"{FOLDER}\bin;{FOLDER}2;{FOLDER}\;{FOLDER}"),
            format!(r"{FOLDER}\bin;{FOLDER}2;{FOLDER}\"),
        ),
    ] {
        let environment = Environment::with(REG_SZ, &before);
        assert!(environment.remove());
        assert_eq!(environment.get(), Some((REG_SZ, stored(&after))));
        assert!(!environment.remove());
        assert_eq!(environment.get(), Some((REG_SZ, stored(&after))));
    }
}

#[test]
fn a_value_that_cannot_be_changed_safely_is_left_alone() {
    let full = "x".repeat(32_766 - FOLDER.len());
    for (kind, bytes, error) in [
        (REG_BINARY, stored(r"C:\one"), ErrorKind::InvalidData),
        (REG_SZ, vec![b'C', 0, b':'], ErrorKind::InvalidData),
        (REG_EXPAND_SZ, stored(&full), ErrorKind::FileTooLarge),
    ] {
        let environment = Environment::new();
        environment.set(kind, &bytes);
        let before = environment.get();
        let result = add(&environment.key, Path::new(FOLDER));
        assert_eq!(result.unwrap_err().kind(), error);
        assert!(environment.get() == before);
    }
    let environment = Environment::with(REG_SZ, r"C:\one");
    for folder in [r"C:\a;b", r"C:\%TEMP%"] {
        let error = add(&environment.key, Path::new(folder)).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
    }
    assert_eq!(environment.get(), Some((REG_SZ, stored(r"C:\one"))));
}

#[test]
fn text_that_is_not_valid_unicode_survives() {
    let mut bytes = stored(r"C:\one;C:\");
    bytes.truncate(bytes.len() - 2);
    // Half of a surrogate pair, which Windows allows in names.
    bytes.extend([0x00, 0xD8, 0, 0]);
    let environment = Environment::new();
    environment.set(REG_SZ, &bytes);
    assert!(environment.add());
    assert!(environment.remove());
    assert_eq!(environment.get(), Some((REG_SZ, bytes)));
}
