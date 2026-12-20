use secrecy::ExposeSecret;
use zeroize::Zeroizing;

use crate::keys::subkey;
use crate::random::{KEY_LEN, Key, random_key, try_key};
use crate::{Error, Result, VaultKey, aead};

const SESSION_KEK_INFO: &[u8] = b"kryv/v1/session-kek";
const SESSION_AAD: &[u8] = b"kryv/v1/session";
const TIME_LEN: usize = size_of::<i64>();

/// A random key that keeps a vault unlocked between two runs of a program. It must be stored
/// apart from the blob it opens.
#[derive(Debug)]
pub struct SessionKey(Key);

impl SessionKey {
    /// Generates a new session key.
    pub fn generate() -> Result<Self> {
        random_key().map(Self)
    }

    /// Rebuilds a stored session key.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        try_key(|key| {
            *key = bytes.try_into().map_err(|_| Error::Decrypt)?;
            Ok(())
        })
        .map(Self)
    }

    /// Returns the key so that it can be stored.
    pub fn expose(&self) -> &[u8] {
        self.0.expose_secret()
    }
}

/// When a session is valid, in Unix milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionWindow {
    /// Start, inclusive.
    pub issued_at: i64,
    /// End, exclusive.
    pub expires_at: i64,
}

impl VaultKey {
    /// Encrypts the key together with the period in which it may be used. `context` ties the
    /// session to one vault and must be repeated when opening it.
    pub fn seal_session(
        &self,
        key: &SessionKey,
        context: &[u8],
        window: SessionWindow,
    ) -> Result<Vec<u8>> {
        let mut plaintext = Zeroizing::new([0; 2 * TIME_LEN + KEY_LEN]);
        plaintext[..TIME_LEN].copy_from_slice(&window.issued_at.to_le_bytes());
        plaintext[TIME_LEN..2 * TIME_LEN].copy_from_slice(&window.expires_at.to_le_bytes());
        plaintext[2 * TIME_LEN..].copy_from_slice(self.expose());
        aead::seal(
            &subkey(&key.0, SESSION_KEK_INFO)?,
            &[SESSION_AAD, context].concat(),
            plaintext.as_slice(),
        )
    }

    /// Recovers the key from a session, unless `now` is outside its window.
    pub fn open_session(
        sealed: &[u8],
        key: &SessionKey,
        context: &[u8],
        now: i64,
    ) -> Result<(Self, SessionWindow)> {
        let plaintext = aead::open(
            &subkey(&key.0, SESSION_KEK_INFO)?,
            &[SESSION_AAD, context].concat(),
            sealed,
        )?;
        let (issued_at, rest) = plaintext.split_first_chunk().ok_or(Error::Decrypt)?;
        let (expires_at, vault_key) = rest.split_first_chunk().ok_or(Error::Decrypt)?;
        let window = SessionWindow {
            issued_at: i64::from_le_bytes(*issued_at),
            expires_at: i64::from_le_bytes(*expires_at),
        };
        // The lower bound stops a clock set back from extending the session.
        if !(window.issued_at..window.expires_at).contains(&now) {
            return Err(Error::SessionExpired);
        }
        Ok((Self::from_slice(vault_key)?, window))
    }
}
