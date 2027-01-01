//! Keys that only exist when the vault is synchronized.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use secrecy::{ExposeSecret, ExposeSecretMut, SecretBox, SecretString};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::keys::subkey;
use crate::random::{KEY_LEN, Key, try_key};
use crate::{Error, KdfParams, RecordKey, RecoveryKey, Result, VaultKey, WrappedKey, base32};

const SYNC_RECORDS_INFO: &[u8] = b"kryv/v1/sync-records";
const SYNC_CHAIN_INFO: &[u8] = b"kryv/v1/sync-chain";
const SYNC_IDS_INFO: &[u8] = b"kryv/v1/sync-ids";
const SYNC_NAME_INFO: &[u8] = b"kryv/v1/sync-name";
const SYNC_KEK_INFO: &[u8] = b"kryv/v1/sync-kek";
const SERVER_WRAP_AAD: &[u8] = b"kryv/v1/wrap/server";

const ID_LEN: usize = 16;
const SECRET_KEY_LEN: usize = 16;

/// SHA-256 of several parts, one after another.
pub fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part);
    }
    hash.finalize().into()
}

/// Whether an Ed25519 public key made a signature. Keys and signatures that could be valid for more than
/// one message are refused.
pub fn is_signed_by(key: &[u8; KEY_LEN], message: &[u8], signature: &[u8]) -> bool {
    let (Ok(key), Ok(signature)) = (
        VerifyingKey::from_bytes(key),
        Signature::from_slice(signature),
    ) else {
        return false;
    };
    key.verify_strict(message, &signature).is_ok()
}

/// 128 random bits that are mixed with the password in the copy of the vault key that a server
/// keeps. Without them, nobody can try passwords on that copy.
#[derive(Debug)]
pub struct SecretKey(SecretBox<[u8; SECRET_KEY_LEN]>);

impl SecretKey {
    /// Generates a new Secret Key.
    pub fn generate() -> Result<Self> {
        let mut key = SecretBox::new(Box::new([0; SECRET_KEY_LEN]));
        getrandom::fill(key.expose_secret_mut()).map_err(|_| Error::Random)?;
        Ok(Self(key))
    }

    /// Parses the text form, ignoring case, spaces and dashes.
    pub fn parse(text: &str) -> Result<Self> {
        let mut key = SecretBox::new(Box::new([0; SECRET_KEY_LEN]));
        if !base32::decode(text, key.expose_secret_mut()) {
            return Err(Error::MalformedSecretKey);
        }
        Ok(Self(key))
    }

    /// Returns the text form, in dash-separated groups.
    pub fn to_display(&self) -> SecretString {
        base32::encode(self.0.expose_secret())
    }
}

/// The copies of the vault key that a server keeps, one under the password and one under the
/// recovery key. The server cannot open either.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerKeys {
    has_secret_key: bool,
    params: KdfParams,
    by_password: WrappedKey,
    by_recovery: WrappedKey,
}

impl ServerKeys {
    const VERSION: u8 = 1;
    const PARAMS_LEN: usize = 30;
    const WRAPPED_LEN: usize = 73;
    const LEN: usize = 2 + Self::PARAMS_LEN + 2 * Self::WRAPPED_LEN;

    /// Wraps the vault key for the server. `by_recovery` is the copy that the local vault has.
    pub fn wrap(
        key: &VaultKey,
        password: &SecretString,
        secret_key: Option<&SecretKey>,
        params: KdfParams,
        by_recovery: WrappedKey,
        account: &[u8; ID_LEN],
    ) -> Result<Self> {
        let aad = server_aad(secret_key.is_some(), &params, &by_recovery, account);
        let kek = server_kek(password, secret_key, &params)?;
        Ok(Self {
            has_secret_key: secret_key.is_some(),
            by_password: key.wrap(&kek, &aad)?,
            params,
            by_recovery,
        })
    }

    /// Whether the password is not enough to open them.
    pub fn needs_secret_key(&self) -> bool {
        self.has_secret_key
    }

    /// The copy under the recovery key, which the local vault keeps too.
    pub fn by_recovery(&self) -> &WrappedKey {
        &self.by_recovery
    }

    /// Recovers the vault key. A server that changes the cost, the need of a Secret Key, or the
    /// other copy only makes this fail.
    pub fn open(
        &self,
        password: &SecretString,
        secret_key: Option<&SecretKey>,
        account: &[u8; ID_LEN],
    ) -> Result<VaultKey> {
        if self.has_secret_key != secret_key.is_some() {
            return Err(Error::Decrypt);
        }
        let aad = server_aad(
            self.has_secret_key,
            &self.params,
            &self.by_recovery,
            account,
        );
        let kek = server_kek(password, secret_key, &self.params)?;
        VaultKey::unwrap(&self.by_password, &kek, &aad)
    }

    /// Recovers the vault key with the recovery key alone.
    pub fn open_with_recovery(&self, recovery: &RecoveryKey) -> Result<VaultKey> {
        VaultKey::unwrap_with_recovery(&self.by_recovery, recovery)
    }

    /// Encodes them to send them.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = vec![Self::VERSION, self.has_secret_key.into()];
        bytes.extend_from_slice(&self.params.to_bytes());
        bytes.extend_from_slice(&self.by_password.to_bytes());
        bytes.extend_from_slice(&self.by_recovery.to_bytes());
        bytes
    }

    /// Decodes what a server returned, which is not to be trusted. In particular, it refuses a cost
    /// that is too low or that would exhaust this computer.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let malformed = Error::MalformedServerKeys;
        if bytes.len() != Self::LEN || bytes[0] != Self::VERSION {
            return Err(malformed);
        }
        let has_secret_key = match bytes[1] {
            0 => false,
            1 => true,
            _ => return Err(malformed),
        };
        let (params, wrapped) = bytes[2..].split_at(Self::PARAMS_LEN);
        let (by_password, by_recovery) = wrapped.split_at(Self::WRAPPED_LEN);
        Ok(Self {
            has_secret_key,
            params: KdfParams::from_bytes(params)
                .ok()
                .filter(KdfParams::is_usual)
                .ok_or(malformed)?,
            by_password: WrappedKey::from_bytes(by_password).map_err(|_| malformed)?,
            by_recovery: WrappedKey::from_bytes(by_recovery).map_err(|_| malformed)?,
        })
    }
}

fn server_aad(
    has_secret_key: bool,
    params: &KdfParams,
    by_recovery: &WrappedKey,
    account: &[u8; ID_LEN],
) -> Vec<u8> {
    // Every part has a fixed length.
    [
        SERVER_WRAP_AAD,
        &[has_secret_key.into()],
        &params.to_bytes(),
        &by_recovery.to_bytes(),
        account,
    ]
    .concat()
}

fn server_kek(
    password: &SecretString,
    secret_key: Option<&SecretKey>,
    params: &KdfParams,
) -> Result<Key> {
    let stretched = params.derive_kek(password)?;
    let salt = secret_key.map(|key| key.0.expose_secret().as_slice());
    try_key(|out| {
        Hkdf::<Sha256>::new(salt, stretched.expose_secret())
            .expand(SYNC_KEK_INFO, out)
            .map_err(|_| Error::KeyDerivation)
    })
}

/// Keys for what leaves this computer, all derived from the vault key.
#[derive(Debug)]
pub struct SyncKeys {
    records: RecordKey,
    chain: Key,
    ids: Key,
    name: [u8; ID_LEN],
}

impl SyncKeys {
    pub(crate) fn derive(vault: &Key) -> Result<Self> {
        let mut name = [0; ID_LEN];
        name.copy_from_slice(&subkey(vault, SYNC_NAME_INFO)?.expose_secret()[..ID_LEN]);
        Ok(Self {
            records: RecordKey(subkey(vault, SYNC_RECORDS_INFO)?),
            chain: subkey(vault, SYNC_CHAIN_INFO)?,
            ids: subkey(vault, SYNC_IDS_INFO)?,
            name,
        })
    }

    /// Encrypts records.
    pub fn records(&self) -> &RecordKey {
        &self.records
    }

    /// Tells the vault key from any other one, without saying anything about it.
    pub fn name(&self) -> [u8; ID_LEN] {
        self.name
    }

    /// The id that the server sees instead of a local one, which also appears in repositories.
    pub fn public_id(&self, kind: u8, id: &[u8; ID_LEN]) -> [u8; ID_LEN] {
        let mut mac = keyed(&self.ids);
        mac.update(&[kind]);
        mac.update(id);
        let code: [u8; 32] = mac.finalize().into_bytes().into();
        let mut public = [0; ID_LEN];
        public.copy_from_slice(&code[..ID_LEN]);
        public
    }

    /// Authenticates a link of the chain of changes.
    pub fn link_code(&self, link: &[u8]) -> [u8; 32] {
        let mut mac = keyed(&self.chain);
        mac.update(link);
        mac.finalize().into_bytes().into()
    }

    /// Whether a device with the vault key made this link.
    pub fn is_link(&self, link: &[u8], code: &[u8; 32]) -> bool {
        let mut mac = keyed(&self.chain);
        mac.update(link);
        mac.verify_slice(code).is_ok()
    }
}

fn keyed(key: &Key) -> Hmac<Sha256> {
    Hmac::<Sha256>::new_from_slice(key.expose_secret()).expect("HMAC accepts keys of any length")
}

/// The key pair of a device, which signs what it asks.
pub struct DeviceKey(SigningKey);

impl std::fmt::Debug for DeviceKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DeviceKey([REDACTED])")
    }
}

impl DeviceKey {
    /// Generates the key of a new device.
    pub fn generate() -> Result<Self> {
        let mut seed = Zeroizing::new([0; KEY_LEN]);
        getrandom::fill(&mut *seed).map_err(|_| Error::Random)?;
        Ok(Self(SigningKey::from_bytes(&seed)))
    }

    /// Rebuilds a key from what [`expose`](Self::expose) returned.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let seed: &[u8; KEY_LEN] = bytes.try_into().map_err(|_| Error::MalformedDeviceKey)?;
        Ok(Self(SigningKey::from_bytes(seed)))
    }

    /// Returns the private key, to protect it before storing it.
    pub fn expose(&self) -> &[u8; KEY_LEN] {
        self.0.as_bytes()
    }

    /// Returns the public key.
    pub fn public(&self) -> [u8; 32] {
        self.0.verifying_key().to_bytes()
    }

    /// Signs a message.
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.0.sign(message).to_bytes()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const ACCOUNT: [u8; 16] = [7; 16];

    fn key_bytes(key: &SecretKey) -> [u8; 16] {
        *key.0.expose_secret()
    }

    fn password() -> SecretString {
        SecretString::from("fake plum tractor umbrella")
    }

    fn wrapped(secret_key: Option<&SecretKey>) -> (VaultKey, RecoveryKey, ServerKeys) {
        let key = VaultKey::generate().unwrap();
        let recovery = RecoveryKey::generate().unwrap();
        let by_recovery = key.wrap_with_recovery(&recovery).unwrap();
        let params = KdfParams::floor().unwrap();
        let keys =
            ServerKeys::wrap(&key, &password(), secret_key, params, by_recovery, &ACCOUNT).unwrap();
        (key, recovery, keys)
    }

    #[test]
    fn both_the_password_and_the_secret_key_are_needed() {
        let secret_key = SecretKey::generate().unwrap();
        let (key, recovery, keys) = wrapped(Some(&secret_key));
        let keys = ServerKeys::from_bytes(&keys.to_bytes()).unwrap();
        assert!(keys.needs_secret_key());
        let opened = keys.open(&password(), Some(&secret_key), &ACCOUNT).unwrap();
        assert!(opened.is_same(&key));
        assert!(keys.open_with_recovery(&recovery).unwrap().is_same(&key));

        let other = SecretKey::generate().unwrap();
        let wrong = SecretString::from("fake plum tractor umbrell4");
        for result in [
            keys.open(&password(), Some(&other), &ACCOUNT),
            keys.open(&password(), None, &ACCOUNT),
            keys.open(&wrong, Some(&secret_key), &ACCOUNT),
            keys.open(&password(), Some(&secret_key), &[8; 16]),
        ] {
            assert_eq!(result.unwrap_err(), Error::Decrypt);
        }
    }

    #[test]
    fn a_server_cannot_weaken_the_keys() {
        let secret_key = SecretKey::generate().unwrap();
        let (_, _, keys) = wrapped(Some(&secret_key));
        let bytes = keys.to_bytes();
        // Says that no Secret Key is needed.
        let mut without = bytes.clone();
        without[1] = 0;
        let without = ServerKeys::from_bytes(&without).unwrap();
        assert!(without.open(&password(), None, &ACCOUNT).is_err());
        assert!(
            without
                .open(&password(), Some(&secret_key), &ACCOUNT)
                .is_err()
        );
        // Asks for less memory, or for more than there is.
        for memory in [8u32, 64 * 1024 - 1, 1024 * 1024 + 1, u32::MAX] {
            let mut weak = bytes.clone();
            weak[4..8].copy_from_slice(&memory.to_le_bytes());
            assert_eq!(
                ServerKeys::from_bytes(&weak).unwrap_err(),
                Error::MalformedServerKeys
            );
        }
        // Replaces the copy under the recovery key, which nobody would notice until it is needed.
        let (_, _, others) = wrapped(None);
        let mut swapped = bytes.clone();
        let at = bytes.len() - ServerKeys::WRAPPED_LEN;
        swapped[at..].copy_from_slice(&others.to_bytes()[at..]);
        let swapped = ServerKeys::from_bytes(&swapped).unwrap();
        assert!(
            swapped
                .open(&password(), Some(&secret_key), &ACCOUNT)
                .is_err()
        );
    }

    #[test]
    fn the_copy_of_the_server_is_not_the_local_one() {
        let (key, _, keys) = wrapped(None);
        assert!(
            keys.open(&password(), None, &ACCOUNT)
                .unwrap()
                .is_same(&key)
        );
        assert!(
            VaultKey::unwrap_with_password(&keys.by_password, &password(), &keys.params).is_err()
        );
    }

    #[test]
    fn a_secret_key_is_not_a_recovery_key() {
        let secret_key = SecretKey::generate().unwrap().to_display();
        assert_eq!(secret_key.expose_secret().len(), 26 + 6);
        assert!(RecoveryKey::parse(secret_key.expose_secret()).is_err());
        let recovery = RecoveryKey::generate().unwrap().to_display();
        assert!(SecretKey::parse(recovery.expose_secret()).is_err());
    }

    #[test]
    fn public_ids_do_not_reveal_or_repeat_the_local_ones() {
        let keys = VaultKey::generate().unwrap().sync_keys().unwrap();
        let other = VaultKey::generate().unwrap().sync_keys().unwrap();
        let id = [3; 16];
        assert_ne!(keys.public_id(1, &id), id);
        assert_eq!(keys.public_id(1, &id), keys.public_id(1, &id));
        assert_ne!(keys.public_id(1, &id), keys.public_id(2, &id));
        assert_ne!(keys.public_id(1, &id), other.public_id(1, &id));
    }

    #[test]
    fn links_are_authenticated() {
        let keys = VaultKey::generate().unwrap().sync_keys().unwrap();
        let mut code = keys.link_code(b"link");
        assert!(keys.is_link(b"link", &code));
        assert!(!keys.is_link(b"lin", &code));
        code[31] ^= 1;
        assert!(!keys.is_link(b"link", &code));
    }

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len() / 2)
            .map(|at| u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).unwrap())
            .collect()
    }

    // The expected values of the next two were computed with OpenSSL 3.5.10 (`openssl kdf ... HKDF` and
    // `openssl dgst -mac HMAC`). Changing them breaks every existing account.
    #[test]
    fn sync_keys_known_answer() {
        let vault = try_key(|key| {
            *key = [0x42; KEY_LEN];
            Ok(())
        })
        .unwrap();
        let keys = SyncKeys::derive(&vault).unwrap();
        assert_eq!(
            keys.records.0.expose_secret().to_vec(),
            hex("8b8cd8fa3b04b9bade915a4b84db50fbca21540dfec65023788dbbc2f193ff8b")
        );
        assert_eq!(
            keys.chain.expose_secret().to_vec(),
            hex("00fbc4f8eab984cc8433a6f8fa6e34c3b0500f12697eae956ac75f3434f2e281")
        );
        assert_eq!(
            keys.ids.expose_secret().to_vec(),
            hex("42e0d0d0fe6e4b0741afae40dfde3a1654e6adb62ee3cb8fb37b7c048b39e4db")
        );
        assert_eq!(
            keys.name().to_vec(),
            hex("29ccafd0c851706166721c76d8c14d71")
        );
        assert_eq!(
            keys.public_id(1, &[3; ID_LEN]).to_vec(),
            hex("283f59eb3e272041c316bf099b9e7515")
        );
        assert_eq!(
            keys.link_code(b"link").to_vec(),
            hex("0274771f3a55c3a6ef655d5715bfa1e7eaf8668781b497c121c495bba1c750e0")
        );
    }

    #[test]
    fn server_key_known_answer() {
        // 64 MiB, 3 passes and 1 lane, with the salt and the password of the test in kdf.rs.
        let params = [
            &hex("0100000001000300000001000000")[..],
            &std::array::from_fn::<u8, 16, _>(|i| i as u8),
        ]
        .concat();
        let params = KdfParams::from_bytes(&params).unwrap();
        let secret_key = SecretKey(SecretBox::new(Box::new([0x22; 16])));
        let kek = server_kek(
            &SecretString::from("not-a-real-password"),
            Some(&secret_key),
            &params,
        )
        .unwrap();
        assert_eq!(
            kek.expose_secret().to_vec(),
            hex("1943e2c6f56de507f9fdc2de1b6f9da36ddb07b38c0dbbd261d13f03b7e49ed9")
        );
    }

    /// The first published test vector of RFC 8032, so that the server and the client sign the same thing.
    #[test]
    fn signatures_follow_the_standard() {
        let seed = hex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60");
        let key = DeviceKey::from_bytes(&seed).unwrap();
        assert_eq!(
            key.public().to_vec(),
            hex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
        );
        assert_eq!(
            key.sign(b"").to_vec(),
            hex(
                "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
            )
        );
        assert!(!format!("{key:?}").contains("9d"));
        assert!(DeviceKey::from_bytes(&seed[1..]).is_err());
    }

    proptest! {
        #[test]
        fn secret_keys_round_trip(bytes: [u8; 16]) {
            let key = SecretKey(SecretBox::new(Box::new(bytes)));
            let text = key.to_display();
            let text = text.expose_secret().to_lowercase();
            prop_assert_eq!(key_bytes(&SecretKey::parse(&text).unwrap()), bytes);
        }

        #[test]
        fn arbitrary_server_keys_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..200)) {
            if let Ok(keys) = ServerKeys::from_bytes(&bytes) {
                prop_assert_eq!(keys.to_bytes(), bytes);
            }
        }
    }
}
