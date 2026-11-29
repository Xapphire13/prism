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
}

impl Request {
    /// A request for the document at `url`.
    pub fn new(url: Url) -> Self {
        Self {
            url,
            destination: Destination::Document,
            referrer: None,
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
