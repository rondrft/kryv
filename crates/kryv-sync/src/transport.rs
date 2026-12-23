use std::fmt;
use std::io;
use std::time::Duration;

use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, http};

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
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let config = Agent::config_builder()
            .tls_config(tls)
            // Following one would send the token to wherever the answer says.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_global(Some(Duration::from_secs(180)))
            .user_agent("kryv")
            .build();
        Self(config.into())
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
            let request = builder.body(()).map_err(|_| Error::Refused)?;
            self.0.run(request)
        } else {
            let body = request.body.as_slice();
            let request = builder.body(body).map_err(|_| Error::Refused)?;
            self.0.run(request)
        };
        let mut response = sent.map_err(failed)?;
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
