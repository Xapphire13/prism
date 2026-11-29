//! How a [`Fetcher`](crate::Fetcher) makes its requests.

use std::time::Duration;

/// Settings for a [`Fetcher`](crate::Fetcher), fixed when it's made.
#[derive(Clone, Debug)]
pub struct Config {
    /// The `User-Agent` header sent with every HTTP request.
    pub user_agent: String,
    /// The `Accept-Language` header sent with every HTTP request.
    pub accept_language: String,
    /// How long to wait for a connection, including the TLS handshake.
    pub connect_timeout: Duration,
    /// How long to wait for the next bytes of a response, whether its
    /// headers or its body. There's no limit on a whole response.
    pub read_timeout: Duration,
    /// How many redirects to follow before failing with
    /// [`NetError::TooManyRedirects`](crate::NetError::TooManyRedirects).
    pub max_redirects: usize,
    /// The largest body to read, in bytes, after decompression. Larger ones
    /// fail with [`NetError::BodyTooLarge`](crate::NetError::BodyTooLarge).
    pub max_body: u64,
    /// DER-encoded certificates to trust as roots alongside the system's,
    /// e.g. a test server's own certificate authority.
    pub extra_root_certs: Vec<Vec<u8>>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            user_agent: format!("Prism/{}", env!("CARGO_PKG_VERSION")),
            accept_language: "en-US,en;q=0.9".to_owned(),
            connect_timeout: Duration::from_secs(10),
            read_timeout: Duration::from_secs(30),
            max_redirects: 20,
            max_body: 64 * 1024 * 1024,
            extra_root_certs: Vec::new(),
        }
    }
}
