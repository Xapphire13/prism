//! Decoding a fetched style sheet's bytes into text, as CSS Syntax 3
//! § 3.2 says.

use prism_dom::Encoding;

/// Decodes a style sheet's `bytes`. The encoding is, in order: the one a
/// byte order mark gives, the `charset` from its `Content-Type`, the one an
/// `@charset "…";` at the very start names, `fallback` (the encoding of
/// the document that linked it), or else UTF-8. A UTF-16 `@charset` means
/// UTF-8, since a sheet that could say so in ASCII isn't UTF-16.
pub fn decode_stylesheet(
    bytes: &[u8],
    charset: Option<&str>,
    fallback: Option<&'static Encoding>,
) -> String {
    let utf8 = Encoding::for_label(b"utf-8").expect("utf-8 is an encoding label");
    let encoding = Encoding::for_bom(bytes)
        .map(|(encoding, _)| encoding)
        .or_else(|| charset.and_then(|label| Encoding::for_label(label.trim().as_bytes())))
        .or_else(|| {
            charset_rule(bytes)
                .and_then(Encoding::for_label)
                .map(|encoding| {
                    if encoding.name().starts_with("UTF-16") {
                        utf8
                    } else {
                        encoding
                    }
                })
        })
        .or(fallback)
        .unwrap_or(utf8);
    // `decode` also honours a byte order mark, and strips it.
    encoding.decode(bytes).0.into_owned()
}

/// The label in an `@charset "…";` rule at the very start of `bytes`,
/// written exactly so.
fn charset_rule(bytes: &[u8]) -> Option<&[u8]> {
    let rest = bytes.strip_prefix(b"@charset \"")?;
    let end = rest.iter().take(1024).position(|&b| b == b'"')?;
    rest[end..].starts_with(b"\";").then_some(&rest[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_by_bom_header_rule_then_fallback() {
        let latin1 = Encoding::for_label(b"windows-1252");
        // A BOM beats everything.
        assert_eq!(
            decode_stylesheet(b"\xef\xbb\xbfp{content:'\xc3\xa9'}", Some("latin1"), latin1),
            "p{content:'é'}"
        );
        // Then the Content-Type's charset.
        assert_eq!(
            decode_stylesheet(b"@charset \"utf-8\";\xe9", Some("windows-1252"), None),
            "@charset \"utf-8\";é"
        );
        // Then @charset, exactly as written.
        assert_eq!(
            decode_stylesheet(b"@charset \"iso-8859-1\";\xe9", None, None),
            "@charset \"iso-8859-1\";é"
        );
        assert_eq!(
            decode_stylesheet(b"@charset 'iso-8859-1';\xc3\xa9", None, None),
            "@charset 'iso-8859-1';é",
            "single quotes aren't the rule, so UTF-8"
        );
        // A UTF-16 @charset means UTF-8.
        assert_eq!(
            decode_stylesheet(b"@charset \"utf-16\";\xc3\xa9", None, latin1),
            "@charset \"utf-16\";é"
        );
        // Then the document's encoding, then UTF-8.
        assert_eq!(decode_stylesheet(b"\xe9", None, latin1), "é");
        assert_eq!(decode_stylesheet(b"\xc3\xa9", None, None), "é");
    }
}
