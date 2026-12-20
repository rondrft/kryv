#![allow(clippy::unwrap_used, missing_docs)]

use kryv_crypto::{Error, IndexField, SessionKey, SessionWindow, VaultKey};

const WINDOW: SessionWindow = SessionWindow {
    issued_at: 1_000,
    expires_at: 2_000,
};

fn probe(key: &VaultKey) -> [u8; 32] {
    let (_, index) = key.subkeys().unwrap();
    index.blind_index(IndexField::Remote, b"probe")
}

#[test]
fn a_session_opens_only_inside_its_window() {
    let key = VaultKey::generate().unwrap();
    let session = SessionKey::generate().unwrap();
    let sealed = key.seal_session(&session, b"vault", WINDOW).unwrap();
    let stored = SessionKey::from_bytes(session.expose()).unwrap();

    for now in [1_000, 1_999] {
        let (opened, window) = VaultKey::open_session(&sealed, &stored, b"vault", now).unwrap();
        assert_eq!(window, WINDOW);
        assert_eq!(probe(&opened), probe(&key));
    }
    for now in [i64::MIN, 999, 2_000, i64::MAX] {
        let result = VaultKey::open_session(&sealed, &stored, b"vault", now);
        assert_eq!(result.unwrap_err(), Error::SessionExpired);
    }
}

#[test]
fn every_byte_of_a_session_is_authenticated() {
    let key = VaultKey::generate().unwrap();
    let session = SessionKey::generate().unwrap();
    let sealed = key.seal_session(&session, b"vault", WINDOW).unwrap();

    for at in 0..sealed.len() {
        let mut modified = sealed.clone();
        modified[at] ^= 1;
        let result = VaultKey::open_session(&modified, &session, b"vault", 1_500);
        assert_eq!(result.unwrap_err(), Error::Decrypt, "byte {at}");
    }
    let other = SessionKey::generate().unwrap();
    assert!(VaultKey::open_session(&sealed, &other, b"vault", 1_500).is_err());
    assert!(VaultKey::open_session(&sealed, &session, b"other", 1_500).is_err());
    assert!(VaultKey::open_session(&[], &session, b"vault", 1_500).is_err());
    assert!(SessionKey::from_bytes(&[0; 31]).is_err());
}
