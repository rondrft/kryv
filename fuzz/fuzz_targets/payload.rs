#![no_main]

use kryv_vault::fuzz_payload;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| fuzz_payload(bytes));
