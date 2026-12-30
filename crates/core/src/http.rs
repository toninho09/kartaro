//! The HTTP client of the core (P-117). It blocks: never call it on the thread of the interface.
//! A URL can have a token, so no error has the URL, a header or a body.
//! Doc: docs/architecture/runtime.md

use std::sync::Arc;
use std::time::Duration;

use jiff::fmt::rfc2822;
use ureq::config::Config;
use ureq::tls::{RootCerts, TlsConfig};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::{Agent, Body, http};

/// The total time of one request, from the name of the host to the end of the reply.
const TIMEOUT: Duration = Duration::from_secs(30);
/// The largest body of a reply.
const MAX_REPLY_BYTES: u64 = 1024 * 1024;

/// The body of a POST.
#[derive(Clone, Copy)]
pub enum Payload<'a> {
    Json(&'a serde_json::Value),
    /// Plain text in UTF-8.
    Text(&'a str),
}

/// A reply of the server, with each status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: String,
    /// The wait that the server asks for.
    pub retry_after: Option<Duration>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HttpError {
    #[error("no connection to the server")]
    NoConnection,
    #[error("the server did not answer in time")]
    TimedOut,
    #[error("the secure connection failed (TLS)")]
    Tls,
    #[error("the request failed")]
    Other,
}

/// A client with the certificates of the system and the proxy variables of the environment. It follows
/// no redirect, because a redirect can carry a token to another host.
pub struct Client(Agent);

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    pub fn new() -> Self {
        Self::with(TIMEOUT, ureq::Proxy::try_from_env())
    }

    /// Without the proxy of the environment, which is not for a local server.
    #[cfg(test)]
    pub(crate) fn direct() -> Self {
        Self::with(TIMEOUT, None)
    }

    fn with(timeout: Duration, proxy: Option<ureq::Proxy>) -> Self {
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
            .build();
        let config = Agent::config_builder()
            .tls_config(tls)
            .proxy(proxy)
            .timeout_global(Some(timeout))
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .user_agent("kartaro")
            .build();
        Self(Agent::with_parts(config, DefaultConnector::default(), Lookup::default()))
    }

    pub fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<Reply, HttpError> {
        let request = headers.iter().fold(self.0.get(url), |r, (name, value)| r.header(*name, *value));
        read(request.call())
    }

    /// Sends `payload` with its `Content-Type`.
    pub fn post(&self, url: &str, headers: &[(&str, &str)], payload: Payload) -> Result<Reply, HttpError> {
        let (kind, text) = match payload {
            Payload::Json(value) => ("application/json", value.to_string()),
            Payload::Text(text) => ("text/plain; charset=utf-8", text.to_string()),
        };
        let request = self.0.post(url).header("Content-Type", kind);
        let request = headers.iter().fold(request, |r, (name, value)| r.header(*name, *value));
        read(request.send(text))
    }
}

/// The resolver of `ureq`, which gives a failed lookup of a name as `HostNotFound`. Without it, that
/// failure is an I/O error that only its text identifies, and the text depends on the system.
#[derive(Debug, Default)]
struct Lookup(DefaultResolver);

impl Resolver for Lookup {
    fn resolve(
        &self,
        uri: &http::Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        self.0.resolve(uri, config, timeout).map_err(|error| match error {
            ureq::Error::Io(_) => ureq::Error::HostNotFound,
            other => other,
        })
    }
}

fn read(result: Result<http::Response<Body>, ureq::Error>) -> Result<Reply, HttpError> {
    let mut response = result.map_err(classify)?;
    let status = response.status().as_u16();
    let retry_after = response.headers().get("retry-after").and_then(|v| wait(v.to_str().ok()?));
    let bytes = response.body_mut().with_config().limit(MAX_REPLY_BYTES).read_to_vec().map_err(classify)?;
    Ok(Reply { status, body: String::from_utf8_lossy(&bytes).into_owned(), retry_after })
}

/// The value of `Retry-After`: a number of seconds or a date.
fn wait(value: &str) -> Option<Duration> {
    let value = value.trim();
    if let Ok(seconds) = value.parse() {
        return Some(Duration::from_secs(seconds));
    }
    let date = rfc2822::DateTimeParser::new().parse_timestamp(value).ok()?;
    Some(Duration::from_secs(u64::try_from(date.as_second() - crate::now()).unwrap_or(0)))
}

/// The kind of the error. Its text does not go out, because it can have the URL.
fn classify(error: ureq::Error) -> HttpError {
    use std::io::ErrorKind;
    match error {
        ureq::Error::Timeout(_) => HttpError::TimedOut,
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => HttpError::NoConnection,
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) | ureq::Error::Pem(_) => HttpError::Tls,
        // A failure of the handshake comes in an I/O error.
        ureq::Error::Io(e) if e.get_ref().is_some_and(|inner| inner.is::<rustls::Error>()) => HttpError::Tls,
        ureq::Error::Io(e) => match e.kind() {
            ErrorKind::TimedOut | ErrorKind::WouldBlock => HttpError::TimedOut,
            ErrorKind::ConnectionRefused
            | ErrorKind::ConnectionReset
            | ErrorKind::ConnectionAborted
            | ErrorKind::HostUnreachable
            | ErrorKind::NetworkUnreachable
            | ErrorKind::NetworkDown
            | ErrorKind::NotConnected
            | ErrorKind::BrokenPipe
            | ErrorKind::UnexpectedEof => HttpError::NoConnection,
            _ => HttpError::Other,
        },
        _ => HttpError::Other,
    }
}

#[cfg(test)]
mod tests;
