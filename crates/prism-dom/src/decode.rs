//! Turning an HTML document's bytes into text: choosing its character
//! encoding the way the HTML standard's encoding sniffing algorithm does,
//! then decoding with it.

use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252, X_USER_DEFINED};

/// How many bytes the `<meta>` prescan looks at.
const PRESCAN_LIMIT: usize = 1024;

/// Decodes an HTML document's bytes, returning the text and the encoding
/// used. `transport_charset` is the `charset` parameter of the response's
/// `Content-Type`, if any.
///
/// The encoding is the first of these that applies:
/// 1. a byte order mark (UTF-8, UTF-16LE or UTF-16BE), which is removed;
/// 2. `transport_charset`, if it's a known encoding label;
/// 3. a `<meta charset>` or `<meta http-equiv=content-type content=…>` in
///    the first 1024 bytes, found by the standard's prescan;
/// 4. UTF-8, if the bytes are valid UTF-8;
/// 5. windows-1252.
///
/// Malformed sequences decode to U+FFFD.
pub fn decode_html(bytes: &[u8], transport_charset: Option<&str>) -> (String, &'static Encoding) {
    if let Some((encoding, bom_length)) = Encoding::for_bom(bytes) {
        let text = encoding.decode_without_bom_handling(&bytes[bom_length..]).0;
        return (text.into_owned(), encoding);
    }
    let encoding = transport_charset
        .and_then(|label| Encoding::for_label(label.as_bytes()))
        .or_else(|| prescan(&bytes[..bytes.len().min(PRESCAN_LIMIT)]))
        .unwrap_or_else(|| {
            if std::str::from_utf8(bytes).is_ok() {
                UTF_8
            } else {
                WINDOWS_1252
            }
        });
    let text = encoding.decode_without_bom_handling(bytes).0;
    (text.into_owned(), encoding)
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b'\t' | b'\n' | 0x0c | b'\r' | b' ')
}

/// Whether `bytes` at `at` starts with `prefix`, ignoring ASCII case.
fn starts_with_ignore_case(bytes: &[u8], at: usize, prefix: &[u8]) -> bool {
    bytes
        .get(at..at + prefix.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
}

/// The standard's "prescan a byte stream to determine its encoding": looks
/// for an encoding declared by a `<meta>` element, skipping comments and
/// the attributes of other tags.
fn prescan(bytes: &[u8]) -> Option<&'static Encoding> {
    let mut pos = 0;
    while pos < bytes.len() {
        if bytes[pos..].starts_with(b"<!--") {
            // To the end of the first `-->`, which may share the opening's
            // dashes, as in `<!-->`.
            let dashes = bytes[pos + 2..].windows(3).position(|w| w == b"-->")?;
            // At the `>`.
            pos += 2 + dashes + 2;
        } else if starts_with_ignore_case(bytes, pos, b"<meta")
            && bytes
                .get(pos + 5)
                .is_some_and(|&b| is_space(b) || b == b'/')
        {
            pos += 5;
            if let Some(encoding) = meta(bytes, &mut pos)? {
                return Some(encoding);
            }
        } else if bytes[pos] == b'<'
            && (bytes.get(pos + 1).is_some_and(u8::is_ascii_alphabetic)
                || (bytes.get(pos + 1) == Some(&b'/')
                    && bytes.get(pos + 2).is_some_and(u8::is_ascii_alphabetic)))
        {
            // Another tag: skip its name and attributes.
            pos += bytes[pos..]
                .iter()
                .position(|&b| is_space(b) || b == b'>')?;
            while attribute(bytes, &mut pos)?.is_some() {}
        } else if bytes[pos..].starts_with(b"<!")
            || bytes[pos..].starts_with(b"</")
            || bytes[pos..].starts_with(b"<?")
        {
            pos += bytes[pos..].iter().position(|&b| b == b'>')?;
        }
        pos += 1;
    }
    None
}

/// Reads a `<meta>` tag's attributes from `pos`, returning the encoding it
/// declares, if any. The outer `None` means the bytes ran out.
fn meta(bytes: &[u8], pos: &mut usize) -> Option<Option<&'static Encoding>> {
    let mut seen: Vec<Vec<u8>> = Vec::new();
    let mut got_pragma = false;
    let mut need_pragma = None;
    let mut charset = None;
    while let Some((name, value)) = attribute(bytes, pos)? {
        if seen.contains(&name) {
            continue;
        }
        match name.as_slice() {
            b"http-equiv" => got_pragma |= value == b"content-type",
            b"content" if charset.is_none() => {
                if let Some(label) = charset_from_content(&value) {
                    charset = Encoding::for_label(label);
                    need_pragma = Some(true);
                }
            }
            b"charset" => {
                charset = Encoding::for_label(&value);
                need_pragma = Some(false);
            }
            _ => {}
        }
        seen.push(name);
    }
    let declared = match need_pragma {
        None => None,
        Some(true) if !got_pragma => None,
        _ => charset,
    };
    // A document can't declare itself UTF-16: its bytes would have to be
    // ASCII-compatible for the declaration to be read at all.
    Some(declared.map(|encoding| {
        if encoding == UTF_16BE || encoding == UTF_16LE {
            UTF_8
        } else if encoding == X_USER_DEFINED {
            WINDOWS_1252
        } else {
            encoding
        }
    }))
}

/// An attribute's lowercased name and value, as the prescan reads them.
type NameValue = (Vec<u8>, Vec<u8>);

/// The standard's "get an attribute": reads one attribute from `pos`,
/// returning its lowercased name and value, or `Some(None)` at the end of
/// the tag. The outer `None` means the bytes ran out.
fn attribute(bytes: &[u8], pos: &mut usize) -> Option<Option<NameValue>> {
    let byte = |pos: usize| bytes.get(pos).copied();
    while is_space(byte(*pos)?) || byte(*pos)? == b'/' {
        *pos += 1;
    }
    if byte(*pos)? == b'>' {
        return Some(None);
    }
    let mut name = Vec::new();
    let mut value = Vec::new();
    // The name.
    loop {
        match byte(*pos)? {
            b'=' if !name.is_empty() => {
                *pos += 1;
                break;
            }
            b if is_space(b) => {
                while is_space(byte(*pos)?) {
                    *pos += 1;
                }
                if byte(*pos)? != b'=' {
                    return Some(Some((name, value)));
                }
                *pos += 1;
                break;
            }
            b'/' | b'>' => return Some(Some((name, value))),
            b => name.push(b.to_ascii_lowercase()),
        }
        *pos += 1;
    }
    // The value.
    while is_space(byte(*pos)?) {
        *pos += 1;
    }
    match byte(*pos)? {
        quote @ (b'"' | b'\'') => loop {
            *pos += 1;
            match byte(*pos)? {
                b if b == quote => {
                    *pos += 1;
                    return Some(Some((name, value)));
                }
                b => value.push(b.to_ascii_lowercase()),
            }
        },
        b'>' => return Some(Some((name, value))),
        _ => {}
    }
    loop {
        match byte(*pos)? {
            b if is_space(b) || b == b'>' => return Some(Some((name, value))),
            b => value.push(b.to_ascii_lowercase()),
        }
        *pos += 1;
    }
}

/// The standard's "extract a character encoding from a meta element": the
/// `charset=…` label in a `content` attribute such as
/// `text/html; charset=utf-8`.
fn charset_from_content(content: &[u8]) -> Option<&[u8]> {
    let mut pos = 0;
    loop {
        pos += content[pos..]
            .windows(7)
            .position(|w| w.eq_ignore_ascii_case(b"charset"))?
            + 7;
        while content.get(pos).is_some_and(|&b| is_space(b)) {
            pos += 1;
        }
        if content.get(pos) == Some(&b'=') {
            break;
        }
    }
    pos += 1;
    while content.get(pos).is_some_and(|&b| is_space(b)) {
        pos += 1;
    }
    match *content.get(pos)? {
        quote @ (b'"' | b'\'') => {
            let rest = &content[pos + 1..];
            let end = rest.iter().position(|&b| b == quote)?;
            Some(&rest[..end])
        }
        _ => {
            let rest = &content[pos..];
            let end = rest
                .iter()
                .position(|&b| is_space(b) || b == b';')
                .unwrap_or(rest.len());
            Some(&rest[..end])
        }
    }
}

#[cfg(test)]
mod tests {
    use encoding_rs::{EUC_JP, ISO_8859_2, SHIFT_JIS};

    use super::*;

    /// "日本" in Shift_JIS.
    const NIHON_SJIS: &[u8] = b"\x93\xfa\x96\x7b";

    /// A case's name, bytes and transport charset, and the encoding and
    /// text expected.
    type Case<'a> = (
        &'a str,
        &'a [u8],
        Option<&'a str>,
        &'static Encoding,
        &'a str,
    );

    #[test]
    fn chooses_the_encoding_in_order_of_precedence() {
        let meta_sjis = [b"<meta charset=shift_jis><p>".as_slice(), NIHON_SJIS].concat();
        let cases: &[Case] = &[
            // A BOM beats everything.
            (
                "utf-8 bom",
                b"\xef\xbb\xbf<meta charset=shift_jis>\xc3\xa9",
                Some("shift_jis"),
                UTF_8,
                "<meta charset=shift_jis>é",
            ),
            (
                "utf-16le bom",
                b"\xff\xfeh\0i\0",
                Some("utf-8"),
                UTF_16LE,
                "hi",
            ),
            ("utf-16be bom", b"\xfe\xff\0h\0i", None, UTF_16BE, "hi"),
            // Then the Content-Type's charset.
            (
                "header beats meta",
                b"<meta charset=utf-8>\xe9",
                Some("windows-1252"),
                WINDOWS_1252,
                "<meta charset=utf-8>é",
            ),
            (
                "header label aliases",
                b"\xe9",
                Some(" Latin1 "),
                WINDOWS_1252,
                "é",
            ),
            (
                "unknown header falls through",
                &meta_sjis,
                Some("no-such-charset"),
                SHIFT_JIS,
                "<meta charset=shift_jis><p>日本",
            ),
            // Then <meta>.
            (
                "meta charset",
                &meta_sjis,
                None,
                SHIFT_JIS,
                "<meta charset=shift_jis><p>日本",
            ),
            // Then UTF-8 if valid, else windows-1252.
            ("valid utf-8", "<p>café".as_bytes(), None, UTF_8, "<p>café"),
            (
                "invalid utf-8",
                b"<p>caf\xe9",
                None,
                WINDOWS_1252,
                "<p>café",
            ),
            ("ascii", b"<p>plain", None, UTF_8, "<p>plain"),
        ];
        for &(name, bytes, header, encoding, text) in cases {
            let (decoded, used) = decode_html(bytes, header);
            assert_eq!(used, encoding, "{name}");
            assert_eq!(decoded, text, "{name}");
        }
    }

    #[test]
    fn prescans_meta_declarations() {
        let cases: &[(&str, &str, Option<&'static Encoding>)] = &[
            ("charset", "<meta charset=iso-8859-2>", Some(ISO_8859_2)),
            (
                "quoted, uppercase",
                "<META CHARSET=\"Shift_JIS\">",
                Some(SHIFT_JIS),
            ),
            ("single quotes", "<meta charset='euc-jp'>", Some(EUC_JP)),
            ("slash after meta", "<meta/charset=euc-jp>", Some(EUC_JP)),
            ("spaces around =", "<meta charset = euc-jp >", Some(EUC_JP)),
            (
                "pragma",
                "<meta http-equiv=Content-Type content=\"text/html; charset=shift_jis\">",
                Some(SHIFT_JIS),
            ),
            (
                "pragma after content",
                "<meta content='text/html;charset=euc-jp' http-equiv='content-type'>",
                Some(EUC_JP),
            ),
            (
                "content without pragma",
                "<meta content=\"text/html; charset=shift_jis\">",
                None,
            ),
            (
                "charset needs no pragma",
                "<meta name=x charset=euc-jp>",
                Some(EUC_JP),
            ),
            (
                "first charset attribute wins",
                "<meta charset=euc-jp charset=shift_jis>",
                Some(EUC_JP),
            ),
            ("unknown label", "<meta charset=nonsense>", None),
            ("utf-16 means utf-8", "<meta charset=utf-16le>", Some(UTF_8)),
            (
                "x-user-defined means 1252",
                "<meta charset=x-user-defined>",
                Some(WINDOWS_1252),
            ),
            (
                "after other tags",
                "<!DOCTYPE html><html lang=en><head><title>x</title><meta charset=euc-jp>",
                Some(EUC_JP),
            ),
            (
                "in a comment",
                "<!-- <meta charset=euc-jp> --><meta charset=shift_jis>",
                Some(SHIFT_JIS),
            ),
            ("short comment", "<!--><meta charset=euc-jp>", Some(EUC_JP)),
            (
                "in another tag's attribute",
                "<div title='<meta charset=euc-jp>'><meta charset=shift_jis>",
                Some(SHIFT_JIS),
            ),
            ("not a meta tag", "<metadata charset=euc-jp>", None),
            ("unterminated", "<meta charset=euc-jp", None),
            ("none", "<p>hello</p>", None),
        ];
        for &(name, html, expected) in cases {
            assert_eq!(prescan(html.as_bytes()), expected, "{name}");
        }
    }

    #[test]
    fn prescan_stops_after_1024_bytes() {
        let early = format!("{}<meta charset=shift_jis>", " ".repeat(990));
        let late = format!("{}<meta charset=shift_jis>", " ".repeat(1010));
        assert_eq!(decode_html(early.as_bytes(), None).1, SHIFT_JIS);
        assert_eq!(decode_html(late.as_bytes(), None).1, UTF_8);
    }

    #[test]
    fn extracts_charset_from_content() {
        let extract = |s: &str| charset_from_content(s.as_bytes()).map(|b| b.to_vec());
        assert_eq!(extract("text/html; charset=utf-8"), Some(b"utf-8".to_vec()));
        assert_eq!(
            extract("text/html;charset=\"euc-jp\"; x"),
            Some(b"euc-jp".to_vec())
        );
        assert_eq!(
            extract("charsetx; charset = koi8-r"),
            Some(b"koi8-r".to_vec())
        );
        assert_eq!(extract("text/html; charset=\"unterminated"), None);
        assert_eq!(extract("text/html"), None);
    }
}
