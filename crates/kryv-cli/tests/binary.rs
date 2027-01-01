#![allow(clippy::unwrap_used, missing_docs)]

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use kryv_core::{Credential, Kryv, SystemStore};
use secrecy::{ExposeSecret, SecretString};

/// The real program without a console, so that it cannot wait for anybody.
fn program() -> Command {
    const PROGRAM: &str = env!("CARGO_BIN_EXE_kryv");
    #[cfg(windows)]
    {
        const DETACHED_PROCESS: u32 = 0x8;
        let mut command = Command::new(PROGRAM);
        std::os::windows::process::CommandExt::creation_flags(&mut command, DETACHED_PROCESS);
        command
    }
    #[cfg(target_os = "linux")]
    {
        let mut command = Command::new("setsid");
        command.args(["--wait", PROGRAM]);
        command
    }
    #[cfg(target_os = "macos")]
    Command::new(PROGRAM)
}

fn kryv(home: &Path, folder: &Path, arguments: &[&str]) -> Output {
    program()
        .args(arguments)
        .env("KRYV_HOME", home)
        .env("KRYV_SHARED", "inherited")
        .current_dir(folder)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// Locks on drop, so that a failed test leaves nothing in the system.
struct Locked<'a>(&'a Kryv);

impl Drop for Locked<'_> {
    fn drop(&mut self) {
        let _ = self.0.lock();
    }
}

/// Starts a session. In macOS the program does it, in a terminal: the keychain gives a secret without asking
/// only to the program that stored it, and the tests are another one.
fn unlock(core: &Kryv, home: &Path, password: &SecretString) {
    if cfg!(windows) {
        core.unlock(Credential::Password(password)).unwrap();
        return;
    }
    const PROGRAM: &str = env!("CARGO_BIN_EXE_kryv");
    let mut command = Command::new("script");
    if cfg!(target_os = "macos") {
        command.args(["-q", "/dev/null", PROGRAM, "unlock"]);
    } else {
        command.args(["-qec", &format!("'{PROGRAM}' unlock"), "/dev/null"]);
    }
    let mut child = command
        .env("KRYV_HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "{}", password.expose_secret()).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    drop(input);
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

    let script = match cfg!(windows) {
        true => [
            "run",
            "--",
            "cmd",
            "/c",
            "echo %KEY%/%KRYV_SHARED%& exit 42",
        ],
        false => ["run", "--", "sh", "-c", "echo $KEY/$KRYV_SHARED; exit 42"],
    };
    let output = kryv(&home, &folder, &script);
    assert_eq!(output.status.code(), Some(125), "{output:?}");

    unlock(&core, &home, &password);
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

// In macOS there is no simple way to take the terminal away from the program.
#[cfg(not(target_os = "macos"))]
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

#[test]
fn another_program_gets_plain_text_and_whole_lines() {
    let dir = tempfile::tempdir().unwrap();
    // Neither variable adds colors, because there are none to add.
    let forced = |arguments: &[&str]| {
        program()
            .args(arguments)
            .env("KRYV_HOME", dir.path())
            .env("CLICOLOR_FORCE", "1")
            .env("FORCE_COLOR", "1")
            .env("COLUMNS", "30")
            .current_dir(dir.path())
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    for arguments in [
        &["--help"][..],
        &["account", "--help"],
        &["login", "--help"],
        &["export", "--help"],
        &["doctor"],
        &["status"],
        &["no-such-command"],
    ] {
        let output = forced(arguments);
        let text = [output.stdout, output.stderr].concat();
        assert!(!text.is_empty(), "{arguments:?}");
        // Consoles with an old font or code page have nothing else.
        let is_plain = |byte: &u8| matches!(byte, b' '..=b'~' | b'\n' | b'\r');
        assert!(text.iter().all(is_plain), "{arguments:?}");
    }
    let output = forced(&["status"]);
    let errors = String::from_utf8(output.stderr).unwrap();
    assert_eq!(errors.lines().count(), 2, "{errors}");
}

/// The program takes the place of Kryv, so whoever stops one stops the other, and nobody is left behind.
#[cfg(unix)]
#[test]
fn a_signal_reaches_the_program() {
    use std::io::{BufRead, BufReader};
    use std::os::unix::process::ExitStatusExt;

    let dir = tempfile::tempdir().unwrap();
    let (home, folder) = (dir.path().join("home"), dir.path().join("shop"));
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("package.json"), "{}").unwrap();
    let password = SecretString::from("fake plum tractor umbrella");
    let core = Kryv::new(home.clone(), Box::new(SystemStore));
    core.init(&password).unwrap();
    let _locked = Locked(&core);
    unlock(&core, &home, &password);
    assert!(kryv(&home, &folder, &["project", "add"]).status.success());
    fs::write(folder.join(".env"), "KEY=fake\n").unwrap();
    assert!(kryv(&home, &folder, &["push"]).status.success());

    let mut child = Command::new(env!("CARGO_BIN_EXE_kryv"))
        .args(["run", "--", "sh", "-c", "echo $$; exec sleep 60"])
        .env("KRYV_HOME", &home)
        .current_dir(&folder)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    output.read_line(&mut line).unwrap();
    assert_eq!(line.trim(), child.id().to_string());
    child.kill().unwrap();
    assert_eq!(child.wait().unwrap().signal(), Some(9));
}
