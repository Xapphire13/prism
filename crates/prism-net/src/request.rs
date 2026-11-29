//! What to fetch.

use url::Url;

/// A resource to fetch.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Request {
    /// Where it is.
    pub url: Url,
    /// What it's for, which picks the `Accept` header.
    pub destination: Destination,
    /// The page that asked for it, sent as `Referer` over HTTP(S).
    pub referrer: Option<Url>,
    /// Whether to try `http` if an `https` URL can't be reached securely:
    /// for an address typed without a scheme, which was guessed as
    /// `https`. See [`Request::http_fallback`].
    pub http_fallback: bool,
}

impl Request {
    /// A request for the document at `url`.
    pub fn new(url: Url) -> Self {
        Self {
            url,
            destination: Destination::Document,
            referrer: None,
            http_fallback: false,
        }
    }

    /// Sets what the resource is for.
    pub fn destination(mut self, destination: Destination) -> Self {
        self.destination = destination;
        self
    }

    /// Sets the page that asked for it.
    pub fn referrer(mut self, referrer: Url) -> Self {
        self.referrer = Some(referrer);
        self
    }

    /// Sets whether to fetch the same address over `http` if the `https`
    /// URL fails to connect or its TLS handshake fails, e.g. on an expired
    /// or untrusted certificate. Only a failure before any redirect falls
    /// back, and only once; timeouts, DNS failures and HTTP error statuses
    /// don't. If `http` fails too, the `https` error is returned.
    pub fn http_fallback(mut self, allow: bool) -> Self {
        self.http_fallback = allow;
        self
    }
}

impl From<Url> for Request {
    fn from(url: Url) -> Self {
        Self::new(url)
    }
}

/// What a fetched resource is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Destination {
    /// A page to show in a tab.
    #[default]
    Document,
    /// A stylesheet, from `<link rel=stylesheet>` or `@import`.
    Style,
    /// An image.
    Image,
    /// Anything else.
    Other,
}

impl Destination {
    /// The `Accept` header for it, as browsers send.
    pub(crate) fn accept(self) -> &'static str {
        match self {
            Self::Document => "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            Self::Style => "text/css,*/*;q=0.1",
            Self::Image => "image/avif,image/webp,image/png,image/svg+xml,image/*;q=0.8,*/*;q=0.5",
            Self::Other => "*/*",
        }
    }
}
