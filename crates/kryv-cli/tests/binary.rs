#![cfg(windows)]
#![allow(clippy::unwrap_used, missing_docs)]

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use kryv_core::{Credential, Kryv, SystemStore};
use secrecy::SecretString;

const DETACHED_PROCESS: u32 = 0x8;

/// Runs the real program with no console, so that it cannot wait for anybody.
fn kryv(home: &Path, folder: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kryv"))
        .args(arguments)
        .env("KRYV_HOME", home)
        .env("KRYV_SHARED", "inherited")
        .current_dir(folder)
        .stdin(Stdio::null())
        .creation_flags(DETACHED_PROCESS)
        .output()
        .unwrap()
}

/// Locks on drop, so that a failed test leaves nothing in the Credential Manager.
struct Locked<'a>(&'a Kryv);

impl Drop for Locked<'_> {
    fn drop(&mut self) {
        let _ = self.0.lock();
    }
}

#[test]
fn variables_reach_the_program_and_never_the_disk() {
    let dir = tempfile::tempdir().unwrap();
    let (home, folder) = (dir.path().join("home"), dir.path().join("shop"));
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("package.json"), "{}").unwrap();
    let password = SecretString::from("fake plum tractor umbrella");
    let core = Kryv::new(home.clone(), Box::new(SystemStore));
    core.init(&password).unwrap();
    let _locked = Locked(&core);

    let script = [
        "run",
        "--",
        "cmd",
        "/c",
        "echo %KEY%/%KRYV_SHARED%& exit 42",
    ];
    let output = kryv(&home, &folder, &script);
    assert_eq!(output.status.code(), Some(125), "{output:?}");

    core.unlock(Credential::Password(&password)).unwrap();
    assert!(kryv(&home, &folder, &["project", "add"]).status.success());
    fs::write(folder.join(".env"), "KEY=a\nKRYV_SHARED=vault\n").unwrap();
    assert!(kryv(&home, &folder, &["push"]).status.success());
    fs::write(folder.join(".env.local"), "KEY=b\n").unwrap();
    assert!(kryv(&home, &folder, &["push"]).status.success());
    fs::remove_file(folder.join(".env")).unwrap();
    fs::remove_file(folder.join(".env.local")).unwrap();

    let output = kryv(&home, &folder, &script);
    assert_eq!(output.status.code(), Some(42), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "b/vault");
    assert!(!folder.join(".env").exists());

    let missing = kryv(&home, &folder, &["run", "--", "kryv-no-such-program"]);
    assert_eq!(missing.status.code(), Some(125));
    assert!(kryv(&home, &folder, &["lock"]).status.success());
    assert_eq!(kryv(&home, &folder, &["status"]).status.code(), Some(3));
}

#[test]
fn passwords_cannot_be_piped_in() {
    let dir = tempfile::tempdir().unwrap();
    let output = kryv(dir.path(), dir.path(), &["init"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(errors.contains("cannot read from the console"), "{errors}");
    assert!(!dir.path().join("vault.db").exists());
}

#[test]
fn usage_errors_and_help_have_their_codes() {
    let dir = tempfile::tempdir().unwrap();
    let run = |arguments: &[&str]| kryv(dir.path(), dir.path(), arguments).status.code();
    assert_eq!(run(&["--help"]), Some(0));
    assert_eq!(run(&["--version"]), Some(0));
    assert_eq!(run(&[]), Some(2));
    assert_eq!(run(&["nonsense"]), Some(2));
    assert_eq!(run(&["run"]), Some(2));
    assert_eq!(run(&["status"]), Some(4));
}

/// Reads the flags that Windows applies to the imports of a program, from its load configuration.
fn dependent_load_flags(image: &[u8]) -> u16 {
    let u16_at = |at: usize| u16::from_le_bytes([image[at], image[at + 1]]);
    let u32_at = |at: usize| u32::from_le_bytes(image[at..at + 4].try_into().unwrap());
    let pe = u32_at(0x3c) as usize;
    let sections = usize::from(u16_at(pe + 6));
    let optional = pe + 24;
    let first_section = optional + usize::from(u16_at(pe + 20));
    // The load configuration is entry 10 of the data directories of a 64-bit image.
    let rva = u32_at(optional + 112 + 10 * 8);
    let offset = (0..sections)
        .map(|index| first_section + index * 40)
        .find_map(|section| {
            let start = u32_at(section + 12);
            let size = u32_at(section + 16);
            (start..start + size)
                .contains(&rva)
                .then(|| (rva - start + u32_at(section + 20)) as usize)
        })
        .unwrap();
    u16_at(offset + 78)
}

#[test]
#[cfg(all(target_env = "msvc", target_pointer_width = "64"))]
fn the_program_resolves_its_imports_from_system32_only() {
    let image = fs::read(env!("CARGO_BIN_EXE_kryv")).unwrap();
    assert_eq!(dependent_load_flags(&image), 0x800);
}
