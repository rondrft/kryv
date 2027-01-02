//! Finds out whether there is a newer version of Kryv, and downloads its installer.
//!
//! Neither the server nor the connection is trusted: only a manifest signed by one of the keys that this
//! build has says which versions exist, and an installer has to be, byte for byte, the one that it names.
//! Nothing here runs by itself, and nothing is installed unless the caller starts it.

#![forbid(unsafe_code)]

mod error;
mod installer;
mod manifest;
mod pinned;
mod version;

use kryv_sync::{Request, Transport};

pub use error::{Error, Result};
pub use installer::Installer;
#[cfg(fuzzing)]
pub use manifest::fuzz_manifest;
pub use manifest::{Download, Release};
pub use version::Version;

/// Longest manifest accepted, in bytes.
const MAX_MANIFEST: usize = 64 * 1024;
/// Largest installer accepted, in bytes. Ten times what it is now.
const MAX_INSTALLER: u64 = 200 * 1024 * 1024;

/// How far ahead the clock of whoever signs can be, in seconds.
const AHEAD: u64 = 24 * 60 * 60;

/// Where the manifest is, and who can sign it.
#[derive(Debug, Clone)]
pub struct Source {
    url: String,
    keys: Vec<[u8; 32]>,
}

impl Source {
    /// The one of this build, at another address if there is one. A build without keys has none, and neither
    /// has one that is not for Windows, because the manifest only names its installer.
    pub fn of_this_build(other_url: Option<String>) -> Option<Self> {
        if !cfg!(windows) {
            return None;
        }
        let url = other_url.or_else(|| pinned::URL.map(str::to_owned))?;
        Self::new(url, pinned::KEYS.to_vec()).ok()
    }

    /// Without encryption only this computer is accepted.
    pub fn new(url: String, keys: Vec<[u8; 32]>) -> Result<Self> {
        if keys.is_empty() || !is_safe(&url) {
            return Err(Error::BadSource);
        }
        Ok(Self { url, keys })
    }
}

/// What this computer already knows.
#[derive(Debug, Clone, Copy)]
pub struct Known {
    /// The version that is running.
    pub version: Version,
    /// The highest number of a manifest that it has accepted.
    pub sequence: u64,
    /// The time, in Unix milliseconds.
    pub now: i64,
}

/// A manifest that was accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    /// Its number, to refuse the older ones from now on.
    pub sequence: u64,
    /// The new version, if it is newer than the one that is running.
    pub release: Option<Release>,
}

/// Asks for the manifest, and checks it. The request says nothing about this computer or its vault.
pub fn check(transport: &dyn Transport, source: &Source, known: &Known) -> Result<Checked> {
    let answer = get(transport, &source.url, MAX_MANIFEST)?;
    let release = manifest::open(&answer, &source.keys)?;
    if release.sequence < known.sequence {
        return Err(Error::Older);
    }
    // The number is the time of the signature in seconds. Accepting one from the future would refuse every
    // manifest until then, also the ones that come after a stolen key was replaced.
    let latest = u64::try_from(known.now / 1000).unwrap_or(0) + AHEAD;
    if release.sequence > latest {
        return Err(Error::Early);
    }
    if release.expires < known.now {
        return Err(Error::Expired);
    }
    Ok(Checked {
        sequence: release.sequence,
        release: is_offered(release.version, known.version).then_some(release),
    })
}

/// Whoever has a final version is not offered a preview of the next one.
fn is_offered(version: Version, running: Version) -> bool {
    version > running && (running.is_preview() || !version.is_preview())
}

fn get(transport: &dyn Transport, url: &str, most: usize) -> Result<Vec<u8>> {
    let response = transport.send(&Request {
        method: "GET",
        url: url.to_owned(),
        headers: Vec::new(),
        body: Vec::new(),
        most,
    })?;
    match response.status {
        200 => Ok(response.body),
        status => Err(Error::Status(status)),
    }
}

/// Whether an address is one of a site over TLS, or of this computer, without anything strange in it.
fn is_safe(url: &str) -> bool {
    let is_plain =
        |byte: u8| byte.is_ascii_graphic() && !matches!(byte, b'\\' | b'@' | b'"' | b'<' | b'>');
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let origin = rest.split(['/', '?', '#']).next().unwrap_or_default();
    url.len() <= 2048
        && url.bytes().all(is_plain)
        && matches!(scheme, "https" | "http")
        && format!("{scheme}://{origin}")
            .parse::<kryv_sync::Server>()
            .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_over_tls_or_of_this_computer_are_safe() {
        for url in [
            "https://kryv.example/updates/stable.json",
            "https://kryv.example:8443/a?b=c",
            "http://localhost:8080/stable.json",
            "http://127.0.0.1:1/x",
        ] {
            assert!(is_safe(url), "{url}");
        }
        for url in [
            "",
            "kryv.example",
            "http://kryv.example/stable.json",
            "file:///C:/x.exe",
            "https://user@kryv.example/x",
            "https://kryv.example\\@other.example/x",
            "https://kryv.example/a b",
            "https:///x",
            "HTTPS//kryv.example",
        ] {
            assert!(!is_safe(url), "{url}");
        }
    }

    #[test]
    fn a_build_without_keys_has_no_source() {
        let url = "https://kryv.example/stable.json".to_owned();
        assert!(Source::new(url.clone(), Vec::new()).is_err());
        assert_eq!(
            Source::of_this_build(Some(url)).is_none(),
            pinned::KEYS.is_empty() || !cfg!(windows)
        );
    }
}
