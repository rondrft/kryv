//! What travels, and nothing about what it means.

use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use secrecy::SecretString;
use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{Error, Result};

/// Longest name of a device or a user that is accepted, in characters.
const MAX_NAME: usize = 200;

pub(crate) fn encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Returns nothing for any text that [`encode`] would not write.
fn decode(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text).ok()
}

mod bytes {
    use super::*;

    pub(super) fn serialize<S: Serializer>(
        bytes: &[u8],
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&encode(bytes))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>, T: TryFrom<Vec<u8>>>(
        deserializer: D,
    ) -> std::result::Result<T, D::Error> {
        let text = String::deserialize(deserializer)?;
        let bytes = decode(&text).ok_or_else(|| D::Error::custom("not base64url"))?;
        T::try_from(bytes).map_err(|_| D::Error::custom("another length"))
    }
}

mod optional_bytes {
    use super::*;

    pub(super) fn serialize<S: Serializer>(
        bytes: &Option<Vec<u8>>,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        bytes.as_deref().map(encode).serialize(serializer)
    }
}

/// An id in the form that the server uses for accounts and devices.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Id(pub(crate) [u8; 16]);

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, byte) in self.0.iter().enumerate() {
            if matches!(at, 4 | 6 | 8 | 10) {
                f.write_str("-")?;
            }
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl Id {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let digits: String = text.chars().filter(|c| *c != '-').collect();
        if digits.len() != 32 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let id = Self(u128::from_str_radix(&digits, 16).ok()?.to_be_bytes());
        (id.to_string() == text).then_some(id)
    }
}

fn id<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<[u8; 16], D::Error> {
    let text = String::deserialize(deserializer)?;
    let id = Id::parse(&text).ok_or_else(|| D::Error::custom("not an id"))?;
    Ok(id.0)
}

/// Text to show, without anything that could change how the rest looks.
fn name<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<String, D::Error> {
    let text = String::deserialize(deserializer)?;
    let visible = text.chars().filter(|c| !is_deceptive(*c));
    Ok(visible.take(MAX_NAME).collect())
}

/// Control characters, and the ones that are invisible, change the direction of the text or have no
/// meaning of their own.
pub(crate) fn is_deceptive(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}'
            | '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{10ffff}' | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
            | '\u{fff0}'..='\u{ffff}' | '\u{e0000}'..='\u{e0fff}')
}

/// Tokens as they arrive.
#[derive(Deserialize)]
pub(crate) struct Session {
    #[serde(deserialize_with = "id")]
    pub(crate) account: [u8; 16],
    #[serde(deserialize_with = "id")]
    pub(crate) device: [u8; 16],
    #[serde(deserialize_with = "token")]
    pub(crate) access: SecretString,
    #[serde(deserialize_with = "token")]
    pub(crate) refresh: SecretString,
    pub(crate) seconds: u32,
}

/// A token goes in a header, so it cannot be any text.
fn token<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<SecretString, D::Error> {
    let text = String::deserialize(deserializer)?;
    match decode(&text) {
        Some(bytes) if bytes.len() == 32 => Ok(SecretString::from(text)),
        _ => Err(D::Error::custom("not a token")),
    }
}

/// The account of the user, as the server describes it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AccountInfo {
    /// Its id.
    #[serde(deserialize_with = "id")]
    pub id: [u8; 16],
    /// Name of the user in the provider. Only to show it, because it can change hands.
    #[serde(deserialize_with = "name")]
    pub login: String,
    /// Name of the plan.
    #[serde(deserialize_with = "name")]
    pub plan: String,
    /// Services that sign in to the account, by the name that the server gives them.
    #[serde(default)]
    pub providers: Vec<String>,
    /// Recovery codes that were not used yet.
    #[serde(default, rename = "recoveryCodes")]
    pub recovery_codes: u32,
    /// What the plan includes.
    pub limits: Limits,
    /// What the account uses.
    pub used: Usage,
}

/// What a plan includes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    /// Synchronized projects.
    pub projects: u32,
    /// Devices.
    pub devices: u32,
    /// Days that previous values are kept.
    pub history_days: u32,
    /// Encrypted bytes.
    pub bytes: u64,
}

/// What an account uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Usage {
    /// Synchronized projects.
    pub projects: u32,
    /// Devices.
    pub devices: u32,
    /// Encrypted bytes.
    pub bytes: u64,
}

/// A device of the account.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Device {
    /// Its id.
    #[serde(deserialize_with = "id")]
    pub id: [u8; 16],
    /// The name that it gave.
    #[serde(deserialize_with = "name")]
    pub name: String,
    /// When it signed in, in Unix milliseconds.
    pub created: i64,
    /// When it was last active, in Unix milliseconds.
    pub seen: i64,
}

/// A passkey that signs in to the account.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Passkey {
    /// Its id.
    #[serde(deserialize_with = "id")]
    pub id: [u8; 16],
    /// The name that the user gave it.
    #[serde(deserialize_with = "name")]
    pub name: String,
    /// When it was added, in Unix milliseconds.
    pub created: i64,
}

#[derive(Deserialize)]
pub(crate) struct Passkeys {
    pub(crate) passkeys: Vec<Passkey>,
}

/// A page of the server that finishes something in the browser.
#[derive(Deserialize)]
pub(crate) struct PageToOpen {
    pub(crate) url: String,
}

#[derive(Deserialize)]
pub(crate) struct Codes {
    #[serde(deserialize_with = "codes")]
    pub(crate) codes: Vec<SecretString>,
}

/// Codes are shown to the user, so they cannot be any text.
fn codes<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Vec<SecretString>, D::Error> {
    let codes = Vec::<String>::deserialize(deserializer)?;
    let is_code = |code: &String| {
        let is_known = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
        (8..=64).contains(&code.len()) && code.bytes().all(is_known)
    };
    if codes.is_empty() || codes.len() > 32 || !codes.iter().all(is_code) {
        return Err(D::Error::custom("not recovery codes"));
    }
    Ok(codes.into_iter().map(SecretString::from).collect())
}

#[derive(Serialize)]
pub(crate) struct NewName<'a> {
    pub(crate) name: &'a str,
}

#[derive(Deserialize)]
pub(crate) struct Devices {
    pub(crate) devices: Vec<Device>,
}

/// The wrapped keys that the server keeps.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StoredKeys {
    /// Counts the times that they have changed.
    pub version: u64,
    /// Counts the vault keys that the account has had.
    pub generation: u64,
    /// The keys, which only their owner can open.
    #[serde(deserialize_with = "bytes::deserialize")]
    pub contents: Vec<u8>,
}

#[derive(Serialize)]
pub(crate) struct PutKeys<'a> {
    pub(crate) base: u64,
    pub(crate) generation: u64,
    #[serde(serialize_with = "bytes::serialize")]
    pub(crate) contents: &'a [u8],
}

/// The wrapped keys that end a change of the vault key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NewKeys {
    /// Version that they replace.
    pub base: u64,
    /// The keys.
    #[serde(serialize_with = "bytes::serialize")]
    pub contents: Vec<u8>,
}

#[derive(Serialize)]
pub(crate) struct Start {
    pub(crate) generation: u64,
}

#[derive(Deserialize)]
pub(crate) struct Started {
    #[serde(deserialize_with = "bytes::deserialize")]
    pub(crate) rotation: [u8; 16],
    pub(crate) generation: u64,
}

/// The end of a change of the vault key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Commit {
    /// The change.
    #[serde(serialize_with = "bytes::serialize")]
    pub rotation: [u8; 16],
    /// End of the chain that the new one takes the place of.
    #[serde(serialize_with = "bytes::serialize")]
    pub replaced: [u8; 32],
    /// End of the new one.
    #[serde(serialize_with = "bytes::serialize")]
    pub head: [u8; 32],
    /// The new keys.
    pub keys: NewKeys,
}

/// What a change of the vault key left in the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Committed {
    /// Counts the vault keys that the account has had.
    pub generation: u64,
    /// Version of the wrapped keys.
    pub version: u64,
}

#[derive(Deserialize)]
pub(crate) struct Version {
    pub(crate) version: u64,
}

/// A group of changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Push {
    /// Which vault key of the account encrypts it.
    pub generation: u64,
    /// Hash of the link that this one follows.
    #[serde(serialize_with = "bytes::serialize")]
    pub previous: [u8; 32],
    /// The link.
    #[serde(serialize_with = "bytes::serialize")]
    pub link: Vec<u8>,
    /// Its authentication code.
    #[serde(serialize_with = "bytes::serialize")]
    pub code: [u8; 32],
    /// The records.
    pub records: Vec<Change>,
}

/// A record that changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    /// Its id for the server.
    #[serde(serialize_with = "bytes::serialize")]
    pub id: [u8; 16],
    /// The id of its project for the server.
    #[serde(serialize_with = "bytes::serialize")]
    pub project: [u8; 16],
    /// Revision that it replaces.
    pub base: u64,
    /// Whether it was deleted.
    pub deleted: bool,
    /// Whether it is a previous value.
    pub history: bool,
    /// Its encrypted contents, or nothing to remove them.
    #[serde(serialize_with = "optional_bytes::serialize")]
    pub payload: Option<Vec<u8>>,
}

/// The end of the chain of changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Head {
    /// Number of the last link.
    pub seq: u64,
    /// Its hash.
    #[serde(deserialize_with = "bytes::deserialize")]
    pub head: [u8; 32],
}

/// Part of the changes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Page {
    /// Links, in order.
    pub links: Vec<Link>,
    /// Records whose last change is in those links.
    pub records: Vec<Record>,
    /// Number of the last link of all.
    pub seq: u64,
    /// Its hash.
    #[serde(deserialize_with = "bytes::deserialize")]
    pub head: [u8; 32],
    /// Whether there is more.
    pub more: bool,
}

/// A link of the chain of changes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Link {
    /// Its number.
    pub seq: u64,
    /// Its contents.
    #[serde(deserialize_with = "bytes::deserialize")]
    pub link: Vec<u8>,
    /// Its authentication code.
    #[serde(deserialize_with = "bytes::deserialize")]
    pub code: [u8; 32],
}

/// A record as the server keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Record {
    /// Its id for the server.
    #[serde(deserialize_with = "bytes::deserialize")]
    pub id: [u8; 16],
    /// Its revision.
    pub rev: u64,
    /// Its encrypted contents.
    #[serde(deserialize_with = "bytes::deserialize")]
    pub payload: Vec<u8>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct Failure {
    pub(crate) error: String,
    limit: String,
    most: u32,
    devices: Vec<Device>,
    pub(crate) now: Option<i64>,
    seconds: u64,
}

impl Failure {
    pub(crate) fn read(body: &[u8]) -> Self {
        serde_json::from_slice(body).unwrap_or_default()
    }

    /// Only the codes decide. The text of a server never reaches the user.
    pub(crate) fn into_error(self, status: u16) -> Error {
        match (status, self.error.as_str(), self.limit.as_str()) {
            (401, "revoked", _) => Error::Revoked,
            (401, ..) => Error::SessionEnded,
            (402, _, "devices") => Error::TooManyDevices {
                most: self.most,
                devices: self.devices,
            },
            (402, _, "projects") => Error::TooManyProjects(self.most),
            (402, ..) => Error::Full,
            (403, "sign_in_again", _) => Error::SignInAgain,
            (404, ..) => Error::NotFound,
            (409, "last_way_in", _) => Error::LastWayIn,
            (409, "rotated", _) => Error::Rotated,
            (409, "conflict" | "chain", _) => Error::Conflict,
            (400, "code", _) | (409, "device_key", _) => Error::NotSignedIn,
            (429, ..) => Error::SlowDown(self.seconds.clamp(1, 3600)),
            (400..=499, ..) => Error::Refused,
            (500..=599, ..) => Error::ServerFailed,
            _ => Error::BadAnswer,
        }
    }
}

pub(crate) fn read<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
    serde_json::from_slice(body).map_err(|_| Error::BadAnswer)
}

/// Feeds arbitrary bytes to every reader of what a server answers. Only exists in fuzzing builds.
#[cfg(fuzzing)]
pub fn fuzz_answer(bytes: &[u8]) {
    let _ = read::<Page>(bytes);
    let _ = read::<Session>(bytes);
    let _ = read::<StoredKeys>(bytes);
    let _ = read::<Head>(bytes);
    let _ = read::<Started>(bytes);
    let _ = read::<Committed>(bytes);
    let _ = read::<Passkeys>(bytes);
    let _ = read::<Codes>(bytes);
    if let Ok(account) = read::<AccountInfo>(bytes) {
        assert!(!account.login.chars().any(is_deceptive));
    }
    if let Ok(devices) = read::<Devices>(bytes) {
        assert!(
            !devices
                .devices
                .iter()
                .any(|it| it.name.contains(is_deceptive))
        );
    }
    for status in [400, 401, 402, 409, 429] {
        let _ = Failure::read(bytes).into_error(status);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_page_is_read_and_nothing_else_is() {
        let zeros = encode(&[0; 32]);
        let page = format!(
            r#"{{"links":[{{"seq":1,"link":"AQ","code":"{zeros}"}}],
                "records":[{{"id":"{}","rev":1,"payload":"AQI"}}],
                "seq":1,"head":"{zeros}","more":false,"new":"ignored"}}"#,
            encode(&[1; 16])
        );
        let read_page: Page = read(page.as_bytes()).unwrap();
        assert_eq!(read_page.records[0].payload, [1, 2]);
        for (from, to) in [
            (r#""AQI""#, r#""AQJ""#),
            (r#""AQI""#, r#""AQI=""#),
            (r#""AQI""#, r#""A Q""#),
            (r#""AQI""#, "null"),
            (r#""rev":1"#, r#""rev":-1"#),
            (r#""rev":1"#, r#""rev":18446744073709551616"#),
            (r#""more":false"#, r#""more":0"#),
            (r#","more":false"#, ""),
            (&zeros[..], "AQ"),
        ] {
            let page = page.replace(from, to);
            assert!(read::<Page>(page.as_bytes()).is_err(), "{from} -> {to}");
        }
    }

    #[test]
    fn names_cannot_disguise_the_rest() {
        let device = r#"{"id":"00112233-4455-6677-8899-aabbccddeeff","name":"P\u001b[2JC\u202e\n","created":1,"seen":2}"#;
        let device: Device = read(device.as_bytes()).unwrap();
        assert_eq!(device.name, "P[2JC");
        assert_eq!(
            Id(device.id).to_string(),
            "00112233-4455-6677-8899-aabbccddeeff"
        );
        for id in [
            "",
            "00112233445566778899aabbccddeeff",
            "00112233-4455-6677-8899-AABBCCDDEEFF",
        ] {
            assert!(Id::parse(id).is_none(), "accepted {id:?}");
        }
    }

    #[test]
    fn tokens_can_only_be_tokens() {
        let session = |token: &str| {
            let id = Id([1; 16]);
            format!(
                r#"{{"account":"{id}","device":"{id}","access":"{token}","refresh":"{token}","seconds":5}}"#
            )
        };
        assert!(read::<Session>(session(&encode(&[1; 32])).as_bytes()).is_ok());
        for token in ["", "AQ", r"a\r\nX-Header: b"] {
            assert!(read::<Session>(session(token).as_bytes()).is_err());
        }
    }

    #[test]
    fn failures_have_a_meaning() {
        let error = |status, body: &str| Failure::read(body.as_bytes()).into_error(status);
        assert!(matches!(
            error(401, r#"{"error":"revoked"}"#),
            Error::Revoked
        ));
        assert!(matches!(error(401, "<html>"), Error::SessionEnded));
        assert!(matches!(
            error(402, r#"{"error":"limit","limit":"projects","most":5}"#),
            Error::TooManyProjects(5)
        ));
        assert!(matches!(
            error(429, r#"{"seconds":99999999}"#),
            Error::SlowDown(3600)
        ));
        assert!(matches!(error(502, "<html>"), Error::ServerFailed));
        assert!(matches!(error(302, ""), Error::BadAnswer));
    }

    proptest! {
        #[test]
        fn text_has_one_encoding(text in "[A-Za-z0-9_-]{0,60}") {
            if let Some(bytes) = decode(&text) {
                prop_assert_eq!(encode(&bytes), text);
            }
        }
    }
}
