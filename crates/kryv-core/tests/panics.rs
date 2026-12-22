#![allow(clippy::unwrap_used, missing_docs)]

use std::env;
use std::process::Command;

const CHILD: &str = "KRYV_TEST_PANIC";

#[test]
fn a_panic_shows_no_data() {
    if env::var_os(CHILD).is_some() {
        kryv_core::hide_panic_messages();
        let secret = String::from("ñ-fake-secret");
        let end = secret.len();
        // Inside the first letter, which the usual message explains by quoting the text.
        let _ = std::hint::black_box(&secret[1..end]);
        return;
    }
    let output = Command::new(env::current_exe().unwrap())
        .args(["--exact", "--nocapture", "a_panic_shows_no_data"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(errors.contains("internal error at"), "{errors}");
    assert!(errors.contains("panics.rs"), "{errors}");
    assert!(!errors.contains("fake-secret"), "{errors}");
}
