//! What a fetch returns.

use url::Url;

use crate::ContentType;

/// A fetched resource. Its fields are public so tests elsewhere can build
/// one without a fetch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    /// Where it was fetched from in the end, after any redirects. This is
    /// the address to show, and the base for the resource's relative URLs.
    pub url: Url,
    /// The URLs that redirected, in order, starting with the one requested.
    /// Empty if there were no redirects.
    pub redirects: Vec<Url>,
    /// The HTTP status, e.g. 200 or 404. `file:` and `data:` resources are
    /// always 200.
    pub status: u16,
    /// The status's standard reason phrase, e.g. "Not Found".
    pub status_text: String,
    /// The response headers, names lowercase, in the order received.
    /// Values that aren't UTF-8 are decoded lossily.
    pub headers: Vec<(String, String)>,
    /// The `Content-Type`, if there is one and it parses. For `file:` URLs,
    /// it's guessed from the file's extension. Without one, use
    /// [`ContentType::sniff`] on the body.
    pub content_type: Option<ContentType>,
    /// The body, decompressed.
    pub body: Vec<u8>,
}

impl Response {
    /// The first header named `name`, ignoring case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// Whether the status is 2xx.
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}
