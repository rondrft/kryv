//! Secrets in the place of each system. The messages never have the value of one.

#![allow(clippy::unwrap_used, missing_docs)]

use std::fmt::Debug;
use std::io;
use std::process;

use kryv_platform::{delete_secret, load_secret, store_secret};

/// Says which step failed, and what the system answered.
#[track_caller]
fn done<T>(step: &str, result: io::Result<T>) -> T {
    result.unwrap_or_else(|error| panic!("{step}: {:?}, {error}", error.kind()))
}

/// Reads a secret, and checks that it is the expected one.
#[track_caller]
fn expect(step: &str, name: &str, expected: Option<&[u8]>) {
    let found = done(step, load_secret(name));
    let found = found.as_ref().map(|secret| secret.as_slice());
    let length = |secret: Option<&[u8]>| secret.map(<[u8]>::len);
    assert!(
        found == expected,
        "{step}: found a secret of {:?} bytes instead of one of {:?}",
        length(found),
        length(expected)
    );
}

/// Forgets a secret on drop, so that a failed test leaves nothing in the system.
struct Forgotten<'a>(&'a str);

impl Drop for Forgotten<'_> {
    fn drop(&mut self) {
        let _ = delete_secret(self.0);
    }
}

#[test]
fn secrets_are_stored_replaced_and_forgotten() {
    let name = format!("Kryv/test/{}", process::id());
    let _forgotten = Forgotten(&name);
    expect("reading before storing", &name, None);
    done("storing", store_secret(&name, b"first"));
    expect("reading what was stored", &name, Some(b"first"));
    done("replacing", store_secret(&name, b"the second"));
    expect("reading what replaced it", &name, Some(b"the second"));
    done("forgetting", delete_secret(&name));
    // Not even the one from before the change.
    expect("reading after forgetting", &name, None);
    done("forgetting again", delete_secret(&name));
    done("storing again", store_secret(&name, b"third"));
    expect("reading what was stored again", &name, Some(b"third"));
}

#[test]
fn secrets_with_a_nul_in_the_name_are_rejected() {
    #[track_caller]
    fn rejected<T: Debug>(step: &str, result: io::Result<T>) {
        let kind = result.map(drop).map_err(|error| error.kind());
        assert_eq!(kind, Err(io::ErrorKind::InvalidInput), "{step}");
    }
    let name = format!("Kryv/test/{}\0nul", process::id());
    rejected("storing", store_secret(&name, b"fake"));
    rejected("reading", load_secret(&name));
    rejected("forgetting", delete_secret(&name));
}
