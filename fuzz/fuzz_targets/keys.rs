#![no_main]

use kryv_crypto::ServerKeys;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    if let Ok(keys) = ServerKeys::from_bytes(bytes) {
        assert_eq!(keys.to_bytes(), bytes);
    }
});
