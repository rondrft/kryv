#![cfg(feature = "watch")]
#![allow(clippy::unwrap_used, missing_docs)]

use std::fs;
use std::sync::mpsc::channel;
use std::time::Duration;

use kryv_project::Watcher;

#[test]
fn a_new_repository_is_reported_once_and_builds_are_not() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("old/node_modules/a")).unwrap();
    fs::create_dir_all(dir.path().join("old/src")).unwrap();
    let (sender, receiver) = channel();
    let mut watcher = Watcher::new(move || sender.send(()).unwrap()).unwrap();
    watcher.add(dir.path()).unwrap();

    for number in 0..50 {
        let name = format!("old/node_modules/a/{number}.js");
        fs::write(dir.path().join(name), "").unwrap();
        let name = format!("old/src/{number}.rs");
        fs::write(dir.path().join(name), "").unwrap();
    }
    // The folders themselves change when files appear in them, so one report is fine.
    let _ = receiver.recv_timeout(Duration::from_secs(2));
    assert!(receiver.recv_timeout(Duration::from_secs(1)).is_err());

    fs::create_dir_all(dir.path().join("shop/.git")).unwrap();
    for name in ["HEAD", "config"] {
        fs::write(dir.path().join("shop/.git").join(name), "").unwrap();
    }
    receiver.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(receiver.recv_timeout(Duration::from_secs(1)).is_err());
    fs::write(dir.path().join("shop/.env"), "A=1").unwrap();
    receiver.recv_timeout(Duration::from_secs(5)).unwrap();
}
