use std::fmt;
use std::str::FromStr;

use crate::Error;

/// Origin of a server: scheme, host and port, and nothing else.
///
/// Every signature includes it, so what is signed for one server is useless for another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server(String);

impl Server {
    /// Returns the origin, without a final slash.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the host and the port, to show them.
    pub fn host(&self) -> &str {
        self.0.split_once("://").map_or(&self.0, |(_, host)| host)
    }
}

impl fmt::Display for Server {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for Server {
    type Err = Error;

    /// Without encryption only this computer is accepted, for tests and for whoever tries a server
    /// before installing it.
    fn from_str(text: &str) -> Result<Self, Error> {
        let text = text.trim();
        let text = text.strip_suffix('/').unwrap_or(text).to_ascii_lowercase();
        let (scheme, rest) = text.split_once("://").ok_or(Error::BadServer)?;
        let (host, port) = match rest.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (rest, None),
        };
        let is_label = |label: &str| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        };
        let is_host = host.len() <= 253 && host.split('.').all(is_label);
        let is_port = |port: &str| {
            port.bytes().all(|byte| byte.is_ascii_digit())
                && !port.starts_with('0')
                && port.parse::<u16>().is_ok()
        };
        let is_local = host == "localhost" || host == "127.0.0.1";
        let is_scheme = scheme == "https" || (scheme == "http" && is_local);
        if !is_scheme || !is_host || !port.is_none_or(is_port) {
            return Err(Error::BadServer);
        }
        // The server signs with the form that browsers use.
        let default = if scheme == "https" { ":443" } else { ":80" };
        let origin = match port {
            Some(_) => text.strip_suffix(default).unwrap_or(&text),
            None => &text,
        };
        Ok(Self(origin.to_owned()))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_origins_over_tls_or_of_this_computer_are_accepted() {
        for (text, expected) in [
            ("https://sync.example", "https://sync.example"),
            ("https://Sync.Example/", "https://sync.example"),
            ("https://sync.example:8443", "https://sync.example:8443"),
            ("https://sync.example:443", "https://sync.example"),
            ("http://localhost:8080", "http://localhost:8080"),
            ("http://127.0.0.1:80", "http://127.0.0.1"),
        ] {
            assert_eq!(text.parse::<Server>().unwrap().as_str(), expected);
        }
        for text in [
            "",
            "sync.example",
            "http://sync.example",
            "http://localhost.evil.example",
            "http://localhost@evil.example",
            "https://user@sync.example",
            "https://sync.example/path",
            "https://sync.example?query",
            "https://sync.example#part",
            "https://sync.example:0",
            "https://sync.example:99999",
            "https://sync.example:",
            "https://sync..example",
            "https://sync.example\\evil",
            "https://sync.example\r\nHost: evil",
            "https://[::1]",
            "ftp://sync.example",
            "https://",
        ] {
            assert!(text.parse::<Server>().is_err(), "accepted {text:?}");
        }
    }
}
