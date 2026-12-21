#![no_main]

use kryv_project::fuzz_signals;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| fuzz_signals(bytes));
