#![no_main]

//! The example file of a cloned repository, whose comments have rules, against any value.

use kryv_inject::{descriptions, parse, rules};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: (&str, &str)| {
    let (source, value) = input;
    let Ok(example) = parse(source) else {
        return;
    };
    let described = descriptions(&example);
    let rules = rules(&example);
    for entry in example.entries() {
        if let Some(rule) = rules.get(entry.key()) {
            let _ = rule.check(value);
            // Starts with something that no message has.
            let marked = format!("\u{1}value{value}");
            let issue = rule.check(&marked).map(|issue| issue.to_string());
            let shows = issue.is_some_and(|text| text.contains("\u{1}value"));
            assert!(!shows || source.contains("\u{1}value"));
        }
        let _ = described.get(entry.key());
    }
});
