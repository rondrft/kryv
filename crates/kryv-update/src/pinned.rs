//! What a release trusts. See docs/releasing.md to make the keys and to replace one.

/// Address of the manifest. Without it, Kryv does not offer to look for updates.
pub const URL: Option<&str> = None;

/// Ed25519 public keys. A manifest needs the signature of one of them. The private keys are never in the
/// repository.
pub const KEYS: &[[u8; 32]] = &[];
