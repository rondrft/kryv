//! Types for what the interface sends. Anything malformed is rejected before a command runs.

use std::fmt;

use secrecy::SecretString;
use serde::de::{Deserialize, Deserializer, Error, Visitor};
use zeroize::Zeroize;

/// Longest password or recovery key accepted, in bytes. Far above any real one.
const MAX_SECRET: usize = 1024;

/// Longest value of a variable accepted, in bytes. Enough for a chain of certificates.
const MAX_VALUE: usize = 64 * 1024;

/// A password or recovery key.
pub struct Secret(pub SecretString);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret")
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let visitor = SecretVisitor { max: MAX_SECRET };
        deserializer.deserialize_string(visitor).map(Self)
    }
}

/// The value of a variable.
pub struct Value(pub SecretString);

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Value")
    }
}

impl<'de> Deserialize<'de> for Value {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let visitor = SecretVisitor { max: MAX_VALUE };
        deserializer.deserialize_string(visitor).map(Self)
    }
}

struct SecretVisitor {
    max: usize,
}

impl Visitor<'_> for SecretVisitor {
    type Value = SecretString;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a text of at most {} bytes", self.max)
    }

    fn visit_str<E: Error>(self, text: &str) -> Result<SecretString, E> {
        // The default error would repeat the text.
        if text.len() > self.max {
            return Err(E::custom("the text is too long"));
        }
        Ok(SecretString::from(text))
    }

    fn visit_string<E: Error>(self, mut text: String) -> Result<SecretString, E> {
        let secret = self.visit_str(&text);
        text.zeroize();
        secret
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

/// How the user signs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Method {
    /// With the GitHub account.
    Github,
    /// With a passkey that the user added to the account.
    Passkey,
    /// With one of the recovery codes of the account.
    RecoveryCode,
}

/// What opens the vault of an account.
#[derive(Debug, serde::Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum JoinProof {
    /// The usual way.
    Password {
        /// The master password of the account.
        password: Secret,
        /// The Secret Key, if the account uses one.
        secret_key: Option<Secret>,
        /// The user says that the account has none.
        is_without_secret_key: bool,
    },
    /// When the user lost one of them.
    Recovery {
        /// The recovery key of the vault.
        recovery: Secret,
        /// The password from now on.
        new_password: Secret,
    },
}
