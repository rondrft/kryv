#![no_main]

use kryv_sync::fuzz_answer;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| fuzz_answer(bytes));
