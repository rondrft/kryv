//! Key hierarchy and authenticated encryption for Kryv vaults.
//!
//! A random [`VaultKey`] encrypts everything. It is stored only in wrapped form, once under a
//! key derived from the master password and once under a [`RecoveryKey`], so changing the
//! password never requires re-encrypting records.
//!
//! This crate performs no I/O beyond reading the operating system's random generator.

#![forbid(unsafe_code)]

mod aad;
mod aead;
mod base32;
mod computer;
mod error;
mod kdf;
mod keys;
mod random;
mod recovery;
mod session;
mod sync;

pub use aad::Aad;
pub use computer::ComputerKey;
pub use error::{Error, Result};
pub use kdf::KdfParams;
pub use keys::{IndexField, IndexKey, RecordKey, VaultKey, WrappedKey};
pub use random::random_bytes;
pub use recovery::RecoveryKey;
pub use session::{SessionKey, SessionWindow};
pub use sync::{DeviceKey, SecretKey, ServerKeys, SyncKeys, is_signed_by, sha256};
