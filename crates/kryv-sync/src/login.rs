//! Signing in through the browser of the user, which brings the answer back to a port that only
//! listens on this computer. This program never sees the password of any provider.

use std::fmt;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use kryv_crypto::{DeviceKey, random_bytes, sha256};
use serde::Serialize;
use zeroize::Zeroizing;

use crate::client::{Client, Tokens, finish, json};
use crate::wire::{self, Id, Session, encode, is_deceptive};
use crate::{Error, Request, Result, Server, Transport};

/// The server forgets a sign-in after this long.
const PATIENCE: Duration = Duration::from_secs(10 * 60);
/// Longest name of a device that the server accepts, in UTF-16 units.
const MAX_NAME: usize = 64;
/// Browsers send a few hundred bytes of headers, or some kilobytes with the cookies of other local
/// servers.
const MAX_REQUEST: usize = 32 * 1024;

const PAGE: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
    <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>Kryv</title>\
    <style>:root{color-scheme:light dark}body{font:1rem/1.5 system-ui,sans-serif;\
    max-width:32rem;margin:20vh auto;padding:0 1.5rem}</style></head><body>";

/// How the user proves who they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    /// Their GitHub account.
    GitHub,
    /// A passkey that they added to the account before.
    Passkey,
    /// One of the codes for when there is nothing else.
    Recovery,
}

impl Provider {
    fn name(self) -> &'static str {
        match self {
            Self::GitHub => "github",
            Self::Passkey => "passkey",
            Self::Recovery => "recovery",
        }
    }
}

/// Lets another thread give up waiting for the browser.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    /// Makes the wait end.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// A sign-in that has started.
pub struct Login {
    server: Server,
    transport: Arc<dyn Transport>,
    listener: TcpListener,
    url: String,
    state: String,
    verifier: Zeroizing<String>,
    key: DeviceKey,
    code: Option<Zeroizing<String>>,
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Login").finish_non_exhaustive()
    }
}

/// The result of a sign-in.
#[derive(Debug)]
pub struct SignedIn {
    /// Id of the account.
    pub account: [u8; 16],
    /// Id that the server gave to this device.
    pub device: [u8; 16],
    /// Signs the requests of this device.
    pub client: Client,
}

#[derive(Serialize)]
struct Exchange<'a> {
    code: &'a str,
    verifier: &'a str,
    key: String,
    signature: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    replace: Option<String>,
}

impl Login {
    /// Prepares a sign-in. `key` identifies this device, and `device` is the name to show for it.
    pub fn start(
        server: Server,
        transport: Arc<dyn Transport>,
        provider: Provider,
        device: &str,
        key: DeviceKey,
    ) -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(Error::Unreachable)?;
        listener.set_nonblocking(true).map_err(Error::Unreachable)?;
        let port = listener.local_addr().map_err(Error::Unreachable)?.port();
        let verifier = Zeroizing::new(encode(&random_bytes::<32>()?));
        let state = encode(&random_bytes::<32>()?);
        let url = format!(
            "{server}/v1/auth/start?provider={}&challenge={}&port={port}&state={state}&device={}",
            provider.name(),
            encode(&sha256(&[verifier.as_bytes()])),
            percent(&device_name(device)),
        );
        Ok(Self {
            server,
            transport,
            listener,
            url,
            state,
            verifier,
            key,
            code: None,
        })
    }

    /// Returns the page that the user has to open in this computer.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Waits until the user finishes in the browser.
    pub fn wait(&mut self, cancel: &Cancel) -> Result<()> {
        let end = Instant::now() + PATIENCE;
        while !cancel.is_cancelled() {
            if Instant::now() > end {
                return Err(Error::NotSignedIn);
            }
            match self.listener.accept() {
                Ok((stream, _)) => match self.answer(stream) {
                    Some(Ok(code)) => {
                        self.code = Some(code);
                        return Ok(());
                    }
                    Some(Err(error)) => return Err(error),
                    // Other programs, and pages that look for open ports, can also connect.
                    None => {}
                },
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                // The other side gave up before being accepted.
                Err(error) if error.kind() == ErrorKind::ConnectionReset => {}
                Err(error) => return Err(Error::Unreachable(error)),
            }
        }
        Err(Error::Cancelled)
    }

    fn answer(&self, mut stream: TcpStream) -> Option<Result<Zeroizing<String>>> {
        let target = read_target(&mut stream).ok()??;
        let answer = parse_callback(&target, &self.state);
        let (status, text) = match &answer {
            None => ("404 Not Found", "<h1>There is nothing here</h1>"),
            Some(Ok(_)) => (
                "200 OK",
                "<h1>Go back to Kryv</h1><p>You can close this page.</p>",
            ),
            Some(Err(_)) => (
                "200 OK",
                "<h1>Not signed in</h1><p>You can close this page.</p>",
            ),
        };
        let body = format!("{PAGE}{text}</body></html>");
        // The answer has already arrived, so it does not matter if the browser is gone.
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
             Content-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
             Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\n\
             X-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        answer
    }

    /// Gets the tokens. If the plan has no room for this device, it can be called again with one of
    /// the others to remove.
    pub fn finish(&self, replace: Option<&[u8; 16]>) -> Result<SignedIn> {
        let code = self.code.as_ref().ok_or(Error::NotSignedIn)?;
        let key = encode(&self.key.public());
        let message = ["kryv/v1/device", self.server.as_str(), code, &key].join("\n");
        let body = json(&Exchange {
            code,
            verifier: &self.verifier,
            signature: encode(&self.key.sign(message.as_bytes())),
            key,
            replace: replace.map(|id| Id(*id).to_string()),
        })?;
        let answer = self.transport.send(&Request {
            method: "POST",
            url: format!("{}/v1/auth/session", self.server),
            headers: vec![("Content-Type", "application/json".into())],
            body,
            most: 256 * 1024,
        })?;
        let session: Session = wire::read(&finish(answer)?)?;
        let (account, device) = (session.account, session.device);
        let key = DeviceKey::from_bytes(self.key.expose())?;
        let (server, transport) = (self.server.clone(), self.transport.clone());
        Ok(SignedIn {
            account,
            device,
            client: Client::new(server, transport, key, Tokens::new(session)),
        })
    }
}

/// Returns the path that a browser asks for, or nothing if it is not a browser asking for a page.
fn read_target(stream: &mut TcpStream) -> io::Result<Option<String>> {
    stream.set_nonblocking(false)?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    // In total, so that nobody can keep the only place by sending a byte now and then.
    let end = Instant::now() + Duration::from_secs(2);
    let mut request = Zeroizing::new(Vec::with_capacity(MAX_REQUEST));
    let mut buffer = Zeroizing::new([0; 4096]);
    while !request.windows(4).any(|part| part == b"\r\n\r\n") {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() || request.len() + buffer.len() > MAX_REQUEST {
            return Ok(None);
        }
        stream.set_read_timeout(Some(left))?;
        match stream.read(&mut *buffer)? {
            0 => return Ok(None),
            count => request.extend_from_slice(&buffer[..count]),
        }
    }
    let line = request.split(|byte| *byte == b'\r').next();
    let line = line.and_then(|line| std::str::from_utf8(line).ok());
    let target = line
        .and_then(|line| line.strip_prefix("GET "))
        .and_then(|line| line.strip_suffix(" HTTP/1.1"));
    Ok(target.map(str::to_owned))
}

/// Returns nothing if it is not the answer to this sign-in.
fn parse_callback(target: &str, state: &str) -> Option<Result<Zeroizing<String>>> {
    let query = target.strip_prefix("/callback?")?;
    let (mut found_state, mut code, mut has_error) = (None, None, false);
    for (name, value) in query.split('&').filter_map(|part| part.split_once('=')) {
        match name {
            "state" => found_state = Some(value),
            "code" => code = Some(value),
            "error" => has_error = true,
            _ => {}
        }
    }
    // Comparing hashes says nothing about the state through the time that it takes.
    if sha256(&[found_state?.as_bytes()]) != sha256(&[state.as_bytes()]) {
        return None;
    }
    let is_code = |code: &&str| {
        let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';
        (1..=128).contains(&code.len()) && code.bytes().all(is_plain)
    };
    match code.filter(is_code) {
        Some(code) if !has_error => Some(Ok(Zeroizing::new(code.to_owned()))),
        _ => Some(Err(Error::NotSignedIn)),
    }
}

/// Feeds arbitrary text to the reader of what the browser brings. Only exists in fuzzing builds.
#[cfg(fuzzing)]
pub fn fuzz_callback(target: &str) {
    if let Some(Ok(code)) = parse_callback(target, "fake") {
        assert!(target.contains("state=fake") && target.contains(code.as_str()));
    }
    assert!(!device_name(target).is_empty());
}

/// What the server accepts as a name.
fn device_name(name: &str) -> String {
    let mut length = 0;
    let visible = name.chars().filter(|c| !is_deceptive(*c));
    let fits = visible.take_while(|c| {
        length += c.len_utf16();
        length <= MAX_NAME
    });
    let name: String = fits.collect();
    match name.trim() {
        "" => "Computer".into(),
        name => name.to_owned(),
    }
}

fn percent(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::{HttpTransport, Response};
    use proptest::prelude::*;

    struct NoNetwork;

    impl Transport for NoNetwork {
        fn send(&self, _: &Request) -> Result<Response> {
            panic!("nothing should be sent");
        }
    }

    fn login() -> Login {
        let server = "https://sync.example".parse().unwrap();
        let key = DeviceKey::generate().unwrap();
        let name = "Ana & PC\n";
        Login::start(server, Arc::new(NoNetwork), Provider::GitHub, name, key).unwrap()
    }

    fn ask(port: u16, request: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        answer
    }

    #[test]
    fn only_the_answer_to_this_sign_in_counts() {
        let mut login = login();
        let port = login.listener.local_addr().unwrap().port();
        let state = login.state.clone();
        assert!(login.url().contains(&format!("&port={port}&")));
        assert!(login.url().ends_with("&device=Ana%20%26%20PC"));
        assert!(!login.url().contains(login.verifier.as_str()));
        let browser = std::thread::spawn(move || {
            for target in [
                "/",
                "/favicon.ico",
                "/callback",
                "/callback?code=stolen",
                "/callback?code=stolen&state=guess",
                "/callback?state=&code=stolen",
            ] {
                let answer = ask(port, &format!("GET {target} HTTP/1.1\r\n\r\n"));
                assert!(answer.starts_with("HTTP/1.1 404"), "{target}: {answer}");
            }
            let answer = ask(
                port,
                &format!("POST /callback?state={state}&code=x HTTP/1.1\r\n\r\n"),
            );
            assert_eq!(answer, "");
            let target = format!("/callback?state={state}&code=right");
            ask(port, &format!("GET {target} HTTP/1.1\r\nHost: x\r\n\r\n"))
        });
        login.wait(&Cancel::default()).unwrap();
        assert_eq!(login.code.as_ref().unwrap().as_str(), "right");
        let answer = browser.join().unwrap();
        assert!(answer.starts_with("HTTP/1.1 200") && !answer.contains("right"));
    }

    #[test]
    fn a_refusal_and_a_cancellation_end_the_wait() {
        let mut refused = login();
        let port = refused.listener.local_addr().unwrap().port();
        let target = format!("/callback?state={}&error=refused", refused.state);
        let browser =
            std::thread::spawn(move || ask(port, &format!("GET {target} HTTP/1.1\r\n\r\n")));
        let result = refused.wait(&Cancel::default());
        assert!(matches!(result, Err(Error::NotSignedIn)));
        assert!(browser.join().unwrap().contains("Not signed in"));
        assert!(matches!(refused.finish(None), Err(Error::NotSignedIn)));

        let cancel = Cancel::default();
        cancel.cancel();
        assert!(matches!(login().wait(&cancel), Err(Error::Cancelled)));
    }

    #[test]
    fn an_unreachable_server_is_told_apart() {
        // A port that was free a moment ago.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let answer = HttpTransport::new().send(&Request {
            method: "GET",
            url: format!("http://127.0.0.1:{port}/"),
            headers: Vec::new(),
            body: Vec::new(),
            most: 10,
        });
        assert!(matches!(answer, Err(Error::Unreachable(_))));
    }

    /// A server that answers everything with one text.
    fn serve(answer: &'static str) -> String {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let _ = stream.write_all(answer.as_bytes());
        });
        format!("http://127.0.0.1:{port}/")
    }

    #[test]
    fn redirects_are_not_followed_and_long_answers_are_refused() {
        let send = |answer| {
            HttpTransport::new().send(&Request {
                method: "GET",
                url: serve(answer),
                headers: Vec::new(),
                body: Vec::new(),
                most: 10,
            })
        };
        let moved =
            "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/\r\nContent-Length: 0\r\n\r\n";
        assert_eq!(send(moved).unwrap().status, 302);
        let long = "HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n12345678901";
        assert!(matches!(send(long), Err(Error::BadAnswer)));
    }

    proptest! {
        #[test]
        fn arbitrary_targets_never_give_a_code(target in ".{0,80}") {
            prop_assert!(parse_callback(&target, "state-of-this-login").is_none());
        }

        #[test]
        fn names_are_always_acceptable(name in any::<String>()) {
            let name = device_name(&name);
            prop_assert!(!name.trim().is_empty() && name.encode_utf16().count() <= MAX_NAME);
            let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.~%".contains(&byte);
            prop_assert!(percent(&name).bytes().all(is_plain));
        }
    }
}
