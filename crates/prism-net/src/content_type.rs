//! `Content-Type` values: parsing them, guessing them from a file's
//! extension, and sniffing them from a body that came without one.

use std::path::Path;

/// A MIME type, as in a `Content-Type` header.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ContentType {
    /// The type and subtype, lowercase, e.g. `text/html`.
    pub essence: String,
    /// The `charset` parameter, if there is one, as given.
    pub charset: Option<String>,
}

impl ContentType {
    /// A type without parameters.
    pub fn new(essence: &str) -> Self {
        Self {
            essence: essence.to_ascii_lowercase(),
            charset: None,
        }
    }

    /// Parses a `Content-Type` header value, e.g.
    /// `text/html; charset="utf-8"`. Returns `None` if there's no
    /// `type/subtype` at its start.
    pub fn parse(value: &str) -> Option<Self> {
        let mut parts = value.split(';');
        let essence = parts.next()?.trim().to_ascii_lowercase();
        let (kind, subtype) = essence.split_once('/')?;
        let token = |s: &str| !s.is_empty() && !s.contains(|c: char| c.is_whitespace() || c == '/');
        if !token(kind) || !token(subtype) {
            return None;
        }
        let charset = parts.find_map(|param| {
            let (name, value) = param.split_once('=')?;
            if !name.trim().eq_ignore_ascii_case("charset") {
                return None;
            }
            let value = value.trim();
            let value = value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .unwrap_or(value);
            (!value.is_empty()).then(|| value.to_owned())
        });
        Some(Self { essence, charset })
    }

    /// Whether it's `text/html`.
    pub fn is_html(&self) -> bool {
        self.essence == "text/html"
    }

    /// Whether it's text that reads sensibly as plain text: any `text/*`,
    /// or JSON, JavaScript or XML.
    pub fn is_text(&self) -> bool {
        self.essence.starts_with("text/")
            || matches!(
                self.essence.as_str(),
                "application/json" | "application/javascript" | "application/xml"
            )
            || self.essence.ends_with("+json")
            || self.essence.ends_with("+xml")
    }

    /// Guesses a file's type from its extension, for `file:` URLs.
    pub(crate) fn from_extension(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        let essence = match extension.as_str() {
            "html" | "htm" => "text/html",
            "xhtml" | "xht" => "application/xhtml+xml",
            "txt" | "text" | "md" => "text/plain",
            "css" => "text/css",
            "js" | "mjs" => "text/javascript",
            "json" => "application/json",
            "xml" => "application/xml",
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "avif" => "image/avif",
            "ico" => "image/x-icon",
            "pdf" => "application/pdf",
            _ => return None,
        };
        Some(Self::new(essence))
    }

    /// Guesses the type of a body that came without one, following the
    /// spirit of the WHATWG MIME sniffing rules: HTML if it starts with an
    /// HTML tag, a few well-known binary formats by their signatures, plain
    /// text if it has no control bytes, and `application/octet-stream`
    /// otherwise.
    pub fn sniff(body: &[u8]) -> Self {
        let head = &body[..body.len().min(1445)];
        if looks_like_html(head) {
            return Self::new("text/html");
        }
        const SIGNATURES: &[(&[u8], &str)] = &[
            (b"%PDF-", "application/pdf"),
            (b"\x89PNG\r\n\x1a\n", "image/png"),
            (b"GIF87a", "image/gif"),
            (b"GIF89a", "image/gif"),
            (b"\xff\xd8\xff", "image/jpeg"),
        ];
        if let Some((_, essence)) = SIGNATURES.iter().find(|(sig, _)| head.starts_with(sig)) {
            return Self::new(essence);
        }
        if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
            return Self::new("image/webp");
        }
        let binary = |b: &u8| matches!(b, 0x00..=0x08 | 0x0b | 0x0e..=0x1a | 0x1c..=0x1f);
        if head.iter().any(binary) {
            Self::new("application/octet-stream")
        } else {
            Self::new("text/plain")
        }
    }
}

/// Whether `head` starts, after whitespace, with a tag only HTML has.
fn looks_like_html(head: &[u8]) -> bool {
    const TAGS: &[&[u8]] = &[
        b"<!doctype html",
        b"<html",
        b"<head",
        b"<script",
        b"<iframe",
        b"<h1",
        b"<div",
        b"<font",
        b"<table",
        b"<a",
        b"<style",
        b"<title",
        b"<b",
        b"<body",
        b"<br",
        b"<p",
        b"<!--",
    ];
    let head = head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(head);
    let start = head
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(head.len());
    let head = &head[start..];
    TAGS.iter().any(|tag| {
        head.len() > tag.len()
            && head[..tag.len()].eq_ignore_ascii_case(tag)
            // The tag must end there, so `<pre>` isn't `<p`.
            && (tag == b"<!--" || matches!(head[tag.len()], b' ' | b'>'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_essence_and_charset() {
        let ct = ContentType::parse("Text/HTML; Charset=\"UTF-8\"").unwrap();
        assert_eq!(ct.essence, "text/html");
        assert_eq!(ct.charset.as_deref(), Some("UTF-8"));
        assert!(ct.is_html());

        let ct = ContentType::parse("text/css;foo=bar; charset=shift_jis ").unwrap();
        assert_eq!(ct.charset.as_deref(), Some("shift_jis"));
        assert_eq!(
            ContentType::parse("application/json").unwrap().charset,
            None
        );
    }

    #[test]
    fn rejects_values_without_a_type_and_subtype() {
        for value in ["", "html", "text/", "/html", "text html/x", "text/ html"] {
            assert_eq!(ContentType::parse(value), None, "{value:?}");
        }
    }

    #[test]
    fn sniffs_html_text_and_binary() {
        let sniff = |body: &[u8]| ContentType::sniff(body).essence;
        assert_eq!(sniff(b"  \n<!DOCTYPE html><p>hi"), "text/html");
        assert_eq!(sniff(b"<HTML>"), "text/html");
        assert_eq!(sniff(b"\xef\xbb\xbf<p>hi</p>"), "text/html");
        assert_eq!(sniff(b"<!-- comment -->"), "text/html");
        assert_eq!(sniff(b"<pre>not a p tag</pre>"), "text/plain");
        assert_eq!(sniff(b"just some text"), "text/plain");
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n...."), "image/png");
        assert_eq!(sniff(b"%PDF-1.7"), "application/pdf");
        assert_eq!(sniff(b"ab\x00cd"), "application/octet-stream");
    }

    #[test]
    fn guesses_from_extensions() {
        let guess = |p: &str| ContentType::from_extension(Path::new(p)).map(|c| c.essence);
        assert_eq!(guess("/a/page.HTML").as_deref(), Some("text/html"));
        assert_eq!(guess("/a/notes.txt").as_deref(), Some("text/plain"));
        assert_eq!(guess("/a/style.css").as_deref(), Some("text/css"));
        assert_eq!(guess("/a/README"), None);
    }

    #[test]
    fn classifies_text_types() {
        assert!(ContentType::new("text/css").is_text());
        assert!(ContentType::new("application/ld+json").is_text());
        assert!(!ContentType::new("image/png").is_text());
    }
}
