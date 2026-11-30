//! Declarative refresh: `<meta http-equiv="refresh">` and the `Refresh`
//! header, which load another page (or reload this one) after a delay.

use url::Url;

use crate::{Document, NodeId};

/// A page's request to load `url` after `delay` seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Refresh {
    pub delay: f64,
    /// Where to go: the document's own URL, to reload, if the refresh
    /// names none.
    pub url: Url,
}

impl Document {
    /// The refresh the document's first `<meta http-equiv="refresh">`
    /// with a valid `content` asks for, resolved against its base URL.
    /// `None` if it has none, or no URL to load.
    pub fn refresh(&self) -> Option<Refresh> {
        self.descendants(NodeId::DOCUMENT).find_map(|id| {
            let element = self.node(id).as_element()?;
            let http_equiv = element.attr("http-equiv")?;
            if !element.is_html("meta") || !http_equiv.trim().eq_ignore_ascii_case("refresh") {
                return None;
            }
            parse_refresh(element.attr("content")?, self.base_url().as_ref())
        })
    }
}

/// Parses a refresh's `content` (or a `Refresh` header) as the HTML
/// standard's shared declarative refresh steps do: a delay in seconds, then
/// optionally `;` or `,` and a URL, perhaps written `url=` and quoted.
/// Relative URLs resolve against `base`, which is also the URL a refresh
/// without one reloads. `None` if it's malformed or has nowhere to go.
pub fn parse_refresh(content: &str, base: Option<&Url>) -> Option<Refresh> {
    let is_space = |c: char| matches!(c, ' ' | '\t' | '\n' | '\x0c' | '\r');
    let rest = content.trim_start_matches(is_space);
    let digits = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    let (whole, rest) = rest.split_at(digits);
    if whole.is_empty() && !rest.starts_with('.') {
        return None;
    }
    let delay: f64 = if whole.is_empty() {
        0.0
    } else {
        whole.parse().ok()?
    };
    // A fraction is allowed but ignored.
    let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    let url = if rest.is_empty() {
        None
    } else {
        if !rest.starts_with(|c: char| c == ';' || c == ',' || is_space(c)) {
            return None;
        }
        let rest = rest.trim_start_matches(is_space);
        let rest = rest
            .strip_prefix([';', ','])
            .unwrap_or(rest)
            .trim_start_matches(is_space);
        let mut href = rest;
        // `url=` before the URL, any case, with spaces around the `=`.
        if href.len() >= 3 && href[..3].eq_ignore_ascii_case("url") {
            let after = href[3..].trim_start_matches(is_space);
            if let Some(value) = after.strip_prefix('=') {
                href = value.trim_start_matches(is_space);
            }
        }
        // A quoted URL ends at its closing quote.
        if let Some(quote) = href.chars().next().filter(|&c| c == '"' || c == '\'') {
            let inner = &href[1..];
            href = inner.split_once(quote).map_or(inner, |(url, _)| url);
        }
        Some(href.trim_end_matches(is_space)).filter(|href| !href.is_empty())
    };
    let url = match url {
        Some(href) => match base {
            Some(base) => base.join(href).ok()?,
            None => Url::parse(href).ok()?,
        },
        None => base?.clone(),
    };
    Some(Refresh { delay, url })
}
