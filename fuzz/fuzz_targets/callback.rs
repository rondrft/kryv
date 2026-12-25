#![no_main]

use kryv_sync::fuzz_callback;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|target: &str| fuzz_callback(target));
