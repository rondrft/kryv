use zeroize::Zeroizing;

use crate::keys::subkey;
use crate::random::{Key, try_key};
use crate::{Error, Result, aead};

const COMPUTER_KEK_INFO: &[u8] = b"kryv/v1/computer-kek";
const COMPUTER_AAD: &[u8] = b"kryv/v1/computer";

/// A random key that stays in one computer, for what must not work in another one. Only the systems
/// that do not offer it themselves need it.
#[derive(Debug)]
pub struct ComputerKey(Key);

impl ComputerKey {
    /// Bytes of the secret that it is made from.
    pub const LENGTH: usize = 32;

    /// Uses a stored secret.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        try_key(|key| {
            *key = bytes.try_into().map_err(|_| Error::Decrypt)?;
            Ok(())
        })
        .map(Self)
    }

    /// Encrypts a secret. Both the purpose and the identity of the computer have to be the same to read
    /// it.
    pub fn seal(&self, purpose: &str, computer: &[u8], secret: &[u8]) -> Result<Vec<u8>> {
        aead::seal(
            &subkey(&self.0, COMPUTER_KEK_INFO)?,
            &context(purpose, computer),
            secret,
        )
    }

    /// Reads a secret encrypted by [`seal`](Self::seal).
    pub fn open(
        &self,
        purpose: &str,
        computer: &[u8],
        sealed: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>> {
        aead::open(
            &subkey(&self.0, COMPUTER_KEK_INFO)?,
            &context(purpose, computer),
            sealed,
        )
    }
}

/// With the length of the first part, so that no two pairs give the same bytes.
fn context(purpose: &str, computer: &[u8]) -> Vec<u8> {
    let length = (purpose.len() as u64).to_le_bytes();
    [COMPUTER_AAD, &length, purpose.as_bytes(), computer].concat()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_opens_only_with_its_key_its_purpose_and_its_computer() {
        let key = ComputerKey::from_bytes(&[7; 32]).unwrap();
        let sealed = key.seal("one", b"two", b"not a real secret").unwrap();
        assert_eq!(
            key.open("one", b"two", &sealed).unwrap().as_slice(),
            b"not a real secret"
        );
        assert!(key.open("onet", b"wo", &sealed).is_err());
        assert!(key.open("one", b"other", &sealed).is_err());
        assert!(key.open("other", b"two", &sealed).is_err());
        let other = ComputerKey::from_bytes(&[8; 32]).unwrap();
        assert!(other.open("one", b"two", &sealed).is_err());
        assert!(ComputerKey::from_bytes(&[7; 31]).is_err());
    }
}
