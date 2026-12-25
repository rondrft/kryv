use std::time::{SystemTime, UNIX_EPOCH};

use kryv_crypto::{Aad, IndexKey, RecordKey, VaultKey};

use zeroize::Zeroizing;

use crate::codec::{self, Malformed};
use crate::{Error, Result};

#[derive(Debug)]
pub(crate) struct Keys {
    pub(crate) vault: VaultKey,
    pub(crate) index: IndexKey,
    records: RecordKey,
}

impl Keys {
    pub(crate) fn new(vault: VaultKey) -> Result<Self> {
        let (records, index) = vault.subkeys()?;
        Ok(Self {
            vault,
            index,
            records,
        })
    }

    pub(crate) fn seal<const N: usize>(
        &self,
        aad: &Aad,
        fields: [Option<&[u8]>; N],
    ) -> Result<Vec<u8>> {
        let payload = codec::encode(fields).map_err(|_| kryv_crypto::Error::Encrypt)?;
        Ok(self.records.seal(aad, &payload)?)
    }

    /// Encrypts a payload that is already encoded.
    pub(crate) fn seal_raw(&self, aad: &Aad, payload: &[u8]) -> Result<Vec<u8>> {
        Ok(self.records.seal(aad, payload)?)
    }

    /// Decrypts a payload of `table` without looking at its fields.
    pub(crate) fn open_raw(
        &self,
        table: &'static str,
        aad: &Aad,
        sealed: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>> {
        self.records
            .open(aad, sealed)
            .map_err(|_| Error::Integrity { table })
    }

    /// Decrypts a payload of `table` and hands its fields to `read`.
    pub(crate) fn open<const N: usize, T>(
        &self,
        table: &'static str,
        aad: &Aad,
        sealed: &[u8],
        read: impl FnOnce([Option<&[u8]>; N]) -> Result<T, Malformed>,
    ) -> Result<T> {
        let integrity = || Error::Integrity { table };
        let payload = self.records.open(aad, sealed).map_err(|_| integrity())?;
        codec::decode(&payload)
            .and_then(read)
            .map_err(|_| integrity())
    }
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or_default()
}
