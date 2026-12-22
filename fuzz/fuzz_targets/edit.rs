#![no_main]

use std::collections::BTreeMap;

use kryv_inject::{Document, parse};
use libfuzzer_sys::fuzz_target;
use secrecy::{ExposeSecret, SecretString};

fn values(document: &Document) -> BTreeMap<String, String> {
    let entries = document.entries();
    entries
        .map(|entry| {
            (
                entry.key().to_owned(),
                entry.value().expose_secret().to_owned(),
            )
        })
        .collect()
}

// What editing variables in the application and writing the file does: values and comments go into
// a file that already has other lines, and only what was edited may change.
fuzz_target!(|input: (&str, Vec<(&str, &str, Option<&str>)>)| {
    let (source, edits) = input;
    let Ok(mut document) = parse(source) else {
        return;
    };
    document.keep_last();
    let mut expected = values(&document);
    for (key, value, comment) in edits {
        let before = document.render();
        let secret = SecretString::from(value);
        if document.set(key, &secret, comment).is_ok() {
            expected.insert(key.to_owned(), value.to_owned());
        } else {
            assert_eq!(document.render().expose_secret(), before.expose_secret());
        }
        let text = document.render();
        let reread = parse(text.expose_secret()).expect("the file is still valid");
        assert_eq!(values(&reread), expected);
        assert!(reread.duplicates().is_empty());
    }
    let layout = document.layout();
    let empty = parse(&layout).expect("the layout is valid");
    assert!(
        empty
            .entries()
            .all(|entry| entry.value().expose_secret().is_empty())
    );
});
