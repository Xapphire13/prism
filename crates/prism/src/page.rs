//! Loading a location into a parsed, styled document.

use prism_css::{Styles, compute_styles};
use prism_dom::{Document, NodeId};

use crate::location::Location;

const WELCOME: &str = include_str!("../pages/welcome.html");

/// A loaded page: its document and computed styles, ready to lay out.
pub struct Page {
    /// The `<title>`, if it has one.
    pub title: Option<String>,
    pub document: Document,
    pub styles: Styles,
    /// Whether loading failed, so the document is an error page.
    pub failed: bool,
}

impl std::fmt::Debug for Page {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Page")
            .field("title", &self.title)
            .field("failed", &self.failed)
            .finish_non_exhaustive()
    }
}

impl Page {
    pub fn load(location: &Location) -> Self {
        match location {
            Location::Welcome => Self::from_html(WELCOME),
            Location::File(path) => match std::fs::read_to_string(path) {
                Ok(html) => Self::from_html(&html),
                Err(err) => Self {
                    failed: true,
                    ..Self::from_html(&error_page(&format!(
                        "Couldn't open {}: {err}",
                        path.display()
                    )))
                },
            },
        }
    }

    pub fn from_html(html: &str) -> Self {
        let document = Document::parse_html(html);
        let styles = compute_styles(&document);
        Self {
            title: title(&document),
            document,
            styles,
            failed: false,
        }
    }
}

/// A page explaining why loading failed.
fn error_page(message: &str) -> String {
    let message = message
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        "<!DOCTYPE html><style>body {{ font-family: system-ui, sans-serif; margin: 48px; color: #555 }} \
         h1 {{ font-size: 22px; color: #222; margin: 0 0 12px }}</style>\
         <h1>This page couldn't be loaded</h1><p>{message}</p>"
    )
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn welcome_page_has_a_title() {
        let page = Page::load(&Location::Welcome);
        assert_eq!(page.title.as_deref(), Some("Welcome to Prism"));
        assert!(!page.failed);
    }

    #[test]
    fn missing_file_shows_an_error_page() {
        let page = Page::load(&Location::File(PathBuf::from("/no/such/<page>.html")));
        assert!(page.failed);
        let body = page.document.body().unwrap();
        assert!(
            page.document
                .text_content(body)
                .contains("/no/such/<page>.html")
        );
    }
}
