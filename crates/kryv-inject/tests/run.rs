#![allow(clippy::unwrap_used, missing_docs)]
#![cfg(windows)]

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::Path;

use kryv_inject::{Error, run};
use secrecy::SecretString;

fn arguments(arguments: &[&str]) -> Vec<OsString> {
    arguments.iter().map(OsString::from).collect()
}

fn variable(key: &str, value: &str) -> (String, SecretString) {
    (key.to_owned(), SecretString::from(value))
}

#[test]
fn the_program_gets_the_variables_and_its_exit_code_is_returned() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("out.txt");
    let script = dir.path().join("show.cmd");
    fs::write(
        &script,
        "@echo off\r\n>\"%~1\" echo [%KRYV_A%][%OS%][%~2]\r\nexit /b 7\r\n",
    )
    .unwrap();
    let status = run(
        dir.path().join("show").as_os_str(),
        &[output.clone().into_os_string(), "two words".into()],
        dir.path(),
        vec![variable("KRYV_A", "fake value"), variable("OS", "replaced")],
    )
    .unwrap();
    assert_eq!(status.code(), Some(7));
    let text = fs::read_to_string(output).unwrap();
    assert_eq!(text.trim(), "[fake value][replaced][two words]");
    assert!(std::env::var_os("KRYV_A").is_none());
}

#[test]
fn programs_are_found_in_path_only() {
    let status = run(
        OsStr::new("cmd"),
        &arguments(&["/c", "exit 3"]),
        Path::new("."),
        vec![],
    )
    .unwrap();
    assert_eq!(status.code(), Some(3));
    let missing = run(
        OsStr::new("kryv-no-such-program"),
        &[],
        Path::new("."),
        vec![],
    );
    assert!(matches!(missing, Err(Error::ProgramNotFound(_))));
}

#[test]
fn impossible_variables_are_rejected() {
    let program = OsStr::new("cmd");
    for (key, value) in [("", "x"), ("A=B", "x"), ("A\0", "x")] {
        let result = run(program, &[], Path::new("."), vec![variable(key, value)]);
        assert!(matches!(result, Err(Error::InvalidKey(_))), "{key:?}");
    }
    let result = run(program, &[], Path::new("."), vec![variable("A", "x\0y")]);
    assert!(matches!(result, Err(Error::InvalidValue(_))));
}
