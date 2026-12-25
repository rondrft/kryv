use std::fmt;
use std::io;
use std::time::Duration;

use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, AsSendBody, Body, http};

use crate::{Error, Result};

/// A request, already signed.
#[derive(Clone)]
pub struct Request {
    /// `GET`, `POST`, `PUT`, `PATCH` or `DELETE`.
    pub method: &'static str,
    /// The whole address.
    pub url: String,
    /// Names and values.
    pub headers: Vec<(&'static str, String)>,
    /// JSON, or nothing.
    pub body: Vec<u8>,
    /// The longest answer that makes sense, in bytes.
    pub most: usize,
}

/// Leaves out what could hold tokens.
impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("method", &self.method)
            .finish_non_exhaustive()
    }
}

/// An answer, whatever its status.
#[derive(Clone)]
pub struct Response {
    /// Status code.
    pub status: u16,
    /// Contents.
    pub body: Vec<u8>,
}

impl fmt::Debug for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

/// How requests travel. Tests replace it to see everything that leaves, and to change what arrives.
pub trait Transport: Send + Sync {
    /// Sends a request and waits for its answer.
    fn send(&self, request: &Request) -> Result<Response>;
}

/// HTTP over the TLS of the system.
#[derive(Debug)]
pub struct HttpTransport(Agent);

impl HttpTransport {
    /// Does not connect to anything yet.
    pub fn new() -> Self {
        Self::with_proxy(ureq::Proxy::try_from_env())
    }

    /// For public files, which can be large and in another place. It follows an address over TLS to others
    /// over TLS. Nothing that identifies the user may go through it.
    pub fn for_downloads() -> Self {
        let config = Self::config(ureq::Proxy::try_from_env())
            .max_redirects(5)
            .timeout_global(Some(Duration::from_secs(15 * 60)))
            .build();
        Self(config.into())
    }

    fn with_proxy(proxy: Option<ureq::Proxy>) -> Self {
        Self(Self::config(proxy).build().into())
    }

    fn config(
        proxy: Option<ureq::Proxy>,
    ) -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        Agent::config_builder()
            .tls_config(tls)
            // Following one would send the token to wherever the answer says.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_global(Some(Duration::from_secs(180)))
            .user_agent("kryv")
            .proxy(proxy)
    }
}

impl HttpTransport {
    fn run<B: AsSendBody>(
        &self,
        request: http::Result<http::Request<B>>,
    ) -> Result<http::Response<Body>> {
        let request = request.map_err(|_| Error::Refused)?;
        // Without TLS a proxy would read the tokens. Only this computer is used without it.
        let is_local = request.uri().scheme_str() != Some("https");
        let sent = if is_local {
            let request = self.0.configure_request(request).proxy(None);
            self.0.run(request.max_redirects(0).build())
        } else {
            let request = self.0.configure_request(request);
            self.0.run(request.https_only(true).build())
        };
        sent.map_err(failed)
    }
}

impl Default for HttpTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl Transport for HttpTransport {
    fn send(&self, request: &Request) -> Result<Response> {
        let mut builder = http::Request::builder()
            .method(request.method)
            .uri(&request.url);
        for (name, value) in &request.headers {
            builder = builder.header(*name, value);
        }
        let sent = if request.body.is_empty() && matches!(request.method, "GET" | "DELETE") {
            self.run(builder.body(()))
        } else {
            let body = request.body.as_slice();
            self.run(builder.body(body))
        };
        let mut response = sent?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .with_config()
            .limit(request.most as u64)
            .read_to_vec()
            .map_err(failed)?;
        Ok(Response { status, body })
    }
}

fn failed(error: ureq::Error) -> Error {
    match error {
        ureq::Error::Io(error) => Error::Unreachable(error),
        ureq::Error::Timeout(_) => Error::Unreachable(io::ErrorKind::TimedOut.into()),
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => {
            Error::Unreachable(io::ErrorKind::NotConnected.into())
        }
        ureq::Error::BodyExceedsLimit(_) => Error::BadAnswer,
        // A certificate that is not valid is among these.
        error => Error::Unreachable(io::Error::other(error)),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use ureq::Proxy;

    use super::*;

    /// Answers one request with its own name.
    fn listen(name: &'static str) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                // Closing with something unread would break the connection.
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") && !request.ends_with(b"{}") {
                    let mut part = [0; 4096];
                    let length = stream.read(&mut part).unwrap();
                    assert!(length > 0, "half a request");
                    request.extend_from_slice(&part[..length]);
                    if request.starts_with(b"POST") && request.ends_with(b"\r\n\r\n") {
                        request.push(b' ');
                    }
                }
                let length = name.len();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{name}"
                );
            }
        });
        port
    }

    /// Without TLS the proxy would read the tokens, and only this computer is used without it.
    #[test]
    fn what_goes_to_this_computer_does_not_use_a_proxy() {
        let (server, proxy) = (listen("server"), listen("proxy"));
        let proxy = Proxy::new(&format!("http://127.0.0.1:{proxy}")).unwrap();
        let transport = HttpTransport::with_proxy(Some(proxy));
        for (method, body) in [("GET", Vec::new()), ("POST", b"{}".to_vec())] {
            let answer = transport.send(&Request {
                method,
                url: format!("http://127.0.0.1:{server}/"),
                headers: Vec::new(),
                body,
                most: 100,
            });
            assert_eq!(answer.unwrap().body, b"server", "{method}");
        }
    }
}
