//! Where a tab can point: the built-in welcome page or a local file.

use std::fmt;
use std::path::{Path, PathBuf};

/// A page a tab can show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    /// The built-in welcome page, `prism://welcome`.
    Welcome,
    /// A local file, by absolute path.
    File(PathBuf),
}

const WELCOME: &str = "prism://welcome";

impl Location {
    /// Reads what was typed into the address field, or given on the command
    /// line. Paths without a scheme are files: absolute, under `~`, or
    /// relative to `cwd`.
    pub fn parse(input: &str, cwd: &Path) -> Result<Self, String> {
        let input = input.trim();
        if input.is_empty() {
            return Err("Type a file path or a file:// address".to_owned());
        }
        if matches!(input, "prism://welcome" | "prism:welcome" | "about:welcome") {
            return Ok(Self::Welcome);
        }
        if let Some(path) = input.strip_prefix("file://") {
            // `file://localhost/path` names the same file as `file:///path`.
            let path = path.strip_prefix("localhost").unwrap_or(path);
            if !path.starts_with('/') {
                return Err(format!("{input} isn't a local file address"));
            }
            return Ok(Self::File(PathBuf::from(percent_decode(path))));
        }
        if let Some((scheme, _)) = input.split_once("://") {
            return Err(format!(
                "Prism can't open {scheme}:// addresses yet, only local files"
            ));
        }
        if let Some(rest) = input.strip_prefix("~/")
            && let Some(home) = std::env::var_os("HOME")
        {
            return Ok(Self::File(PathBuf::from(home).join(rest)));
        }
        Ok(Self::File(cwd.join(input)))
    }

    /// The name of the file, or of the built-in page, for a tab without a
    /// title.
    pub fn short_name(&self) -> String {
        match self {
            Self::Welcome => "Welcome".to_owned(),
            Self::File(path) => path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            ),
        }
    }
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Welcome => f.write_str(WELCOME),
            Self::File(path) => {
                let path = percent_encode(&path.to_string_lossy());
                write!(f, "file://{path}")
            }
        }
    }
}

/// Escapes the characters that would change a `file://` address's meaning.
fn percent_encode(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        match c {
            '%' => out.push_str("%25"),
            ' ' => out.push_str("%20"),
            '#' => out.push_str("%23"),
            '?' => out.push_str("%3F"),
            c => out.push(c),
        }
    }
    out
}

/// Decodes `%XX` escapes, leaving malformed ones as they are.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = s.get(i + 1..i + 3)
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> Result<Location, String> {
        Location::parse(input, Path::new("/work"))
    }

    #[test]
    fn welcome_aliases() {
        for input in ["prism://welcome", "prism:welcome", " about:welcome "] {
            assert_eq!(parse(input), Ok(Location::Welcome));
        }
    }

    #[test]
    fn file_addresses_and_paths() {
        let file = |p: &str| Ok(Location::File(PathBuf::from(p)));
        assert_eq!(parse("file:///a/b.html"), file("/a/b.html"));
        assert_eq!(parse("file://localhost/a/b.html"), file("/a/b.html"));
        assert_eq!(parse("file:///a/my%20page.html"), file("/a/my page.html"));
        assert_eq!(parse("/a/b.html"), file("/a/b.html"));
        assert_eq!(parse("pages/b.html"), file("/work/pages/b.html"));
    }

    #[test]
    fn rejects_other_schemes_and_empty_input() {
        assert!(parse("https://example.com").is_err());
        assert!(parse("file://host/a.html").is_err());
        assert!(parse("   ").is_err());
    }

    #[test]
    fn displays_as_an_address_that_parses_back() {
        let location = Location::File(PathBuf::from("/a/my page #1.html"));
        let shown = location.to_string();
        assert_eq!(shown, "file:///a/my%20page%20%231.html");
        assert_eq!(parse(&shown), Ok(location));
        assert_eq!(Location::Welcome.to_string(), "prism://welcome");
    }
}
