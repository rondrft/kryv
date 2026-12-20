#![allow(clippy::unwrap_used, missing_docs)]

use std::sync::LazyLock;

use kryv_crypto::{Aad, IndexField, IndexKey, RecordKey, VaultKey};
use proptest::prelude::*;

static KEYS: LazyLock<(RecordKey, IndexKey)> =
    LazyLock::new(|| VaultKey::generate().unwrap().subkeys().unwrap());

const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;

#[test]
fn sealing_twice_uses_different_nonces() {
    let aad = Aad::new("variable", &[0; 16], 1);
    let a = KEYS.0.seal(&aad, b"value").unwrap();
    let b = KEYS.0.seal(&aad, b"value").unwrap();
    assert_ne!(a[..NONCE_LEN], b[..NONCE_LEN]);
    assert_ne!(a[NONCE_LEN..], b[NONCE_LEN..]);
}

#[test]
fn associated_data_must_match() {
    let id = [7; 16];
    let aad = || Aad::new("variable", &id, 3).bytes(b"parent").int(10);
    let sealed = KEYS.0.seal(&aad(), b"value").unwrap();
    assert!(KEYS.0.open(&aad(), &sealed).is_ok());

    for other in [
        Aad::new("project", &id, 3).bytes(b"parent").int(10),
        Aad::new("variable", &[8; 16], 3).bytes(b"parent").int(10),
        Aad::new("variable", &id, 4).bytes(b"parent").int(10),
        Aad::new("variable", &id, 3).bytes(b"other!").int(10),
        Aad::new("variable", &id, 3).bytes(b"parent").int(11),
        Aad::new("variable", &id, 3).bytes(b"parent"),
        aad().int(0),
        aad().optional(None),
    ] {
        assert!(KEYS.0.open(&other, &sealed).is_err());
    }
}

#[test]
fn field_boundaries_are_unambiguous() {
    let base = || Aad::new("variable", &[0; 16], 1);
    let sealed = KEYS.0.seal(&base().bytes(b"ab").bytes(b"c"), b"").unwrap();
    assert!(
        KEYS.0
            .open(&base().bytes(b"a").bytes(b"bc"), &sealed)
            .is_err()
    );

    let absent = KEYS.0.seal(&base().optional(None), b"").unwrap();
    assert!(KEYS.0.open(&base().optional(Some(b"")), &absent).is_err());
}

#[test]
fn blind_index_is_deterministic_and_separated_by_field() {
    let index = |field, value: &[u8]| KEYS.1.blind_index(field, value);
    let remote = index(IndexField::Remote, b"same");
    assert_eq!(remote, index(IndexField::Remote, b"same"));
    assert_ne!(remote, index(IndexField::Remote, b"different"));
    assert_ne!(remote, index(IndexField::RootCommit, b"same"));
}

proptest! {
    #[test]
    fn round_trip(id: [u8; 16], version: u64, plaintext: Vec<u8>) {
        let aad = Aad::new("variable", &id, version);
        let sealed = KEYS.0.seal(&aad, &plaintext).unwrap();
        prop_assert_eq!(sealed.len(), plaintext.len() + NONCE_LEN + TAG_LEN);
        let opened = KEYS.0.open(&aad, &sealed).unwrap();
        prop_assert_eq!(opened.as_slice(), plaintext.as_slice());
    }

    // Covers the nonce, the ciphertext and the tag, since the position spans the whole blob.
    #[test]
    fn any_flipped_bit_is_detected(
        plaintext: Vec<u8>,
        position: prop::sample::Index,
        bit in 0u8..8,
    ) {
        let aad = Aad::new("variable", &[0; 16], 1);
        let mut sealed = KEYS.0.seal(&aad, &plaintext).unwrap();
        let at = position.index(sealed.len());
        sealed[at] ^= 1 << bit;
        prop_assert!(KEYS.0.open(&aad, &sealed).is_err());
    }

    #[test]
    fn truncation_is_detected(plaintext: Vec<u8>, length: prop::sample::Index) {
        let aad = Aad::new("variable", &[0; 16], 1);
        let sealed = KEYS.0.seal(&aad, &plaintext).unwrap();
        prop_assert!(KEYS.0.open(&aad, &sealed[..length.index(sealed.len())]).is_err());
    }

    #[test]
    fn arbitrary_input_never_opens(sealed: Vec<u8>) {
        let aad = Aad::new("variable", &[0; 16], 1);
        prop_assert!(KEYS.0.open(&aad, &sealed).is_err());
    }
}
