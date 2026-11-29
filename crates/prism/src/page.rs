//! Loading a location into what the page area shows.

use prism_dom::{Document, NodeId};

use crate::location::Location;

const WELCOME: &str = include_str!("../pages/welcome.html");

/// A loaded page. Until the engine lays out and paints, it's the page's
/// title and its body text.
#[derive(Debug, PartialEq, Eq)]
pub struct Page {
    /// The `<title>`, if it has one.
    pub title: Option<String>,
    /// The body's text with whitespace collapsed, or why it couldn't load.
    pub body: String,
    /// Whether loading failed, so `body` explains why.
    pub failed: bool,
}

impl Page {
    pub fn load(location: &Location) -> Self {
        match location {
            Location::Welcome => Self::from_html(WELCOME),
            Location::File(path) => match std::fs::read_to_string(path) {
                Ok(html) => Self::from_html(&html),
                Err(err) => Self {
                    title: None,
                    body: format!("Couldn't open {}: {err}", path.display()),
                    failed: true,
                },
            },
        }
    }

    pub fn from_html(html: &str) -> Self {
        let document = Document::parse_html(html);
        Self {
            title: title(&document),
            body: body_text(&document),
            failed: false,
        }
    }
}

/// The page's `<title>`, trimmed.
fn title(document: &Document) -> Option<String> {
    document
        .descendants(NodeId::DOCUMENT)
        .find(|&id| {
            document
                .node(id)
                .as_element()
                .is_some_and(|e| e.is_html("title"))
        })
        .map(|id| document.text_content(id).trim().to_owned())
        .filter(|title| !title.is_empty())
}

/// The body's text with whitespace collapsed.
fn body_text(document: &Document) -> String {
    let text = document
        .body()
        .map(|body| document.text_content(body))
        .unwrap_or_default();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn welcome_page_has_a_title_and_text() {
        let page = Page::load(&Location::Welcome);
        assert_eq!(page.title.as_deref(), Some("Welcome to Prism"));
        assert!(page.body.starts_with("Welcome to Prism An experimental"));
        assert!(!page.failed);
    }

    #[test]
    fn missing_file_fails_with_a_message() {
        let page = Page::load(&Location::File(PathBuf::from("/no/such/page.html")));
        assert!(page.failed);
        assert!(page.body.contains("/no/such/page.html"));
    }
}
