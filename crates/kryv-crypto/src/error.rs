/// Result alias for this crate.
pub type Result<T> = std::result::Result<T, Error>;

/// Failures reported by the cryptographic layer. None of them carry secret material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The operating system could not provide random bytes.
    #[error("the system random generator is unavailable")]
    Random,
    /// Key derivation failed, usually because memory could not be allocated.
    #[error("password key derivation failed")]
    KeyDerivation,
    /// Stored KDF parameters are malformed or outside the accepted range.
    #[error("invalid key derivation parameters")]
    InvalidKdfParams,
    /// Encryption failed because the input is too large.
    #[error("encryption failed")]
    Encrypt,
    /// Wrong key, or the ciphertext or its associated data was modified.
    #[error("decryption failed: wrong key or modified data")]
    Decrypt,
    /// A wrapped key does not have the expected layout.
    #[error("malformed wrapped key")]
    MalformedWrappedKey,
    /// The text is not a recovery key.
    #[error("this is not a recovery key; check that every group was typed")]
    MalformedRecoveryKey,
    /// The text is not a Secret Key.
    #[error("this is not a Secret Key; check that every group was typed")]
    MalformedSecretKey,
    /// The keys that a server returned do not have the expected layout.
    #[error("malformed keys from the server")]
    MalformedServerKeys,
    /// The key of this device cannot be read.
    #[error("malformed device key")]
    MalformedDeviceKey,
    /// The session is not valid at this time.
    #[error("the session has expired")]
    SessionExpired,
}
