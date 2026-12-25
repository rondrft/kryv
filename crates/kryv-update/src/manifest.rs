use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;

use crate::{Error, MAX_INSTALLER, Result, Version, is_safe};

/// So that a signature made for something else is never one of these.
const DOMAIN: &[u8] = b"kryv/v1/update\n";
const FORMAT: u32 = 1;
/// More than one while a key takes the place of another.
const MAX_SIGNATURES: usize = 4;
/// Longest text about a version, in bytes.
const MAX_NOTES: usize = 8 * 1024;
/// What this build can install.
const TARGET: &str = "x86_64-pc-windows-msvc";

/// What travels. The contents are signed as they are, before reading them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    payload: String,
    signatures: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    format: u32,
    sequence: u64,
    version: String,
    published: i64,
    expires: i64,
    notes: String,
    files: Vec<File>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    target: String,
    url: String,
    size: u64,
    sha256: String,
}

/// A version that the keys of Kryv signed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// The version.
    pub version: Version,
    /// Number of the manifest, which only grows.
    pub sequence: u64,
    /// When it was signed, in Unix milliseconds.
    pub published: i64,
    /// When the manifest stops being valid.
    pub expires: i64,
    /// What changed, as plain text.
    pub notes: String,
    /// Its installer.
    pub download: Download,
}

/// An installer that is not here yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub(crate) url: String,
    /// Exact size, in bytes.
    pub size: u64,
    pub(crate) sha256: [u8; 32],
}

/// Checks the signature, and only then reads the contents.
pub(crate) fn open(text: &[u8], keys: &[[u8; 32]]) -> Result<Release> {
    let envelope: Envelope = serde_json::from_slice(text).map_err(|_| Error::Untrusted)?;
    let payload = STANDARD
        .decode(&envelope.payload)
        .map_err(|_| Error::Untrusted)?;
    if envelope.signatures.len() > MAX_SIGNATURES {
        return Err(Error::Untrusted);
    }
    let message = [DOMAIN, &payload].concat();
    let is_signed = envelope.signatures.iter().any(|signature| {
        STANDARD.decode(signature).is_ok_and(|signature| {
            keys.iter()
                .any(|key| kryv_crypto::is_signed_by(key, &message, &signature))
        })
    });
    if !is_signed {
        return Err(Error::Untrusted);
    }
    read(&payload).ok_or(Error::Untrusted)
}

fn read(payload: &[u8]) -> Option<Release> {
    let payload: Payload = serde_json::from_slice(payload).ok()?;
    let mut files = payload.files.into_iter().filter(|it| it.target == TARGET);
    let (file, None) = (files.next()?, files.next()) else {
        return None;
    };
    let is_valid = payload.format == FORMAT
        && payload.published < payload.expires
        && payload.notes.len() <= MAX_NOTES
        && (1..=MAX_INSTALLER).contains(&file.size)
        && is_safe(&file.url);
    if !is_valid {
        return None;
    }
    Some(Release {
        version: payload.version.parse().ok()?,
        sequence: payload.sequence,
        published: payload.published,
        expires: payload.expires,
        notes: payload.notes,
        download: Download {
            url: file.url,
            size: file.size,
            sha256: hash(&file.sha256)?,
        },
    })
}

fn hash(text: &str) -> Option<[u8; 32]> {
    let mut hash = [0; 32];
    if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    for (at, byte) in hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * at..2 * at + 2], 16).ok()?;
    }
    Some(hash)
}

/// Reads anything as a manifest and as its contents.
#[cfg(fuzzing)]
pub fn fuzz_manifest(data: &[u8]) {
    assert!(open(data, &[[7; 32]]).is_err());
    if let Some(release) = read(data) {
        assert!(is_safe(&release.download.url));
        assert!(release.download.size <= MAX_INSTALLER);
    }
}
