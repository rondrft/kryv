#![allow(clippy::unwrap_used, missing_docs)]

#[path = "../../kryv-core/tests/common/browser.rs"]
mod browser;

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use kryv_cli::{Terminal, execute};
use kryv_core::SecretStore;
use secrecy::SecretString;
use tempfile::TempDir;
use zeroize::Zeroizing;

const PASSWORD: &str = "fake plum tractor umbrella";

#[derive(Clone, Default)]
struct MemoryStore(Arc<Mutex<HashMap<String, Vec<u8>>>>);

impl SecretStore for MemoryStore {
    fn store(&self, name: &str, secret: &[u8]) -> io::Result<()> {
        let mut secrets = self.0.lock().unwrap();
        secrets.insert(name.to_owned(), secret.to_vec());
        Ok(())
    }

    fn load(&self, name: &str) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
        let secrets = self.0.lock().unwrap();
        Ok(secrets.get(name).cloned().map(Zeroizing::new))
    }

    fn delete(&self, name: &str) -> io::Result<()> {
        self.0.lock().unwrap().remove(name);
        Ok(())
    }

    fn protect(&self, purpose: &str, secret: &[u8]) -> io::Result<Vec<u8>> {
        let name = format!("{purpose} {}", self.0.lock().unwrap().len());
        self.store(&name, secret)?;
        Ok(name.into_bytes())
    }

    fn unprotect(&self, purpose: &str, protected: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
        let name = String::from_utf8(protected.to_vec()).unwrap();
        assert!(name.starts_with(purpose));
        self.load(&name)?
            .ok_or(io::ErrorKind::PermissionDenied.into())
    }
}

/// A user who answers from a script.
#[derive(Default)]
struct User {
    secrets: VecDeque<String>,
    answer: Option<bool>,
    /// Numeric id and name in the simulated provider. Without one, the user refuses to sign in.
    account: String,
    is_screen: bool,
    output: String,
    errors: String,
}

impl Terminal for User {
    fn print(&mut self, text: &str) {
        self.output.push_str(text);
        self.output.push('\n');
    }

    fn warn(&mut self, text: &str) {
        self.errors.push_str(text);
        self.errors.push('\n');
    }

    fn data(&mut self, text: &str) -> io::Result<()> {
        self.output.push_str(text);
        Ok(())
    }

    fn is_screen(&self) -> bool {
        self.is_screen
    }

    fn secret(&mut self, _prompt: &str) -> io::Result<SecretString> {
        let secret = self.secrets.pop_front();
        secret
            .map(SecretString::from)
            .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "an unexpected question"))
    }

    fn browse(&mut self, url: &str) -> io::Result<()> {
        let (url, user) = (url.to_owned(), self.account.clone());
        if user.is_empty() {
            std::thread::spawn(move || refuse(&url));
        } else {
            std::thread::spawn(move || browser::sign_in(&url, &user));
        }
        Ok(())
    }

    fn confirm(&mut self, _question: &str) -> io::Result<Option<bool>> {
        Ok(self.answer)
    }
}

/// Goes back to the program at once, as the server does when the user refuses.
fn refuse(url: &str) {
    let value = |name: &str| {
        let start = url.find(name).unwrap() + name.len();
        url[start..].split('&').next().unwrap()
    };
    let mut stream = TcpStream::connect(format!("127.0.0.1:{}", value("&port="))).unwrap();
    let state = value("&state=");
    write!(
        stream,
        "GET /callback?state={state}&error=refused HTTP/1.1\r\n\r\n"
    )
    .unwrap();
}

struct Setup {
    dir: TempDir,
    store: MemoryStore,
    user: User,
}

impl Setup {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            store: MemoryStore::default(),
            user: User::default(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Runs a command in a folder and returns the exit code. The output of the previous one is
    /// cleared.
    fn run_in(&mut self, folder: &str, arguments: &[&str]) -> i32 {
        self.user.output.clear();
        self.user.errors.clear();
        let folder = self.path(folder);
        fs::create_dir_all(&folder).unwrap();
        let start = [OsString::from("kryv"), "-C".into(), folder.into()];
        execute(
            start
                .into_iter()
                .chain(arguments.iter().map(OsString::from)),
            Some(self.path("home")),
            Box::new(self.store.clone()),
            &mut self.user,
        )
    }

    fn ok(&mut self, arguments: &[&str]) -> String {
        let code = self.run_in("shop", arguments);
        assert_eq!(code, 0, "{arguments:?}: {}", self.user.errors);
        self.user.output.clone()
    }

    fn fails(&mut self, arguments: &[&str], expected: i32) -> String {
        let code = self.run_in("shop", arguments);
        assert_eq!(code, expected, "{arguments:?}: {}", self.user.errors);
        self.user.errors.clone()
    }

    fn types(&mut self, secrets: &[&str]) {
        self.user.secrets = secrets.iter().map(ToString::to_string).collect();
    }

    /// Creates and unlocks a vault, and returns the recovery key.
    fn vault(&mut self) -> String {
        self.types(&[PASSWORD, PASSWORD, PASSWORD]);
        let output = self.ok(&["init"]);
        self.ok(&["unlock"]);
        let mut lines = output.lines();
        lines
            .find(|line| line.len() > 40 && line.contains('-') && !line.contains(' '))
            .unwrap()
            .to_owned()
    }

    /// Also adds the `shop` repository as a project.
    fn project(&mut self) {
        self.vault();
        git(&self.path("shop"), &["init", "-q"]);
        self.ok(&["project", "add"]);
    }

    fn write(&self, file: &str, text: &str) {
        fs::write(self.path("shop").join(file), text).unwrap();
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.path("shop").join(file)).unwrap()
    }
}

fn git(folder: &Path, arguments: &[&str]) {
    let status = Command::new("git")
        .args(arguments)
        .current_dir(folder)
        .stdin(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
}

fn git_output(folder: &Path, arguments: &[&str]) -> String {
    let mut command = Command::new("git");
    let output = command
        .args(arguments)
        .current_dir(folder)
        .output()
        .unwrap();
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_lost_computer_is_recovered_from_a_backup() {
    let mut setup = Setup::new();
    let recovery = setup.vault();
    git(&setup.path("shop"), &["init", "-q"]);
    setup.ok(&["project", "add"]);
    let source = "# Payments\nKEY='fake value' # rotate yearly\nexport URL=\"a\\nb\"\n";
    setup.write(".env", source);
    setup.write(".env.local", "KEY=local\n");
    setup.ok(&["push"]);
    setup.ok(&["export", "../backup.kryv"]);
    let backup = fs::read(setup.path("backup.kryv")).unwrap();
    for text in ["fake value", "Payments", "shop", ".env"] {
        let found = backup
            .windows(text.len())
            .any(|part| part == text.as_bytes());
        assert!(!found, "the backup shows {text:?}");
    }

    fs::remove_dir_all(setup.path("home")).unwrap();
    fs::remove_dir_all(setup.path("shop")).unwrap();
    setup.store.0.lock().unwrap().clear();

    setup.types(&[&recovery.to_lowercase(), &recovery]);
    let output = setup.ok(&["import", "../backup.kryv", "--recovery"]);
    assert!(output.contains("1 project."), "{output}");
    setup.fails(&["status"], 3);
    setup.ok(&["unlock", "--recovery"]);

    // A new clone does not carry the id.
    git(&setup.path("shop"), &["init", "-q"]);
    setup.fails(&["pull"], 4);
    setup.ok(&["project", "link", "shop"]);
    setup.ok(&["pull"]);
    assert_eq!(setup.read(".env"), source);
    assert_eq!(setup.read(".env.local"), "KEY=local\n");
    assert_eq!(setup.read(".gitignore"), "/.env\n/.env.local\n");
}

#[test]
fn commands_never_unlock_the_vault_by_themselves() {
    let mut setup = Setup::new();
    for command in [&["unlock"][..], &["status"], &["push"], &["export", "x"]] {
        assert!(setup.fails(command, 4).contains("kryv init"));
    }
    setup.project();
    setup.ok(&["lock"]);
    setup.types(&[PASSWORD]);
    for command in [
        &["status"][..],
        &["push"],
        &["pull"],
        &["export", "x"],
        &["project", "list"],
        &["project", "add"],
    ] {
        assert!(setup.fails(command, 3).contains("kryv unlock"));
    }
    setup.fails(&["run", "--", "cmd"], 125);
    assert_eq!(
        setup.user.secrets.len(),
        1,
        "a command asked for the password"
    );
}

#[test]
fn credentials_are_checked_and_never_taken_from_arguments() {
    let mut setup = Setup::new();
    setup.types(&["password1"]);
    let errors = setup.fails(&["init"], 3);
    assert!(errors.contains("too easy"), "{errors}");
    setup.types(&[PASSWORD, "something else"]);
    setup.fails(&["init"], 2);
    assert!(!setup.path("home").exists());

    setup.vault();
    setup.fails(&["init"], 6);
    setup.types(&["not the password"]);
    setup.fails(&["unlock"], 3);
    setup.types(&["not a key"]);
    setup.fails(&["unlock", "--recovery"], 3);
    setup.fails(&["unlock", PASSWORD], 2);
    setup.fails(&["unlock", "--password", PASSWORD], 2);
}

#[test]
fn push_shows_names_only_and_asks_before_removing() {
    let mut setup = Setup::new();
    setup.project();
    setup.write(".env", "A=fake1\nB=fake2\nA=fake3\n");
    let errors = setup.fails(&["push", "--strict"], 6);
    assert!(errors.contains("A on lines 1, 3"), "{errors}");
    let output = setup.ok(&["push"]);
    assert!(output.contains(".env (new)\n  + B\n  + A\n"), "{output}");
    assert!(setup.user.errors.contains("A on lines 1, 3"));
    assert!(!format!("{output}{}", setup.user.errors).contains("fake"));

    setup.write(".env", "A=fake4\n");
    assert!(setup.ok(&["status"]).contains("edited on disk: A, B"));
    setup.fails(&["push"], 2);
    setup.user.answer = Some(false);
    setup.fails(&["push"], 1);
    assert!(setup.ok(&["status"]).contains("edited on disk: A, B"));
    let errors = setup.fails(&["pull"], 6);
    assert!(errors.contains(".env: A, B") && !errors.contains("fake"));
    setup.user.answer = Some(true);
    assert!(setup.ok(&["push"]).contains("  ~ A\n  - B\n"));
    assert!(setup.ok(&["status"]).contains(".env: up to date"));
    assert!(setup.ok(&["push"]).contains("already up to date"));

    setup.write(".env", "A=fake4\nfake-token\n");
    let errors = setup.fails(&["push"], 1);
    assert!(errors.contains("`.env`: line 2"), "{errors}");
    assert!(!errors.contains("fake-token"));
}

#[test]
fn files_in_git_have_their_own_exit_code() {
    let mut setup = Setup::new();
    setup.project();
    setup.write(".env", "A=1\n");
    git(&setup.path("shop"), &["add", "-f", ".env"]);
    setup.ok(&["push"]);
    assert!(setup.user.errors.contains("git tracks .env"));
    setup.write(".env", "A=2\n");
    let errors = setup.fails(&["pull", "--force"], 7);
    assert!(errors.contains("git rm --cached"), "{errors}");
}

#[cfg(windows)]
#[test]
fn files_that_cannot_be_written_are_explained() {
    use std::os::windows::fs::OpenOptionsExt;
    let mut setup = Setup::new();
    setup.project();
    setup.write(".env", "KEY=fake\n");
    setup.ok(&["push"]);
    setup.write(".env", "KEY=edited\n");
    let path = setup.path("shop").join(".env");
    let writable = fs::metadata(&path).unwrap().permissions();
    let mut permissions = writable.clone();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions).unwrap();
    let errors = setup.fails(&["pull", "--force"], 1);
    assert!(
        errors.contains("hint: the system refused access"),
        "{errors}"
    );
    fs::set_permissions(&path, writable).unwrap();

    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    let errors = setup.fails(&["pull", "--force"], 1);
    assert!(
        errors.contains("hint: another program is using the file"),
        "{errors}"
    );
    drop(held);
    setup.ok(&["pull", "--force"]);
    assert_eq!(setup.read(".env"), "KEY=fake\n");
}

#[test]
fn projects_are_managed() {
    let mut setup = Setup::new();
    setup.project();
    setup.write(".env", "A=1\n");
    setup.ok(&["push"]);
    setup.fails(&["project", "add"], 6);
    assert!(setup.ok(&["project", "list"]).contains("shop ["));

    setup.fails(&["project", "remove", "shop"], 2);
    setup.ok(&["project", "remove", "SHOP", "--yes"]);
    assert_eq!(setup.ok(&["project", "list"]), "No projects.\n");
    assert!(
        setup
            .ok(&["project", "list", "--deleted"])
            .contains("shop [")
    );
    setup.fails(&["status"], 4);
    setup.ok(&["project", "restore", "shop"]);
    assert!(setup.ok(&["status"]).contains(".env: up to date"));
    setup.fails(&["project", "restore", "shop"], 4);
    setup.fails(&["project", "link", "other"], 4);

    let scanned = setup.ok(&["project", "scan", "..", "--depth", "1"]);
    assert!(scanned.contains("linked to shop ["), "{scanned}");
    assert_eq!(setup.ok(&["project", "scan"]), scanned);
    setup.fails(&["project", "scan", "--depth", "1"], 2);

    assert_eq!(setup.run_in("loose", &["status"]), 4);
}

#[test]
fn lookalike_folders_need_a_decision() {
    let mut setup = Setup::new();
    setup.project();
    let remote = ["remote", "add", "origin", "https://github.com/acme/shop"];
    git(&setup.path("shop"), &remote);
    setup.write(".env", "A=1\n");
    setup.ok(&["push"]);

    let clone = setup.path("clone");
    fs::create_dir(&clone).unwrap();
    git(&clone, &["init", "-q"]);
    git(&clone, &remote);
    for command in [&["pull"][..], &["project", "add"]] {
        assert_eq!(setup.run_in("clone", command), 5);
        assert!(setup.user.errors.contains("same git remote as shop"));
    }
    assert_eq!(setup.run_in("clone", &["run", "--", "cmd"]), 125);
    assert!(!clone.join(".env").exists());
    let add = ["project", "add", "--new", "--name", "fork"];
    assert_eq!(setup.run_in("clone", &add), 0);
    assert!(setup.ok(&["project", "list"]).contains("fork ["));
}

#[test]
fn replacing_the_vault_is_explicit() {
    let mut setup = Setup::new();
    setup.project();
    setup.ok(&["export", "backup.kryv"]);
    setup.fails(&["export", "backup.kryv"], 1);
    setup.fails(&["import", "backup.kryv"], 6);
    setup.fails(&["import", "missing.kryv", "--replace"], 1);
    setup.types(&[PASSWORD]);
    let output = setup.ok(&["import", "backup.kryv", "--replace"]);
    assert!(output.contains("previous vault is now"), "{output}");
    setup.fails(&["status"], 3);
}

#[test]
fn a_forgotten_password_is_replaced_with_the_recovery_key() {
    let mut setup = Setup::new();
    setup.fails(&["password", "change"], 4);
    let recovery = setup.vault();
    let new = "fake cedar lantern orbit";

    setup.types(&["not the password", new, new]);
    setup.fails(&["password", "change"], 3);
    setup.types(&[PASSWORD, new, "something else"]);
    setup.fails(&["password", "change"], 2);

    setup.ok(&["lock"]);
    setup.types(&[&recovery]);
    setup.ok(&["unlock", "--recovery"]);
    setup.types(&[&recovery, new, new]);
    setup.ok(&["password", "change", "--recovery"]);
    setup.ok(&["project", "list"]);
    setup.ok(&["lock"]);
    setup.types(&[PASSWORD]);
    setup.fails(&["unlock"], 3);
    setup.types(&[new]);
    setup.ok(&["unlock"]);
}

#[test]
fn names_cannot_deceive_the_reader() {
    let mut setup = Setup::new();
    setup.vault();
    git(&setup.path("shop"), &["init", "-q"]);
    let name = "shop\u{202e}\nVault locked.";
    let shown = "shop\u{fffd}\u{fffd}Vault locked.";
    setup.ok(&["project", "add", "--name", name]);
    setup.write(".env", "KEY=fake\n");
    for command in [&["status"][..], &["project", "list"]] {
        let output = setup.ok(command);
        assert!(output.contains(shown), "{output:?}");
        assert!(!output.contains('\u{202e}'));
    }
    setup.run_in("copy", &["project", "link", "none\u{202e}\nhint: fake"]);
    let errors = &setup.user.errors;
    assert!(
        !errors.contains('\u{202e}') && !errors.contains("\nhint: fake"),
        "{errors:?}"
    );
}

#[test]
fn doctor_says_what_is_wrong_and_returns_a_code() {
    let mut setup = Setup::new();
    assert!(setup.ok(&["doctor"]).contains("kryv init"));
    setup.project();
    let output = setup.ok(&["doctor"]);
    assert!(output.contains("Vault: every record decrypts"), "{output}");
    setup.write(".env.kryv-0123456789abcdef", "KEY=fake\n");
    assert_eq!(setup.run_in("shop", &["doctor"]), 8);
    assert!(setup.user.output.contains("PROBLEM  Unfinished files"));
    assert_eq!(setup.run_in("shop", &["doctor", "--json"]), 8);
    let value: serde_json::Value = serde_json::from_str(&setup.user.output).unwrap();
    assert_eq!(value["ok"], false);
    let levels: Vec<_> = value["checks"].as_array().unwrap().iter().collect();
    assert!(levels.iter().any(|check| check["level"] == "problem"));
}

#[test]
fn json_has_names_and_states_but_no_values() {
    let mut setup = Setup::new();
    setup.project();
    setup.write(".env", "KEY=old-fake-value\n");
    setup.ok(&["push"]);
    setup.write(".env", "KEY=new-fake-value\n");
    let output = setup.ok(&["status", "--json"]);
    assert!(!output.contains("fake-value"));
    let value: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["name"], "shop");
    let expected = serde_json::json!([
        { "file": ".env", "state": "diskChanged", "keys": ["KEY"] }
    ]);
    assert_eq!(value["files"], expected);
    let output = setup.ok(&["project", "list", "--json"]);
    let list: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(list[0]["id"], value["id"]);
    assert_eq!(
        setup.ok(&["project", "list", "--deleted", "--json"]),
        "[]\n"
    );
}

#[test]
fn environments_are_compared_without_showing_values() {
    let mut setup = Setup::new();
    setup.project();
    setup.write(".env", "SAME=a\nURL=fake-one\nONLY=x\n");
    setup.write(".env.production", "SAME=a\nURL=fake-two\nNEW=y\n");
    setup.ok(&["push"]);
    let output = setup.ok(&["diff", ".env", ".env.production"]);
    let expected = "- .env\n+ .env.production\n  + NEW\n  - ONLY\n  ~ URL\n\
                    1 variable with the same value in both.\n";
    assert_eq!(output, expected);
    let output = setup.ok(&["diff", ".env", ".env.production", "--values"]);
    assert!(
        output.contains("  ~ URL\n      - fake-one\n      + fake-two\n"),
        "{output}"
    );

    fs::create_dir(setup.path("other")).unwrap();
    git(&setup.path("other"), &["init", "-q"]);
    fs::write(setup.path("other/.env"), "SAME=a\nURL=fake-one\n").unwrap();
    for command in [&["project", "add"][..], &["push"]] {
        assert_eq!(setup.run_in("other", command), 0);
    }
    let output = setup.ok(&["diff", "shop", "other:.env", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&output).unwrap();
    let expected = serde_json::json!({
        "differences": [{ "key": "ONLY", "state": "onlyInLeft" }],
        "same": ["SAME", "URL"],
    });
    assert_eq!(value, expected);
    let output = setup.ok(&["diff", "shop", "other", "--json", "--values"]);
    assert!(output.contains(r#""left": "x""#), "{output}");
    setup.fails(&["diff", ".env", "nobody"], 4);
    setup.fails(&["diff", ".env", ".env.test"], 4);
}

#[test]
fn the_example_file_is_compared_and_its_rules_checked() {
    let mut setup = Setup::new();
    setup.project();
    setup.write(
        ".env.example",
        "# Where payments go\n# @required @type=url\nPAY=\n# @type=port\nPORT=\n\
         PLAIN=\n# @optional\nDEBUG=\n# @required\nTOKEN=\nGONE=\n",
    );
    setup.write(".env", "PAY=fake-not-a-url\nPORT=80\nPLAIN=x\nEXTRA=y\n");
    setup.ok(&["push"]);
    let expected = "warning: TOKEN is required and has no value\n\
                    warning: PAY in .env is not a URL\n";
    assert_eq!(setup.user.errors, expected);
    let output = setup.ok(&["status"]);
    for line in [
        "  in the example but not here: GONE, TOKEN\n",
        "  not in the example: EXTRA\n",
        "  in the example without a comment: PLAIN, PORT\n",
        "  PAY in .env is not a URL\n",
    ] {
        assert!(output.contains(line), "{output}");
    }
    assert!(!output.contains("fake-not-a-url"));
    setup.ok(&["pull"]);
    assert_eq!(setup.user.errors, expected);
    let json = setup.ok(&["status", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["examples"][0]["extra"], serde_json::json!(["EXTRA"]));

    setup.write(".env", "PAY=https://pay.example\nPORT=80\nTOKEN=x\n");
    setup.ok(&["push", "--yes"]);
    assert_eq!(setup.user.errors, "");
}

#[test]
fn leaked_values_are_found_and_never_shown() {
    let mut setup = Setup::new();
    setup.vault();
    setup.fails(&["leaks"], 4);
    let shop = setup.path("shop");
    git(&shop, &["init", "-q"]);
    setup.ok(&["project", "add"]);
    setup.write(".env.example", "PUBLIC=fake-Default-1\n");
    setup.write(
        ".env",
        "OLD=fake-Old-Value-1\nNOW=fake-Now-Value-2\nSTAGED=fake-Staged-3\nSAFE=fake-Safe-4\n\
         SHORT=ab1\nPUBLIC=fake-Default-1\nEMPTY=\n",
    );
    setup.ok(&["push"]);
    let commit = |message: &str| {
        git(&shop, &["add", "-A", ":!.env"]);
        let user = ["-c", "user.name=T", "-c", "user.email=t@example.com"];
        let command = ["commit", "-q", "-m", message];
        git(&shop, &[&user[..], &command].concat());
    };
    setup.write("config.js", "const old = 'fake-Old-Value-1';\n");
    commit("one");
    setup.write("config.js", "const now = 'fake-Now-Value-2';\n");
    commit("two");
    setup.write("config.js", "const now = 'fake-Now-Value-2'; // moved\n");
    fs::create_dir(shop.join("sub dir")).unwrap();
    setup.write("sub dir/ñ.txt", "xfake-Staged-3x");
    git(&shop, &["add", "sub dir"]);

    assert_eq!(setup.run_in("shop", &["leaks", "--json"]), 8);
    let value: serde_json::Value = serde_json::from_str(&setup.user.output).unwrap();
    let leaks: Vec<_> = value["leaks"].as_array().unwrap().iter().collect();
    let found: Vec<_> = leaks
        .iter()
        .map(|leak| {
            (
                leak["key"].as_str().unwrap(),
                leak["path"].as_str().unwrap(),
                leak["tracked"].as_bool().unwrap(),
                leak["commit"].is_string(),
            )
        })
        .collect();
    let expected = [
        ("NOW", "config.js", true, true),
        ("OLD", "config.js", false, true),
        ("STAGED", "sub dir/ñ.txt", true, false),
    ];
    let mut found = found;
    found.sort_unstable();
    assert_eq!(found, expected);
    assert_eq!(value["skipped"], serde_json::json!(["PUBLIC", "SHORT"]));
    assert_eq!(value["incomplete"], false);
    let first = git_output(&shop, &["log", "--format=%H", "--reverse"]);
    for leak in leaks.iter().filter(|leak| leak["key"] == "OLD") {
        assert!(first.starts_with(leak["commit"].as_str().unwrap()));
    }

    assert_eq!(setup.run_in("shop", &["leaks"]), 8);
    let output = format!("{}{}", setup.user.output, setup.user.errors);
    assert!(output.contains("OLD of .env is in config.js (only in the history, since "));
    assert!(!output.contains("fake-"), "{output}");

    // A shallow clone says that it does not have everything.
    let source = format!("file://{}", shop.display().to_string().replace('\\', "/"));
    let clone = setup.path("shallow");
    git(
        &shop,
        &["clone", "-q", "--depth=1", &source, clone.to_str().unwrap()],
    );
    assert_eq!(setup.run_in("shallow", &["project", "link", "shop"]), 0);
    assert_eq!(setup.run_in("shallow", &["leaks", "--json"]), 8);
    let value: serde_json::Value = serde_json::from_str(&setup.user.output).unwrap();
    assert_eq!(value["incomplete"], true);
}

#[test]
fn previous_values_are_listed_and_restored() {
    let mut setup = Setup::new();
    setup.project();
    for value in ["fake-1", "fake-2", "fake-3"] {
        setup.write(".env", &format!("KEY={value}\nOTHER=x\n"));
        setup.ok(&["push"]);
    }
    let output = setup.ok(&["history", "KEY"]);
    assert!(output.starts_with("KEY in .env\n  1  until 20"), "{output}");
    assert!(!output.contains("fake-"));
    let output = setup.ok(&["history", "KEY", "--values"]);
    assert!(output.contains("     fake-2\n") && output.contains("     fake-1\n"));

    setup.ok(&["history", "KEY", "--restore", "2"]);
    setup.ok(&["pull"]);
    assert_eq!(setup.read(".env"), "KEY=fake-1\nOTHER=x\n");
    let output = setup.ok(&["history", "KEY", "--json", "--values"]);
    let value: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["versions"].as_array().unwrap().len(), 3);
    assert_eq!(value["versions"][0]["value"], "fake-3");

    // A deleted variable comes back with the value that it had.
    setup.write(".env", "OTHER=x\n");
    setup.ok(&["push", "--yes"]);
    assert!(setup.ok(&["history", "KEY"]).contains(", deleted on 20"));
    setup.ok(&["history", "KEY", "--restore", "1"]);
    setup.ok(&["pull"]);
    assert!(setup.read(".env").contains("KEY=fake-1"));

    setup.fails(&["history", "KEY", "--restore", "9"], 2);
    setup.fails(&["history", "KEY", "--restore", "0"], 2);
    setup.fails(&["history", "NOBODY"], 4);
    setup.fails(&["history", "KEY", "-f", ".env.test"], 4);
}

#[test]
fn variables_are_exported_with_the_rules_of_private_files() {
    let mut setup = Setup::new();
    setup.project();
    setup.write(".env", "KEY=\"fake 'a' $b\"\n");
    setup.write(".env.local", "LOCAL=fake\n");
    setup.ok(&["push"]);
    let target = setup.path("vars.txt");
    let name = target.to_str().unwrap();
    let output = setup.ok(&["export", "--format", "docker", name]);
    assert!(output.contains("NOT encrypted"));
    let text = fs::read_to_string(&target).unwrap();
    assert_eq!(text, "KEY=fake 'a' $b\nLOCAL=fake\n");
    // It never replaces a file.
    setup.fails(&["export", "--format", "json", name], 1);
    assert_eq!(fs::read_to_string(&target).unwrap(), text);

    // Inside the repository git has to ignore it, and .gitignore only has the env files.
    let export = ["export", "--format", "json", "vars.json", "-f", ".env"];
    let errors = setup.fails(&export, 7);
    assert!(errors.contains(".gitignore"), "{errors}");
    assert!(!setup.path("shop/vars.json").exists());
    setup.write(".gitignore", "vars.json\n");
    setup.ok(&export);
    let value: serde_json::Value = serde_json::from_str(&setup.read("vars.json")).unwrap();
    assert_eq!(value, serde_json::json!({ "KEY": "fake 'a' $b" }));

    let to_program = ["export", "--format", "shell", "-"];
    let output = setup.ok(&to_program);
    assert_eq!(
        output,
        "export KEY='fake '\\''a'\\'' $b'\nexport LOCAL='fake'\n"
    );
    setup.user.is_screen = true;
    let errors = setup.fails(&to_program, 2);
    assert!(errors.contains("on the screen"), "{errors}");
    assert_eq!(setup.user.output, "");

    setup.write(".env", "KEY=\"fake\nlines\"\n");
    setup.ok(&["push"]);
    let errors = setup.fails(&["export", "--format", "docker", "../b.txt"], 1);
    assert!(errors.contains("several lines") && !errors.contains("fake"));
    assert!(!setup.path("b.txt").exists());
}

#[test]
fn completions_are_written_for_each_shell() {
    let mut setup = Setup::new();
    for shell in ["powershell", "bash", "zsh", "fish"] {
        let script = setup.ok(&["completions", shell]);
        assert!(
            script.contains("doctor") && script.contains("kryv"),
            "{shell}"
        );
    }
    setup.fails(&["completions", "nonsense"], 2);
}

#[test]
fn account_commands_explain_what_is_missing() {
    let mut setup = Setup::new();
    setup.fails(&["sync"], 4);
    setup.vault();
    for command in [
        &["sync"][..],
        &["devices"],
        &["account"],
        &["logout"],
        &["account", "delete", "--yes"],
    ] {
        let errors = setup.fails(command, 3);
        assert!(errors.contains("kryv login"), "{errors}");
    }
    let errors = setup.fails(&["login", "--server", "http://sync.example"], 2);
    assert!(errors.contains("https://"), "{errors}");
    assert_eq!(setup.ok(&["account", "conflicts"]), "No conflicts.\n");
    setup.ok(&["lock"]);
    setup.fails(&["login", "--server", "https://sync.example"], 3);
}

#[test]
fn the_address_to_sign_in_has_a_clean_line() {
    let mut setup = Setup::new();
    // Nothing answers there, and nothing asks: the browser goes back at once.
    setup.run_in("shop", &["login", "--server", "http://localhost:9"]);
    let output = &setup.user.output;
    let start = "  http://localhost:9/v1/auth/start?";
    assert!(
        output.lines().any(|line| line.starts_with(start)),
        "{output}"
    );
    assert!(!output.contains('\u{fffd}'), "{output}");
}

fn new_secret_key(output: &str) -> String {
    let (_, rest) = output.split_once("Your new Secret Key is:").unwrap();
    rest.split_whitespace().next().unwrap().to_owned()
}

/// The whole life of an account, with two computers. See `server.rs` in kryv-core.
#[test]
#[ignore = "needs a server"]
fn an_account_is_used_from_two_computers() {
    let server = std::env::var("KRYV_TEST_SERVER").expect("KRYV_TEST_SERVER is not set");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let account = format!("{}:fake-ana", now.unwrap().as_micros());

    let mut one = Setup::new();
    one.user.account = account.clone();
    one.project();
    one.write(".env", "KEY=fake-one\n");
    one.ok(&["push", "--yes"]);
    one.types(&[PASSWORD]);
    one.user.answer = Some(true);
    let output = one.ok(&["login", "--server", &server, "--kit", "../kit.txt"]);
    assert!(output.contains("Signed in as fake-ana") && output.contains("Sent 3 changes."));
    let kit = fs::read_to_string(one.path("kit.txt")).unwrap();
    let secret_key = kit
        .lines()
        .find_map(|line| line.strip_prefix("Secret Key:  "))
        .unwrap()
        .to_owned();
    assert!(output.contains(&secret_key));
    assert_eq!(one.ok(&["sync"]), "Everything is up to date.\n");

    let mut two = Setup::new();
    two.user.account = account;
    two.types(&[PASSWORD, "FAKE"]);
    let errors = two.fails(&["login", "--server", &server], 3);
    assert!(errors.contains("--recovery-key"), "{errors}");
    two.types(&[PASSWORD, &secret_key]);
    let output = two.ok(&["login", "--server", &server]);
    assert!(!output.contains(&secret_key) && output.contains("Received 3 changes."));
    git(&two.path("shop"), &["init", "-q"]);
    two.ok(&["project", "link", "shop"]);
    two.ok(&["pull"]);
    assert_eq!(two.read(".env"), "KEY=fake-one\n");

    // The same variable in both.
    for (setup, value) in [(&mut one, "KEY=fake-1\n"), (&mut two, "KEY=fake-2\n")] {
        setup.write(".env", value);
        setup.ok(&["push", "--yes"]);
        setup.ok(&["sync"]);
    }
    assert!(two.user.errors.contains("kryv account conflicts"));
    let output = two.ok(&["account", "conflicts"]);
    assert!(output.contains("KEY in .env of shop") && !output.contains("fake-2"));
    let output = two.ok(&["account", "conflicts", "--values"]);
    assert!(output.contains("fake-1") && output.contains("fake-2"));
    let id = output[1..9].to_owned();
    two.ok(&["account", "resolve", &id, "--keep", "mine"]);
    two.ok(&["sync"]);
    one.ok(&["sync"]);
    one.ok(&["pull", "--force"]);
    assert_eq!(one.read(".env"), "KEY=fake-2\n");

    let output = one.ok(&["account"]);
    assert!(output.contains("Plan: free, with 5 projects and 2 computers"));
    assert!(output.contains("shop: synchronized"), "{output}");
    let json: serde_json::Value =
        serde_json::from_str(&one.ok(&["account", "show", "--json"])).unwrap();
    assert_eq!(json["projects"][0]["state"], "synced");
    let devices = one.ok(&["devices", "list", "--json"]);
    let devices: serde_json::Value = serde_json::from_str(&devices).unwrap();
    let other = devices
        .as_array()
        .unwrap()
        .iter()
        .find(|it| it["current"] == false);
    let other = other.unwrap()["id"].as_str().unwrap();
    one.ok(&["devices", "remove", &other[..8], "--yes"]);
    assert!(
        one.user.errors.contains("kryv account new-key"),
        "{}",
        one.user.errors
    );
    let errors = two.fails(&["sync"], 3);
    assert!(errors.contains("removed from the account"), "{errors}");

    // Without saying that the secrets are saved, nothing changes.
    one.user.answer = Some(false);
    one.types(&[PASSWORD]);
    let output = one.ok(&["account", "new-key"]);
    assert!(output.contains("Nothing has changed"), "{output}");
    let first = new_secret_key(&output);
    one.ok(&["account", "new-key", "--cancel"]);
    one.fails(&["account", "new-key", "--cancel"], 2);
    one.user.answer = Some(true);
    one.types(&[PASSWORD]);
    let output = one.ok(&["account", "new-key"]);
    assert!(output.contains("The key was changed"), "{output}");
    let secret_key = new_secret_key(&output);
    assert_ne!(first, secret_key);
    one.write(".env", "KEY=fake-3\n");
    one.ok(&["push", "--yes"]);
    one.ok(&["sync"]);

    let errors = two.fails(&["login"], 3);
    assert!(errors.contains("kryv account new-key"), "{errors}");
    two.types(&[PASSWORD, &first]);
    two.fails(&["account", "new-key"], 3);
    two.types(&[PASSWORD, &secret_key]);
    let output = two.ok(&["account", "new-key"]);
    assert!(!output.contains(&secret_key), "{output}");
    two.ok(&["sync"]);
    two.ok(&["pull", "--force"]);
    assert_eq!(two.read(".env"), "KEY=fake-3\n");

    // The second computer does not know yet, and its user only has the new recovery key.
    one.types(&[PASSWORD]);
    let output = one.ok(&["account", "new-key"]);
    let (_, rest) = output.split_once("Your new recovery key is:").unwrap();
    let recovery = rest.split_whitespace().next().unwrap().to_owned();
    let another = "another fake password";
    two.types(&[&recovery, another, another]);
    let output = two.ok(&["account", "new-key", "--recovery-key"]);
    assert!(
        output.contains("Your Secret Key is:") && !output.contains(&recovery),
        "{output}"
    );
    two.ok(&["sync"]);
    one.ok(&["sync"]);

    let output = one.ok(&["account", "sign-in", "recovery-codes"]);
    let codes = output.lines().filter(|line| line.contains('-'));
    assert_eq!(codes.take_while(|line| !line.contains(' ')).count(), 8);
    let output = one.ok(&["account", "sign-in"]);
    assert!(output.contains("GitHub\n") && output.contains("8 recovery codes left"));
    let errors = one.fails(
        &[
            "account",
            "sign-in",
            "disconnect-github",
            "--with",
            "github",
        ],
        1,
    );
    assert!(errors.contains("add passkeys"), "{errors}");

    one.ok(&["account", "exclude", "shop"]);
    one.ok(&["sync"]);
    two.ok(&["sync"]);
    assert!(two.ok(&["account"]).contains("only in this computer"));
    two.ok(&["logout"]);
    one.ok(&["account", "delete", "--yes"]);
    one.fails(&["account"], 3);
    assert!(one.ok(&["project", "list"]).contains("shop"));
}
