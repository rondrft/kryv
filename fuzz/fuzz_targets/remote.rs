#![no_main]

use kryv_project::fuzz_remote;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|url: &str| fuzz_remote(url));
