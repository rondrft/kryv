#![no_main]

use kryv_platform::path_list::{contains, insert, remove};
use libfuzzer_sys::fuzz_target;

// What installing and uninstalling do to the `PATH` of the user, whatever it holds.
fuzz_target!(|input: (Vec<u16>, Vec<u16>)| {
    let (text, folder) = input;
    let mut changed = text.clone();
    match insert(&mut changed, &folder) {
        Some(true) => {
            assert!(contains(&changed, &folder));
            assert!(changed.starts_with(&text));
            assert!(remove(&mut changed, &folder));
        }
        Some(false) => assert!(contains(&text, &folder)),
        None => {}
    }
    assert_eq!(changed, text);
    remove(&mut changed, &folder);
    assert!(changed.len() <= text.len());
});
