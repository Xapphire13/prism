//! Turning what's typed into the address field, or given on the command
//! line, into a URL; and the shell's own pages.

use std::net::IpAddr;
use std::path::Path;

use prism_net::Url;

/// The built-in welcome page.
pub const WELCOME: &str = "prism://welcome";

/// The welcome page's URL.
pub fn welcome() -> Url {
    Url::parse(WELCOME).expect("the welcome page's URL parses")
}

/// Whether the shell answers `url` itself, without fetching it.
pub fn is_internal(url: &Url) -> bool {
    matches!(url.scheme(), "prism" | "about")
}

/// Where an address leads, and whether its scheme was guessed as `https`
/// for a host typed without one, so `http` may be tried if `https` can't
/// be reached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typed {
    pub url: Url,
    pub https_guessed: bool,
}

impl From<Url> for Typed {
    fn from(url: Url) -> Self {
        Self {
            url,
            https_guessed: false,
        }
    }
}

/// The schemes Prism can open.
const SCHEMES: [&str; 6] = ["http", "https", "file", "data", "about", "prism"];

/// Reads an address:
/// - with a scheme Prism opens (`https://…`, `file:///…`, `data:…`,
///   `about:blank`, `prism://welcome`), as it is;
/// - a path (absolute, under `~`, or relative to `cwd`), as a `file:` URL;
/// - a host name, with an optional port and path (`example.com`,
///   `localhost:8000/x`), over `https`, or `http` for `localhost` and IP
///   addresses. Text that names a file in `cwd` is that file, and text
///   without a dot (or a port) is a path.
pub fn parse(input: &str, cwd: &Path) -> Result<Typed, String> {
    let url = parse_url(input, cwd)?;
    let https_guessed = url.scheme() == "https"
        && !input
            .trim_start()
            .to_ascii_lowercase()
            .starts_with("https:");
    Ok(Typed { url, https_guessed })
}

fn parse_url(input: &str, cwd: &Path) -> Result<Url, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("Type an address or a file path".to_owned());
    }
    if ["prism:welcome", "about:welcome", WELCOME]
        .iter()
        .any(|alias| input.eq_ignore_ascii_case(alias))
    {
        return Ok(welcome());
    }
    if let Some(rest) = input.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        return file_url(&Path::new(&home).join(rest));
    }
    if input.starts_with('/') {
        return file_url(Path::new(input));
    }
    if let Ok(url) = Url::parse(input) {
        let scheme = url.scheme();
        if SCHEMES.contains(&scheme) {
            if scheme == "file" && url.to_file_path().is_err() {
                return Err(format!("{input} isn't a local file address"));
            }
            return Ok(url);
        }
        // `localhost:8000` parses as a `localhost:` URL.
        if !looks_like_host(input) {
            return Err(format!("Prism can't open {scheme}: addresses"));
        }
    }
    let relative = cwd.join(input);
    if relative.exists() || !looks_like_host(input) {
        return file_url(&relative);
    }
    let authority = authority(input);
    let host = authority
        .rsplit_once(':')
        .filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit()))
        .map_or(authority, |(host, _)| host);
    let scheme = if is_local(host) { "http" } else { "https" };
    Url::parse(&format!("{scheme}://{input}")).map_err(|_| format!("{input} isn't a valid address"))
}

fn file_url(path: &Path) -> Result<Url, String> {
    Url::from_file_path(path).map_err(|()| format!("{} isn't a valid file path", path.display()))
}

/// The part before the first `/`, `?` or `#`.
fn authority(input: &str) -> &str {
    input.split(['/', '?', '#']).next().unwrap_or(input)
}

/// Whether `input` starts with something that reads as a host, with an
/// optional port: `localhost`, an IP address, or a dotted name.
fn looks_like_host(input: &str) -> bool {
    if input.contains(|c: char| c.is_whitespace() || c == '\\') {
        return false;
    }
    let authority = authority(input);
    if authority.starts_with('[') {
        return authority.contains(']');
    }
    let host = match authority.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => host,
        Some(_) => return false,
        None => authority,
    };
    let dotted = host.contains('.')
        && !host.starts_with('.')
        && !host.ends_with('.')
        && host
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '.');
    dotted || host.eq_ignore_ascii_case("localhost")
}

/// Whether `host` is this machine or an IP address, which are reached over
/// plain `http`.
fn is_local(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost") || host.parse::<IpAddr>().is_ok()
}

/// A short name for a page without a title: a file's name, a site's host,
/// or the address itself.
pub fn short_name(url: &Url) -> String {
    if url.as_str() == WELCOME {
        return "Welcome".to_owned();
    }
    match url.scheme() {
        "file" => url
            .to_file_path()
            .ok()
            .and_then(|path| Some(path.file_name()?.to_string_lossy().into_owned()))
            .unwrap_or_else(|| url.to_string()),
        "http" | "https" => url
            .host_str()
            .map_or_else(|| url.to_string(), str::to_owned),
        _ => url.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> Result<String, String> {
        super::parse(input, Path::new("/work")).map(|typed| String::from(typed.url))
    }

    #[test]
    fn only_hosts_typed_without_a_scheme_guess_https() {
        let guessed = |input| {
            super::parse(input, Path::new("/work"))
                .unwrap()
                .https_guessed
        };
        assert!(guessed("example.com"));
        assert!(guessed("example.com:8443/x"));
        assert!(!guessed("https://example.com"));
        assert!(!guessed("HTTPS://example.com"));
        assert!(!guessed("http://example.com"));
        assert!(!guessed("localhost:8000"), "local hosts get http");
        assert!(!guessed("/a/b.html"));
    }

    #[test]
    fn welcome_aliases() {
        for input in [
            "prism://welcome",
            "prism:welcome",
            " about:welcome ",
            "PRISM://WELCOME",
        ] {
            assert_eq!(parse(input).as_deref(), Ok(WELCOME), "{input}");
        }
    }

    #[test]
    fn addresses_with_a_scheme() {
        for url in [
            "https://example.com/a?b#c",
            "http://info.cern.ch/",
            "file:///a/my%20page.html",
            "data:text/html,%3Cp%3Ehi",
            "about:blank",
        ] {
            assert_eq!(parse(url).as_deref(), Ok(url));
        }
        assert_eq!(
            parse("HTTPS://Example.COM").as_deref(),
            Ok("https://example.com/")
        );
        assert_eq!(
            parse("file://localhost/a.html").as_deref(),
            Ok("file:///a.html")
        );
    }

    #[test]
    fn paths_are_files() {
        let ok = |s: &str| Ok(s.to_owned());
        assert_eq!(parse("/a/b.html"), ok("file:///a/b.html"));
        assert_eq!(parse("/a/my page.html"), ok("file:///a/my%20page.html"));
        assert_eq!(parse("pages/b.html"), ok("file:///work/pages/b.html"));
        assert_eq!(parse("notes"), ok("file:///work/notes"));
        let home = std::env::var("HOME").unwrap();
        assert_eq!(parse("~/x.html"), ok(&format!("file://{home}/x.html")));
    }

    #[test]
    fn host_names_get_a_scheme() {
        let ok = |s: &str| Ok(s.to_owned());
        assert_eq!(parse("example.com"), ok("https://example.com/"));
        assert_eq!(
            parse("en.wikipedia.org/wiki/Web"),
            ok("https://en.wikipedia.org/wiki/Web")
        );
        assert_eq!(
            parse("example.com:8443/x"),
            ok("https://example.com:8443/x")
        );
        assert_eq!(parse("localhost:8000/x"), ok("http://localhost:8000/x"));
        assert_eq!(parse("localhost"), ok("http://localhost/"));
        assert_eq!(parse("127.0.0.1:3000"), ok("http://127.0.0.1:3000/"));
        assert_eq!(parse("[::1]:8080/"), ok("http://[::1]:8080/"));
    }

    #[test]
    fn files_in_the_working_folder_beat_host_names() {
        let dir = std::env::temp_dir().join(format!("prism-address-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.html"), "").unwrap();
        let url = super::parse("index.html", &dir).unwrap().url;
        assert_eq!(url.scheme(), "file");
        assert_eq!(
            super::parse("other.html", &dir).unwrap().url.scheme(),
            "https"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_other_schemes_and_empty_input() {
        assert!(parse("ftp://example.com").unwrap_err().contains("ftp"));
        assert!(parse("mailto:someone@example.com").is_err());
        assert!(parse("file://host/a.html").is_err());
        assert!(parse("   ").is_err());
    }

    #[test]
    fn short_names() {
        let name = |s: &str| short_name(&Url::parse(s).unwrap());
        assert_eq!(name(WELCOME), "Welcome");
        assert_eq!(name("file:///a/my%20page.html"), "my page.html");
        assert_eq!(name("https://example.com/a/b"), "example.com");
        assert_eq!(name("about:blank"), "about:blank");
    }
}
