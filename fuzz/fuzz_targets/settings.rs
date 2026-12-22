#![no_main]

use kryv_project::fuzz_settings;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|text: &str| fuzz_settings(text));
