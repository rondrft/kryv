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
        if let Some(rule) = rules.get(entry.key())
            && let Some(issue) = rule.check(value)
        {
            let text = issue.to_string();
            // The text of a rule may be in the message, but the value never.
            assert!(
                value.len() < 8 || !text.contains(value) || source.contains(value),
                "{issue:?} {input:?}"
            );
        }
        let _ = described.get(entry.key());
    }
});
