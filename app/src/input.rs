//! Types for what the interface sends. Anything malformed is rejected before a command runs.

use std::fmt;

use secrecy::SecretString;
use serde::de::{Deserialize, Deserializer, Error, Visitor};
use zeroize::Zeroize;

/// Longest password or recovery key accepted, in bytes. Far above any real one.
const MAX_SECRET: usize = 1024;

/// A password or recovery key.
pub struct Secret(pub SecretString);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret")
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct SecretVisitor;

        impl Visitor<'_> for SecretVisitor {
            type Value = Secret;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "a text of at most {MAX_SECRET} bytes")
            }

            fn visit_str<E: Error>(self, text: &str) -> Result<Secret, E> {
                // The default error would repeat the text.
                if text.len() > MAX_SECRET {
                    return Err(E::custom("the text is too long"));
                }
                Ok(Secret(SecretString::from(text)))
            }

            fn visit_string<E: Error>(self, mut text: String) -> Result<Secret, E> {
                let secret = self.visit_str(&text);
                text.zeroize();
                secret
            }
        }

        deserializer.deserialize_string(SecretVisitor)
    }
}

/// How the user proves who they are.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "secret")]
pub enum Proof {
    /// The master password.
    Password(Secret),
    /// The recovery key.
    Recovery(Secret),
    /// The recovery key that has just unlocked the vault.
    RecentRecovery,
}

/// How the variables of a project are used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// Env files in the project folder.
    Files,
    /// In memory, with `kryv run`.
    Run,
}
