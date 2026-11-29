//! Why a fetch failed.

use std::fmt;

/// Why a fetch produced no [`Response`](crate::Response).
///
/// An HTTP error status such as 404 isn't one of these: it's a response,
/// with the server's page as its body.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NetError {
    /// The URL's scheme isn't one this crate fetches, e.g. `ftp`, or
    /// `prism` for the shell's own pages. Holds the scheme.
    UnsupportedScheme(String),
    /// The host name couldn't be resolved.
    Dns(String),
    /// No connection could be made, e.g. it was refused.
    Connect(String),
    /// The TLS handshake failed, e.g. the certificate isn't trusted.
    Tls(String),
    /// Connecting, or waiting for the next bytes of a response, took too
    /// long.
    Timeout,
    /// More redirects than [`Config::max_redirects`](crate::Config::max_redirects).
    TooManyRedirects,
    /// A redirect led back to a URL already visited in this fetch.
    RedirectLoop,
    /// A redirect's `Location` wasn't a usable URL.
    InvalidRedirect(String),
    /// The body is larger than [`Config::max_body`](crate::Config::max_body).
    BodyTooLarge,
    /// A `data:` URL couldn't be decoded.
    BadDataUrl(String),
    /// A `file:` URL names no file.
    NotFound,
    /// Reading the response, or a file, failed some other way.
    Io(String),
    /// The fetch was cancelled, or its [`Fetcher`](crate::Fetcher) was
    /// dropped first.
    Cancelled,
    /// A bug: the fetch's background task panicked.
    Internal(String),
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedScheme(scheme) => write!(f, "{scheme}: addresses can't be fetched"),
            Self::Dns(detail) => write!(f, "the server's address couldn't be found ({detail})"),
            Self::Connect(detail) => write!(f, "couldn't connect to the server ({detail})"),
            Self::Tls(detail) => write!(f, "the secure connection failed ({detail})"),
            Self::Timeout => f.write_str("the server took too long to respond"),
            Self::TooManyRedirects => f.write_str("the page redirected too many times"),
            Self::RedirectLoop => f.write_str("the page redirects in a loop"),
            Self::InvalidRedirect(location) => {
                write!(f, "the page redirected to an invalid address ({location})")
            }
            Self::BodyTooLarge => f.write_str("the response is too large"),
            Self::BadDataUrl(detail) => write!(f, "the data: address is malformed ({detail})"),
            Self::NotFound => f.write_str("the file doesn't exist"),
            Self::Io(detail) => write!(f, "reading the response failed ({detail})"),
            Self::Cancelled => f.write_str("the load was cancelled"),
            Self::Internal(detail) => write!(f, "internal error ({detail})"),
        }
    }
}

impl std::error::Error for NetError {}

impl NetError {
    /// The error for a failed file read.
    pub(crate) fn from_io(err: &std::io::Error) -> Self {
        match err.kind() {
            std::io::ErrorKind::NotFound => Self::NotFound,
            std::io::ErrorKind::TimedOut => Self::Timeout,
            _ => Self::Io(err.to_string()),
        }
    }
}
