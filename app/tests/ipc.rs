//! Sends messages as the window would, with the real permissions.

#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::fs;
use std::time::Duration;

use common::{Machine, PASSWORD, unlocked};
use kryv_app::{Appearance, SavedAppearance, Shield, Updates, commands};
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
use tauri::webview::InvokeRequest;
use tauri::{App, WebviewWindow, WebviewWindowBuilder};

/// Where the page of the application is.
const OWN_PAGE: &str = if cfg!(windows) {
    "http://tauri.localhost"
} else {
    "tauri://localhost"
};

struct Window {
    window: WebviewWindow<MockRuntime>,
    _app: App<MockRuntime>,
    machine: Machine,
}

fn window() -> Window {
    let machine = unlocked(Duration::from_secs(600));
    let mut context = tauri::generate_context!("tauri.conf.json", test = true);
    context.config_mut().app.windows.clear();
    let app = mock_builder()
        .invoke_handler(commands::handler())
        .manage(machine.app.clone())
        .manage(Shield::load(
            machine.dir.path().join("settings/shield.json"),
        ))
        .manage(Updates::load(
            &machine.dir.path().join("settings"),
            "0.1.0",
            || (),
        ))
        .manage(SavedAppearance::load(
            machine.dir.path().join("settings/appearance.json"),
        ))
        .build(context)
        .unwrap();
    let window = WebviewWindowBuilder::new(&app, "main", Default::default());
    Window {
        machine,
        window: window.build().unwrap(),
        _app: app,
    }
}

fn invoke(
    window: &WebviewWindow<MockRuntime>,
    origin: &str,
    command: &str,
    arguments: Value,
) -> Result<Value, Value> {
    let request = InvokeRequest {
        cmd: command.to_owned(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: origin.parse().unwrap(),
        body: InvokeBody::Json(arguments),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_owned(),
    };
    let response = get_ipc_response(window, request)?;
    Ok(response.deserialize().unwrap())
}

impl Window {
    fn send(&self, command: &str, arguments: Value) -> Result<Value, Value> {
        self.send_from(OWN_PAGE, command, arguments)
    }

    fn send_from(&self, origin: &str, command: &str, arguments: Value) -> Result<Value, Value> {
        invoke(&self.window, origin, command, arguments)
    }

    fn add_project(&self) -> String {
        let folder = self.machine.clone_to("shop");
        fs::write(folder.join(".env"), "A=fake-value\n").unwrap();
        self.machine.app.add_folder(&folder).unwrap();
        let projects = self.send("list_projects", json!({})).unwrap();
        projects[0]["id"].as_str().unwrap().to_owned()
    }

    /// Adds a project and stores its file.
    fn save_project(&self) -> String {
        let id = self.add_project();
        let arguments = json!({ "project": id, "replace": false });
        self.send("preview_save", arguments).unwrap();
        self.send("save_to_vault", json!({ "project": id }))
            .unwrap();
        id
    }
}

#[test]
fn malformed_ids_are_rejected_by_every_command_that_takes_one() {
    let window = window();
    let id = window.add_project();
    let malformed = [
        json!(""),
        json!("1"),
        json!(format!("{id}0")),
        json!(format!(" {id}")),
        json!("../../../../../../etc/passwd/xx"),
        json!("zz".repeat(16)),
        json!("é".repeat(16)),
        json!("0".repeat(1_000_000)),
        json!(1),
        json!(null),
        json!([id]),
        json!({ "id": id }),
    ];
    let commands = [
        ("project_detail", "project", json!({})),
        ("link_folder", "project", json!({})),
        ("preview_save", "project", json!({ "replace": false })),
        ("save_to_vault", "project", json!({})),
        ("write_files", "project", json!({ "overwrite": true })),
        ("set_delivery", "project", json!({ "mode": "run" })),
        ("reveal_value", "variable", json!({})),
        ("copy_value", "variable", json!({})),
        ("variable_history", "variable", json!({})),
        ("reveal_version", "variable", json!({ "version": id })),
        ("reveal_version", "version", json!({ "variable": id })),
        (
            "restore_version",
            "version",
            json!({ "variable": id, "rev": 1 }),
        ),
        ("compare", "left", json!({ "right": id })),
        ("compare", "right", json!({ "left": id })),
        ("find_leaks", "project", json!({})),
        ("copy_run_command", "project", json!({})),
        ("accept_detection", "project", json!({ "token": 1 })),
        (
            "add_variable",
            "file",
            json!({ "key": "B", "value": "x", "description": "" }),
        ),
        (
            "edit_variable",
            "variable",
            json!({ "rev": 1, "value": "x" }),
        ),
        ("delete_variable", "variable", json!({ "rev": 1 })),
        ("undo_edit", "project", json!({})),
        ("revoke_device", "device", json!({})),
        ("replace_device", "device", json!({})),
        ("remove_passkey", "passkey", json!({})),
        ("set_synchronized", "project", json!({ "isSynced": true })),
        ("reveal_conflict", "variable", json!({ "isMine": true })),
        ("resolve_conflict", "variable", json!({ "keepMine": true })),
    ];
    for (command, name, arguments) in commands {
        for value in &malformed {
            let mut arguments = arguments.clone();
            arguments[name] = value.clone();
            let error = window.send(command, arguments).unwrap_err();
            let is_rejected = error["kind"] == "invalid" || error.is_string();
            assert!(is_rejected, "{command}: {error}");
        }
        let error = window.send(command, arguments).unwrap_err();
        assert!(error.is_string(), "{command} without {name}: {error}");
    }
    for value in &malformed {
        let arguments = json!({ "choices": [[value, 1]] });
        assert!(window.send("load_projects", arguments).is_err());
    }
}

#[test]
fn well_formed_ids_of_nothing_are_not_found() {
    let window = window();
    let id = "0".repeat(32);
    for (command, arguments) in [
        ("project_detail", json!({ "project": id })),
        ("link_folder", json!({ "project": id })),
        ("preview_save", json!({ "project": id, "replace": false })),
        ("write_files", json!({ "project": id, "overwrite": true })),
        ("set_delivery", json!({ "project": id, "mode": "files" })),
        ("reveal_value", json!({ "variable": id })),
        ("copy_value", json!({ "variable": id })),
        ("reveal_version", json!({ "variable": id, "version": id })),
        (
            "restore_version",
            json!({ "variable": id, "rev": 1, "version": id }),
        ),
        ("compare", json!({ "left": id, "right": id })),
        ("find_leaks", json!({ "project": id })),
        ("copy_run_command", json!({ "project": id })),
        ("accept_detection", json!({ "project": id, "token": 1 })),
        (
            "add_variable",
            json!({ "file": id, "key": "B", "value": "x", "description": "" }),
        ),
        ("edit_variable", json!({ "variable": id, "rev": 1 })),
        ("delete_variable", json!({ "variable": id, "rev": 1 })),
    ] {
        let error = window.send(command, arguments).unwrap_err();
        assert_eq!(error["kind"], "notFound", "{command}");
    }
}

#[test]
fn out_of_range_values_are_rejected() {
    let window = window();
    let id = window.add_project();
    for token in [json!(-1), json!(1.5), json!(4_294_967_296_u64), json!("1")] {
        for (command, arguments) in [
            ("accept_detection", json!({ "project": id, "token": token })),
            ("dismiss_detection", json!({ "token": token })),
            ("add_folder", json!({ "asNew": token })),
            ("add_watch_folder", json!({ "token": token })),
            ("load_projects", json!({ "choices": [[id, token]] })),
        ] {
            let error = window.send(command, arguments).unwrap_err();
            assert!(error.is_string(), "{command}: {error}");
        }
    }
    for token in [0, 999, u32::MAX] {
        for (command, arguments) in [
            ("accept_detection", json!({ "project": id, "token": token })),
            ("dismiss_detection", json!({ "token": token })),
            ("add_folder", json!({ "asNew": token })),
            ("add_watch_folder", json!({ "token": token })),
            ("load_projects", json!({ "choices": [[id, token]] })),
        ] {
            let error = window.send(command, arguments).unwrap_err();
            assert_eq!(error["kind"], "notFound", "{command}");
        }
    }
    for choices in [json!([]), json!(vec![(&id, 1); 501])] {
        let error = window.send("load_projects", json!({ "choices": choices }));
        assert_eq!(error.unwrap_err()["kind"], "invalid");
    }
    for mode in [json!("Run"), json!("other"), json!(0), json!(null)] {
        let arguments = json!({ "project": id, "mode": mode });
        assert!(window.send("set_delivery", arguments).is_err());
    }
    let arguments = json!({ "project": id, "replace": "yes" });
    assert!(window.send("preview_save", arguments).is_err());
    let arguments = json!({ "project": id, "overwrite": 1 });
    assert!(window.send("write_files", arguments).is_err());
}

#[test]
fn bad_credentials_are_rejected_without_repeating_them() {
    let window = window();
    let long = "fake-secret ".repeat(1000);
    let proofs = [
        json!({ "kind": "password", "secret": long }),
        json!({ "kind": "recovery", "secret": long }),
        json!({ "kind": "recovery", "secret": "fake-secret" }),
        json!({ "kind": "password", "secret": "" }),
        json!({ "kind": "password" }),
        json!({ "kind": "recentRecovery" }),
        json!({ "kind": "other", "secret": "x" }),
        json!({}),
        json!(null),
    ];
    for proof in proofs {
        for (command, arguments) in [
            ("unlock", json!({ "proof": proof })),
            (
                "change_password",
                json!({ "proof": proof, "password": "fake plum tractor lemon" }),
            ),
            (
                "restore_backup",
                json!({ "proof": proof, "replace": false }),
            ),
        ] {
            let error = window.send(command, arguments).unwrap_err().to_string();
            assert!(!error.contains("fake-secret"), "{command}: {error}");
        }
    }
    for command in ["password_strength", "create_vault"] {
        let error = window.send(command, json!({ "password": long }));
        assert!(!error.unwrap_err().to_string().contains("fake-secret"));
    }
    let arguments = json!({
        "proof": { "kind": "password", "secret": PASSWORD },
        "password": "short",
    });
    let error = window.send("change_password", arguments).unwrap_err();
    assert_eq!(error["kind"], "weakPassword");
    let error = window.send(
        "create_vault",
        json!({ "password": "fake plum tractor lemon" }),
    );
    assert!(error.is_err(), "replaced a vault");
}

#[test]
fn values_leave_only_through_reveal() {
    let window = window();
    let id = window.add_project();
    let arguments = json!({ "project": id, "replace": false });
    let preview = window.send("preview_save", arguments).unwrap();
    window
        .send("save_to_vault", json!({ "project": id }))
        .unwrap();
    let detail = window
        .send("project_detail", json!({ "project": id }))
        .unwrap();
    let list = window.send("list_projects", json!({})).unwrap();
    for response in [&preview, &detail, &list] {
        assert!(!response.to_string().contains("fake-value"));
    }
    let variable = &detail["files"][0]["variables"][0]["id"];
    let value = window.send("reveal_value", json!({ "variable": variable }));
    assert_eq!(value.unwrap(), "fake-value");

    window.send("lock", json!({})).unwrap();
    let error = window.send("reveal_value", json!({ "variable": variable }));
    assert_eq!(error.unwrap_err()["kind"], "locked");
    let state = window.send("vault_state", json!({})).unwrap();
    assert_eq!(state["unlocked"], false);
    assert_eq!(state["exists"], true);
}

#[test]
fn variables_are_edited_and_the_last_edit_is_undone() {
    let window = window();
    let project = window.save_project();
    let detail = || {
        let arguments = json!({ "project": project });
        window.send("project_detail", arguments).unwrap()
    };
    let first = detail();
    assert_eq!(first["lastEdit"], json!(null));
    let file = &first["files"][0];
    let variable = &file["variables"][0];
    let undo = || window.send("undo_edit", json!({ "project": project }));
    assert_eq!(undo().unwrap_err()["kind"], "stale");

    let value = "fake \"new\"\nvalue";
    let arguments = json!({
        "variable": variable["id"],
        "rev": variable["rev"],
        "value": value,
        "description": "What it is",
    });
    window.send("edit_variable", arguments.clone()).unwrap();
    let error = window.send("edit_variable", arguments).unwrap_err();
    assert_eq!(error["kind"], "stale");
    let edited = detail();
    assert_eq!(edited["lastEdit"], json!({ "key": "A", "kind": "changed" }));
    assert_eq!(edited["files"][0]["state"], "vaultChanged");
    assert_eq!(
        edited["files"][0]["variables"][0]["description"],
        "What it is"
    );
    assert!(!edited.to_string().contains("fake"));
    let reveal = || window.send("reveal_value", json!({ "variable": variable["id"] }));
    assert_eq!(reveal().unwrap(), value);
    undo().unwrap();
    assert_eq!(reveal().unwrap(), "fake-value");
    assert_eq!(undo().unwrap_err()["kind"], "stale");

    let arguments = json!({ "file": file["id"], "key": "B", "value": "fake-b", "description": "" });
    window.send("add_variable", arguments.clone()).unwrap();
    let error = window.send("add_variable", arguments).unwrap_err();
    assert_eq!(error["kind"], "duplicate");
    let current = detail();
    let added = &current["files"][0]["variables"][1];
    let arguments = json!({ "variable": added["id"], "rev": added["rev"] });
    window.send("delete_variable", arguments).unwrap();
    assert_eq!(
        detail()["files"][0]["variables"].as_array().unwrap().len(),
        1
    );
    undo().unwrap();
    assert_eq!(
        detail()["files"][0]["variables"].as_array().unwrap().len(),
        2
    );

    let arguments = json!({ "variable": added["id"], "rev": 3 });
    window.send("delete_variable", arguments).unwrap();
    window.send("lock", json!({})).unwrap();
    assert_eq!(undo().unwrap_err()["kind"], "locked");
    window
        .machine
        .app
        .unlock(common::password(PASSWORD))
        .unwrap();
    assert_eq!(undo().unwrap_err()["kind"], "stale", "kept after locking");
}

#[test]
fn bad_edits_are_rejected_without_repeating_values() {
    let window = window();
    let project = window.save_project();
    let arguments = json!({ "project": project });
    let detail = window.send("project_detail", arguments.clone()).unwrap();
    let file = &detail["files"][0]["id"];
    let variable = &detail["files"][0]["variables"][0]["id"];
    let long = "fake-secret".repeat(6000);
    let long_text = "a".repeat(1025);

    let add = |key: Value, value: Value, description: Value| {
        let arguments =
            json!({ "file": file, "key": key, "value": value, "description": description });
        window.send("add_variable", arguments).unwrap_err()
    };
    for key in [
        "",
        " ",
        "B C",
        "B=1",
        "#B",
        "B\n",
        "\0",
        "ñ",
        &"B".repeat(257),
    ] {
        assert_eq!(add(json!(key), json!("x"), json!(""))["kind"], "invalid");
    }
    assert_eq!(
        add(json!("B"), json!("x"), json!(long_text))["kind"],
        "invalid"
    );
    for error in [
        add(json!("B"), json!(long), json!("")),
        add(json!("B"), json!("fake-secret\0"), json!("")),
        add(json!("B"), json!(["fake-secret"]), json!("")),
        add(json!("B"), json!(null), json!("")),
        add(json!(null), json!("fake-secret"), json!("")),
        add(json!("B"), json!("fake-secret"), json!(null)),
    ] {
        assert!(!error.to_string().contains("fake-secret"), "{error}");
    }

    for (name, value) in [
        ("rev", json!(-1)),
        ("rev", json!("1")),
        ("rev", json!(null)),
        ("rev", json!(0)),
        ("rev", json!(2)),
        ("value", json!(long)),
        ("value", json!("fake-secret\0")),
        ("value", json!(1)),
        ("description", json!(long_text)),
        ("description", json!(["fake-secret"])),
    ] {
        let mut arguments = json!({ "variable": variable, "rev": 1, "value": "x" });
        arguments[name] = value;
        let error = window.send("edit_variable", arguments).unwrap_err();
        assert!(
            !error.to_string().contains("fake-secret"),
            "{name}: {error}"
        );
    }
    let error = window.send("delete_variable", json!({ "variable": variable, "rev": 2 }));
    assert_eq!(error.unwrap_err()["kind"], "stale");
    assert_eq!(window.send("project_detail", arguments).unwrap(), detail);
}

#[test]
fn other_pages_and_undeclared_commands_are_refused() {
    let window = window();
    let remote = window.send_from("https://evil.example", "list_projects", json!({}));
    assert!(remote.is_err());
    let arguments = json!({ "project": "0".repeat(32) });
    let remote = window.send_from("https://evil.example", "undo_edit", arguments);
    assert!(remote.unwrap_err().is_string(), "it reached the command");
    for command in ["plugin:window|create", "plugin:webview|create_webview", "x"] {
        assert!(window.send(command, json!({})).is_err(), "{command}");
    }
}

#[test]
fn only_known_appearances_are_accepted_and_kept() {
    let window = window();
    let file = window.machine.dir.path().join("settings/appearance.json");
    let valid = json!({ "theme": "light", "translucent": false, "material": "mica" });
    for (name, value) in [
        ("theme", json!("blue")),
        ("theme", json!("Dark")),
        ("theme", json!(1)),
        ("translucent", json!("yes")),
        ("translucent", json!(1)),
        ("translucent", json!(null)),
        ("material", json!("glass")),
        ("material", json!("")),
        ("material", json!("a".repeat(1_000_000))),
        ("path", json!("C:\\elsewhere.json")),
    ] {
        let mut appearance = valid.clone();
        appearance[name] = value;
        let arguments = json!({ "appearance": appearance });
        assert!(window.send("set_appearance", arguments).is_err(), "{name}");
    }
    assert!(window.send("set_appearance", json!({})).is_err());
    assert!(!file.exists());

    let arguments = json!({ "appearance": valid });
    window.send("set_appearance", arguments).unwrap();
    let saved = SavedAppearance::load(file.clone()).get();
    assert_eq!(serde_json::to_value(saved).unwrap(), valid);

    for damaged in ["", "{", "[]", r#"{"theme":"blue"}"#, "\0\0\0"] {
        fs::write(&file, damaged).unwrap();
        let appearance = SavedAppearance::load(file.clone()).get();
        assert_eq!(appearance, Appearance::default(), "{damaged}");
    }
}

#[test]
fn oversized_and_mistyped_inputs_are_rejected_at_once() {
    let window = window();
    let id = window.add_project();
    let huge = "a".repeat(8 * 1024 * 1024);
    let started = std::time::Instant::now();
    for value in [
        json!(huge),
        json!(42),
        json!([id]),
        json!({ "id": id }),
        json!(null),
    ] {
        for (command, arguments) in [
            ("project_detail", json!({ "project": value })),
            ("reveal_value", json!({ "variable": value })),
            ("copy_run_command", json!({ "project": value })),
            ("save_to_vault", json!({ "project": value })),
        ] {
            assert!(window.send(command, arguments).is_err(), "{command}");
        }
    }
    let long = "x".repeat(1025);
    for (command, arguments) in [
        ("password_strength", json!({ "password": long })),
        (
            "unlock",
            json!({ "proof": { "kind": "password", "secret": long } }),
        ),
        (
            "unlock",
            json!({ "proof": { "kind": "recovery", "secret": huge } }),
        ),
    ] {
        let error = window.send(command, arguments).unwrap_err();
        assert!(
            !error.to_string().contains("xxxx"),
            "{command} repeated the input"
        );
    }
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn concurrent_commands_leave_the_vault_consistent() {
    let window = window();
    let id = window.add_project();
    let arguments = json!({ "project": id, "replace": false });
    window.send("preview_save", arguments).unwrap();
    window
        .send("save_to_vault", json!({ "project": id }))
        .unwrap();
    let threads: Vec<_> = (0..8)
        .map(|number| {
            let (webview, id) = (window.window.clone(), id.clone());
            std::thread::spawn(move || {
                let send = |command: &str, arguments: Value| {
                    invoke(&webview, OWN_PAGE, command, arguments)
                };
                for _ in 0..20 {
                    let detail = send("project_detail", json!({ "project": id })).unwrap();
                    let variable = detail["files"][0]["variables"][0]["id"].clone();
                    let value = send("reveal_value", json!({ "variable": variable }));
                    assert_eq!(value.unwrap(), "fake-value");
                    let mode = if number % 2 == 0 { "run" } else { "files" };
                    let arguments = json!({ "project": id, "mode": mode });
                    send("set_delivery", arguments).unwrap();
                    send("list_projects", json!({})).unwrap();
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    let projects = window.send("list_projects", json!({})).unwrap();
    assert_eq!(projects.as_array().unwrap().len(), 1);
}

#[test]
fn previous_values_are_listed_without_them_and_restored() {
    let window = window();
    let project = window.save_project();
    let detail = || {
        let arguments = json!({ "project": project });
        window.send("project_detail", arguments).unwrap()["files"][0]["variables"][0].clone()
    };
    let id = detail()["id"].clone();
    let history = || window.send("variable_history", json!({ "variable": id }));
    assert_eq!(history().unwrap(), json!([]));
    let arguments = json!({ "variable": id, "rev": detail()["rev"], "value": "fake-new" });
    window.send("edit_variable", arguments).unwrap();
    let versions = history().unwrap();
    assert_eq!(versions.as_array().unwrap().len(), 1);
    assert!(!versions.to_string().contains("fake"));

    let version = &versions[0]["id"];
    let arguments = json!({ "variable": id, "version": version });
    let value = window.send("reveal_version", arguments).unwrap();
    assert_eq!(value, "fake-value");
    let restore = json!({ "variable": id, "rev": detail()["rev"], "version": version });
    let is_changed = window.send("restore_version", restore.clone()).unwrap();
    assert_eq!(is_changed, true);
    let is_changed = window.send("restore_version", restore.clone()).unwrap();
    assert_eq!(is_changed, false, "it already has that value");
    let reveal = || window.send("reveal_value", json!({ "variable": id }));
    assert_eq!(reveal().unwrap(), "fake-value");
    window
        .send("undo_edit", json!({ "project": project }))
        .unwrap();
    assert_eq!(reveal().unwrap(), "fake-new");
    let error = window.send("restore_version", restore).unwrap_err();
    assert_eq!(error["kind"], "stale");
}

#[test]
fn comparisons_examples_and_leaks_have_no_values() {
    let window = window();
    let folder = window.machine.dir.path().join("shop");
    let project = window.add_project();
    fs::write(folder.join(".env"), "A=fake-Value-1\nPORT=fake-port\n").unwrap();
    fs::write(folder.join(".env.local"), "A=fake-Value-2\nB=fake-b\n").unwrap();
    fs::write(
        folder.join(".env.example"),
        "# @type=port\nPORT=\n# Needed\nC=\n",
    )
    .unwrap();
    fs::write(folder.join("notes.txt"), "it was fake-Value-1").unwrap();
    let status = std::process::Command::new("git")
        .args(["add", "notes.txt"])
        .current_dir(&folder)
        .status();
    assert!(status.unwrap().success());
    let arguments = json!({ "project": project, "replace": false });
    window.send("preview_save", arguments).unwrap();
    window
        .send("save_to_vault", json!({ "project": project }))
        .unwrap();

    let detail = window
        .send("project_detail", json!({ "project": project }))
        .unwrap();
    let example = &detail["examples"][0];
    assert_eq!(example["example"], ".env.example");
    assert_eq!(example["missing"], json!(["C"]));
    assert_eq!(example["extra"], json!(["A", "B"]));
    assert_eq!(example["invalid"][0]["key"], "PORT");
    assert_eq!(example["invalid"][0]["file"], ".env");

    let files = &detail["files"];
    let arguments = json!({ "left": files[0]["id"], "right": files[1]["id"] });
    let comparison = window.send("compare", arguments).unwrap();
    let keys: Vec<_> = comparison["differences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|it| (&it["key"], it["left"].is_string(), it["right"].is_string()))
        .collect();
    let expected = [
        (&json!("A"), true, true),
        (&json!("B"), false, true),
        (&json!("PORT"), true, false),
    ];
    assert_eq!(keys, expected);

    let leaks = window
        .send("find_leaks", json!({ "project": project }))
        .unwrap();
    assert_eq!(leaks["leaks"].as_array().unwrap().len(), 1);
    assert_eq!(leaks["leaks"][0]["path"], "notes.txt");
    assert_eq!(leaks["leaks"][0]["isTracked"], true);
    for response in [&detail, &comparison, &leaks] {
        assert!(!response.to_string().contains("fake-"), "{response}");
    }
}

#[test]
fn the_page_can_show_secrets_in_captures_only_if_the_user_wants() {
    let window = window();
    assert_eq!(window.send("hides_secrets", json!({})).unwrap(), true);
    window
        .send("cover_screen", json!({ "hasSecret": true }))
        .unwrap();
    window
        .send("set_hides_secrets", json!({ "isOn": false }))
        .unwrap();
    assert_eq!(window.send("hides_secrets", json!({})).unwrap(), false);
}

#[test]
fn the_page_can_show_the_report_with_a_locked_vault() {
    let window = window();
    window.send("lock", json!({})).unwrap();
    let report = window.send("diagnostic_report", json!({})).unwrap();
    let report = report.as_str().unwrap();
    assert!(report.contains("Program: application\n"), "{report}");
    assert!(report.contains("Contents: locked\n"), "{report}");
}

#[test]
fn the_page_can_ask_about_updates() {
    let window = window();
    let updates = window.send("updates", json!({})).unwrap();
    assert_eq!(updates["version"], "0.1.0");
    assert_eq!(updates["isAutomatic"], false);
    let version = json!({ "version": "9.9.9" });
    let error = window.send("install_update", version).unwrap_err();
    assert_eq!(error["kind"], "stale");
}

#[test]
fn without_an_account_its_commands_say_so_and_use_no_network() {
    let window = window();
    let id = window.save_project();
    assert_eq!(window.send("account", json!({})).unwrap(), json!(null));
    assert_eq!(window.send("conflicts", json!({})).unwrap(), json!([]));
    window.send("cancel_sign_in", json!({})).unwrap();
    window.send("forget_new_key", json!({})).unwrap();
    let password = json!({ "kind": "password", "password": PASSWORD, "secretKey": null, "isWithoutSecretKey": false });
    for (command, arguments, kind) in [
        ("synchronize", json!({}), "signedOut"),
        ("devices", json!({}), "signedOut"),
        ("revoke_device", json!({ "device": id }), "signedOut"),
        ("ways_in", json!({}), "signedOut"),
        ("add_passkey", json!({ "name": "Fake key" }), "signedOut"),
        ("add_passkey", json!({ "name": " " }), "invalid"),
        ("create_recovery_codes", json!({}), "signedOut"),
        ("disconnect_github", json!({}), "signedOut"),
        ("sign_out", json!({}), "signedOut"),
        ("delete_account", json!({}), "signedOut"),
        (
            "change_secret_key",
            json!({ "password": PASSWORD, "isUsed": true }),
            "signedOut",
        ),
        (
            "prepare_new_key",
            json!({ "password": PASSWORD }),
            "signedOut",
        ),
        ("finish_new_key", json!({}), "signedOut"),
        (
            "accept_new_key",
            json!({ "password": PASSWORD, "secretKey": null }),
            "signedOut",
        ),
        (
            "set_synchronized",
            json!({ "project": id, "isSynced": false }),
            "signedOut",
        ),
        ("replace_device", json!({ "device": id }), "stale"),
        (
            "turn_on_sync",
            json!({ "password": PASSWORD, "usesSecretKey": true }),
            "stale",
        ),
        (
            "join_account",
            json!({ "proof": password, "replace": true }),
            "stale",
        ),
        (
            "reveal_conflict",
            json!({ "variable": id, "isMine": true }),
            "stale",
        ),
    ] {
        let error = window.send(command, arguments).unwrap_err();
        assert_eq!(error["kind"], kind, "{command}: {error}");
        assert!(!error.to_string().contains(PASSWORD));
    }
}

#[test]
fn a_sign_in_needs_a_known_method_and_a_safe_server() {
    let window = window();
    for server in [
        "",
        "http://sync.example",
        "https://user:fake@sync.example",
        "file:///c:/windows",
    ] {
        let arguments = json!({ "server": server, "method": "github", "again": false });
        let error = window.send("sign_in", arguments).unwrap_err();
        assert_eq!(error["kind"], "other", "{server}: {error}");
    }
    let long = format!("https://{}.example", "a".repeat(600));
    let arguments = json!({ "server": long, "method": "github", "again": false });
    let error = window.send("sign_in", arguments).unwrap_err();
    assert_eq!(error["kind"], "invalid");
    let arguments = json!({ "server": "https://sync.example", "method": "email", "again": false });
    assert!(window.send("sign_in", arguments).unwrap_err().is_string());
}
