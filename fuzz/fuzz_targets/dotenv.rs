#![no_main]

use kryv_inject::{Document, descriptions, parse};
use libfuzzer_sys::fuzz_target;
use secrecy::ExposeSecret;

fn pairs(document: &Document) -> Vec<(&str, &str)> {
    let entries = document.entries();
    entries
        .map(|entry| (entry.key(), entry.value().expose_secret()))
        .collect()
}

fuzz_target!(|source: &str| {
    let Ok(mut document) = parse(source) else {
        return;
    };
    assert_eq!(document.render().expose_secret(), source);
    descriptions(&document);

    // What a push followed by a pull does.
    document.keep_last();
    let mut rebuilt = parse(&document.layout()).expect("the layout is valid");
    for entry in document.entries() {
        rebuilt
            .set(entry.key(), entry.value(), None)
            .expect("the value can be written");
    }
    let text = rebuilt.render();
    let reread = parse(text.expose_secret()).expect("the result is valid");
    assert_eq!(pairs(&reread), pairs(&document));
});
