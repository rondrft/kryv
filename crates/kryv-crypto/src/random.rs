use secrecy::{ExposeSecretMut, SecretBox};

use crate::{Error, Result};

pub(crate) const KEY_LEN: usize = 32;
pub(crate) type Key = SecretBox<[u8; KEY_LEN]>;

/// Returns `N` bytes from the operating system's random generator.
pub fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| Error::Random)?;
    Ok(bytes)
}

/// Builds a key in its final heap location, so no copy is left behind on the stack.
pub(crate) fn try_key(fill: impl FnOnce(&mut [u8; KEY_LEN]) -> Result<()>) -> Result<Key> {
    let mut key = SecretBox::new(Box::new([0; KEY_LEN]));
    fill(key.expose_secret_mut())?;
    Ok(key)
}

pub(crate) fn random_key() -> Result<Key> {
    try_key(|key| getrandom::fill(key).map_err(|_| Error::Random))
}
