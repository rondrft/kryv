use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use secrecy::{ExposeSecret, SecretString};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::aead::{self, OVERHEAD};
use crate::random::{KEY_LEN, Key, random_key, try_key};
use crate::{Aad, Error, KdfParams, RecoveryKey, Result, SyncKeys};

const RECORDS_INFO: &[u8] = b"kryv/v1/records";
const BLIND_INDEX_INFO: &[u8] = b"kryv/v1/blind-index";
const RECOVERY_KEK_INFO: &[u8] = b"kryv/v1/recovery-kek";
const NEXT_KEK_INFO: &[u8] = b"kryv/v1/next-kek";

const PASSWORD_WRAP_AAD: &[u8] = b"kryv/v1/wrap/password";
const RECOVERY_WRAP_AAD: &[u8] = b"kryv/v1/wrap/recovery";
const NEXT_WRAP_AAD: &[u8] = b"kryv/v1/wrap/next";

const WRAP_VERSION: u8 = 1;
const SEALED_KEY_LEN: usize = KEY_LEN + OVERHEAD;

/// The random key at the root of a vault.
#[derive(Debug)]
pub struct VaultKey(Key);

impl VaultKey {
    /// Generates the key for a new vault.
    pub fn generate() -> Result<Self> {
        random_key().map(Self)
    }

    /// Wraps the key under the master password. The parameters are authenticated with it.
    pub fn wrap_with_password(
        &self,
        password: &SecretString,
        params: &KdfParams,
    ) -> Result<WrappedKey> {
        self.wrap(&params.derive_kek(password)?, &password_aad(params))
    }

    /// Recovers the key from the master password.
    pub fn unwrap_with_password(
        wrapped: &WrappedKey,
        password: &SecretString,
        params: &KdfParams,
    ) -> Result<Self> {
        Self::unwrap(
            wrapped,
            &params.derive_kek(password)?,
            &password_aad(params),
        )
    }

    /// Wraps the key under the recovery key.
    pub fn wrap_with_recovery(&self, recovery: &RecoveryKey) -> Result<WrappedKey> {
        self.wrap(
            &subkey(recovery.key(), RECOVERY_KEK_INFO)?,
            RECOVERY_WRAP_AAD,
        )
    }

    /// Recovers the key from the recovery key.
    pub fn unwrap_with_recovery(wrapped: &WrappedKey, recovery: &RecoveryKey) -> Result<Self> {
        Self::unwrap(
            wrapped,
            &subkey(recovery.key(), RECOVERY_KEK_INFO)?,
            RECOVERY_WRAP_AAD,
        )
    }

    /// Wraps the key that will take the place of this one. It only makes sense inside the vault that this
    /// one opens.
    pub fn wrap_next(&self, next: &Self) -> Result<WrappedKey> {
        next.wrap(&subkey(&self.0, NEXT_KEK_INFO)?, NEXT_WRAP_AAD)
    }

    /// Recovers the key that will take the place of this one.
    pub fn unwrap_next(&self, wrapped: &WrappedKey) -> Result<Self> {
        Self::unwrap(wrapped, &subkey(&self.0, NEXT_KEK_INFO)?, NEXT_WRAP_AAD)
    }

    /// Derives the keys that encrypt records and compute blind indexes.
    pub fn subkeys(&self) -> Result<(RecordKey, IndexKey)> {
        Ok((
            RecordKey(subkey(&self.0, RECORDS_INFO)?),
            IndexKey(subkey(&self.0, BLIND_INDEX_INFO)?),
        ))
    }

    pub(crate) fn wrap(&self, kek: &Key, aad: &[u8]) -> Result<WrappedKey> {
        aead::seal(kek, aad, self.0.expose_secret()).map(WrappedKey)
    }

    pub(crate) fn unwrap(wrapped: &WrappedKey, kek: &Key, aad: &[u8]) -> Result<Self> {
        Self::from_slice(&aead::open(kek, aad, &wrapped.0)?)
    }

    /// Derives the keys that protect what other devices receive.
    pub fn sync_keys(&self) -> Result<SyncKeys> {
        SyncKeys::derive(&self.0)
    }

    /// Whether both are the same key.
    pub fn is_same(&self, other: &Self) -> bool {
        // Comparing a hash of each is enough to keep the time from depending on the key.
        let hash = |key: &Self| crate::sha256(&[key.expose()]);
        hash(self) == hash(other)
    }

    pub(crate) fn from_slice(bytes: &[u8]) -> Result<Self> {
        try_key(|key| {
            if bytes.len() != KEY_LEN {
                return Err(Error::MalformedWrappedKey);
            }
            key.copy_from_slice(bytes);
            Ok(())
        })
        .map(Self)
    }

    pub(crate) fn expose(&self) -> &[u8; KEY_LEN] {
        self.0.expose_secret()
    }
}

fn password_aad(params: &KdfParams) -> Vec<u8> {
    [PASSWORD_WRAP_AAD, &params.to_bytes()].concat()
}

pub(crate) fn subkey(key: &Key, info: &[u8]) -> Result<Key> {
    try_key(|out| {
        Hkdf::<Sha256>::new(None, key.expose_secret())
            .expand(info, out)
            .map_err(|_| Error::KeyDerivation)
    })
}

/// A [`VaultKey`] encrypted under a password or a recovery key. Safe to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrappedKey(Vec<u8>);

impl WrappedKey {
    /// Encodes the wrapped key for storage.
    pub fn to_bytes(&self) -> Vec<u8> {
        [&[WRAP_VERSION], self.0.as_slice()].concat()
    }

    /// Decodes a stored wrapped key.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        match bytes {
            [WRAP_VERSION, sealed @ ..] if sealed.len() == SEALED_KEY_LEN => {
                Ok(Self(sealed.to_vec()))
            }
            _ => Err(Error::MalformedWrappedKey),
        }
    }
}

/// Encrypts and decrypts individual records.
#[derive(Debug)]
pub struct RecordKey(pub(crate) Key);

impl RecordKey {
    /// Encrypts under a fresh random nonce. Returns `nonce || ciphertext || tag`.
    pub fn seal(&self, aad: &Aad, plaintext: &[u8]) -> Result<Vec<u8>> {
        aead::seal(&self.0, aad.as_bytes(), plaintext)
    }

    /// Decrypts a record, failing if it or its associated data was modified.
    pub fn open(&self, aad: &Aad, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        aead::open(&self.0, aad.as_bytes(), sealed)
    }
}

/// Which value a blind index covers. Equal values in different fields do not match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum IndexField {
    /// Normalized git remote.
    Remote,
    /// Hash of the repository's first commit.
    RootCommit,
}

impl IndexField {
    fn label(self) -> &'static [u8] {
        match self {
            Self::Remote => b"remote\0",
            Self::RootCommit => b"root-commit\0",
        }
    }
}

/// Computes keyed hashes that allow equality lookups without storing the value.
#[derive(Debug)]
pub struct IndexKey(Key);

impl IndexKey {
    /// Returns the blind index of `value` within `field`.
    pub fn blind_index(&self, field: IndexField, value: &[u8]) -> [u8; 32] {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.0.expose_secret())
            .expect("HMAC accepts keys of any length");
        mac.update(field.label());
        mac.update(value);
        mac.finalize().into_bytes().into()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn fixed_vault_key() -> VaultKey {
        VaultKey(
            try_key(|key| {
                *key = [0x42; KEY_LEN];
                Ok(())
            })
            .unwrap(),
        )
    }

    // The expected values below were computed with OpenSSL 4.1.0 (`openssl kdf ... HKDF` and
    // `openssl mac ... HMAC`). Changing them breaks every existing vault.
    #[test]
    fn subkeys_known_answer() {
        let (records, index) = fixed_vault_key().subkeys().unwrap();
        assert_eq!(
            *records.0.expose_secret(),
            [
                0xc6, 0xea, 0xd6, 0x6d, 0xc7, 0xbd, 0x36, 0x99, 0x2a, 0x7d, 0x0d, 0xa1, 0x1a, 0x7d,
                0x6b, 0xac, 0x41, 0x92, 0x7c, 0x06, 0xdb, 0x0c, 0x9a, 0xb8, 0x35, 0xdb, 0x68, 0xe6,
                0xb1, 0x7a, 0x4a, 0x47,
            ]
        );
        assert_eq!(
            *index.0.expose_secret(),
            [
                0x8e, 0xe8, 0x58, 0xe7, 0x64, 0x07, 0xa0, 0x72, 0xaf, 0x8f, 0x86, 0x83, 0xe8, 0xdc,
                0xbb, 0x37, 0x7c, 0x4f, 0x7a, 0xad, 0x44, 0x19, 0xf4, 0xaf, 0x76, 0x7b, 0xb1, 0xd3,
                0x86, 0xae, 0x7a, 0x51,
            ]
        );
    }

    #[test]
    fn blind_index_known_answer() {
        let (_, index) = fixed_vault_key().subkeys().unwrap();
        assert_eq!(
            index.blind_index(IndexField::Remote, b"github.com/acme/carrito"),
            [
                0x6a, 0x3b, 0xa7, 0xbd, 0x60, 0xca, 0x42, 0x66, 0x73, 0x6f, 0xf3, 0x18, 0x55, 0xc0,
                0x3b, 0x7e, 0x30, 0x7e, 0x49, 0x99, 0xaa, 0x69, 0x32, 0x44, 0x43, 0x14, 0x6e, 0x1c,
                0xf6, 0x94, 0x15, 0xb3,
            ]
        );
    }

    #[test]
    fn debug_output_is_redacted() {
        let key = fixed_vault_key();
        let (records, index) = key.subkeys().unwrap();
        let output = format!("{key:?} {records:?} {index:?}");
        assert!(output.contains("REDACTED"));
        assert!(!output.contains("66"), "{output}");
        assert!(!output.contains("42"), "{output}");
    }
}
