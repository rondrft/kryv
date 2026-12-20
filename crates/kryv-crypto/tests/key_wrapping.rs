#![allow(clippy::unwrap_used, missing_docs)]

use kryv_crypto::{Aad, Error, IndexField, KdfParams, RecoveryKey, VaultKey, WrappedKey};
use secrecy::{ExposeSecret, SecretString};

const PASSWORD: &str = "not-a-real-password";

fn same_key(a: &VaultKey, b: &VaultKey) -> bool {
    let index = |key: &VaultKey| {
        key.subkeys()
            .unwrap()
            .1
            .blind_index(IndexField::Remote, b"probe")
    };
    index(a) == index(b)
}

#[test]
fn password_wrap_round_trip_and_rejections() {
    let key = VaultKey::generate().unwrap();
    let params = KdfParams::floor().unwrap();
    let password = SecretString::from(PASSWORD);
    let wrapped = key.wrap_with_password(&password, &params).unwrap();
    let stored = WrappedKey::from_bytes(&wrapped.to_bytes()).unwrap();

    let unwrapped = VaultKey::unwrap_with_password(&stored, &password, &params).unwrap();
    assert!(same_key(&key, &unwrapped));

    let wrong = SecretString::from("also-not-a-real-password");
    assert_eq!(
        VaultKey::unwrap_with_password(&stored, &wrong, &params).unwrap_err(),
        Error::Decrypt
    );

    let other_salt = KdfParams::floor().unwrap();
    assert_eq!(
        VaultKey::unwrap_with_password(&stored, &password, &other_salt).unwrap_err(),
        Error::Decrypt
    );
}

#[test]
fn recovery_wrap_round_trip_and_rejections() {
    let key = VaultKey::generate().unwrap();
    let recovery = RecoveryKey::generate().unwrap();
    let wrapped = key.wrap_with_recovery(&recovery).unwrap();

    let typed = RecoveryKey::parse(recovery.to_display().expose_secret()).unwrap();
    let unwrapped = VaultKey::unwrap_with_recovery(&wrapped, &typed).unwrap();
    assert!(same_key(&key, &unwrapped));

    let other = RecoveryKey::generate().unwrap();
    assert_eq!(
        VaultKey::unwrap_with_recovery(&wrapped, &other).unwrap_err(),
        Error::Decrypt
    );
}

#[test]
fn every_modified_byte_of_a_wrapped_key_is_rejected() {
    let key = VaultKey::generate().unwrap();
    let recovery = RecoveryKey::generate().unwrap();
    let bytes = key.wrap_with_recovery(&recovery).unwrap().to_bytes();

    for at in 0..bytes.len() {
        let mut modified = bytes.clone();
        modified[at] ^= 1;
        let result = WrappedKey::from_bytes(&modified)
            .and_then(|wrapped| VaultKey::unwrap_with_recovery(&wrapped, &recovery));
        assert!(result.is_err(), "byte {at} is not authenticated");
    }
    assert!(WrappedKey::from_bytes(&bytes[1..]).is_err());
    assert!(WrappedKey::from_bytes(&[]).is_err());
}

#[test]
fn records_do_not_open_under_another_vault_key() {
    let aad = Aad::new("variable", &[1; 16], 1);
    let (a, _) = VaultKey::generate().unwrap().subkeys().unwrap();
    let (b, _) = VaultKey::generate().unwrap().subkeys().unwrap();
    let sealed = a.seal(&aad, b"value").unwrap();
    assert_eq!(b.open(&aad, &sealed).unwrap_err(), Error::Decrypt);
}
