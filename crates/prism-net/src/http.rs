//! Fetching over HTTP(S), following redirects by hand.

use reqwest::header::{ACCEPT, ACCEPT_LANGUAGE, HeaderMap, HeaderValue, LOCATION, REFERER};
use reqwest::{Method, StatusCode};
use url::Url;

use crate::fetch::ProgressState;
use crate::{Config, ContentType, NetError, Request, Response};

/// The HTTP client a fetcher shares between its fetches.
pub(crate) fn client(config: &Config) -> Result<reqwest::Client, NetError> {
    let mut headers = HeaderMap::new();
    if let Ok(value) = HeaderValue::from_str(&config.accept_language) {
        headers.insert(ACCEPT_LANGUAGE, value);
    }
    let certs = config
        .extra_root_certs
        .iter()
        .map(|der| reqwest::Certificate::from_der(der))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| NetError::Tls(format!("a root certificate didn't parse: {err}")))?;
    reqwest::Client::builder()
        .user_agent(config.user_agent.as_str())
        .default_headers(headers)
        // Followed in `fetch`, to record each hop and apply our own rules.
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(config.connect_timeout)
        .read_timeout(config.read_timeout)
        .tls_certs_merge(certs)
        .build()
        .map_err(|err| NetError::Tls(chain(&err)))
}

/// Fetches `request`, following up to `config.max_redirects` redirects,
/// and trying `http` if it asks for that and `https` can't be reached.
pub(crate) async fn fetch(
    client: &reqwest::Client,
    config: &Config,
    request: &Request,
    progress: &ProgressState,
) -> Result<Response, NetError> {
    let failure = match follow(client, config, request, &request.url, progress).await {
        Ok(response) => return Ok(response),
        Err(failure) => failure,
    };
    let unreachable = matches!(failure.error, NetError::Connect(_) | NetError::Tls(_));
    if !(request.http_fallback
        && request.url.scheme() == "https"
        && failure.before_redirects
        && unreachable)
    {
        return Err(failure.error);
    }
    let mut http = request.url.clone();
    http.set_scheme("http")
        .expect("https URLs can become http URLs");
    // Progress starts again for the second attempt.
    progress.set(0, None);
    follow(client, config, request, &http, progress)
        .await
        .map_err(|_| failure.error)
}

/// Why a fetch failed, and whether it failed before any redirect.
struct Failure {
    error: NetError,
    before_redirects: bool,
}

/// Fetches `url` for `request`, following redirects.
async fn follow(
    client: &reqwest::Client,
    config: &Config,
    request: &Request,
    start: &Url,
    progress: &ProgressState,
) -> Result<Response, Failure> {
    let fail = |error, redirects: &Vec<Url>| Failure {
        error,
        before_redirects: redirects.is_empty(),
    };
    let mut url = start.clone();
    let mut method = Method::GET;
    let mut redirects: Vec<Url> = Vec::new();
    loop {
        let mut builder = client
            .request(method.clone(), url.as_str())
            .header(ACCEPT, request.destination.accept());
        if let Some(referrer) = request.referrer.as_ref().and_then(referrer_header) {
            builder = builder.header(REFERER, referrer);
        }
        let response = match builder.send().await {
            Ok(response) => response,
            Err(err) => return Err(fail(map_error(&err), &redirects)),
        };
        let next = match redirect_target(&url, &response) {
            Ok(Some(next)) => next,
            Ok(None) => {
                let before_redirects = redirects.is_empty();
                return read(response, url, redirects, config, progress)
                    .await
                    .map_err(|error| Failure {
                        error,
                        before_redirects,
                    });
            }
            Err(error) => return Err(fail(error, &redirects)),
        };
        if redirects.len() >= config.max_redirects {
            return Err(fail(NetError::TooManyRedirects, &redirects));
        }
        if !matches!(next.scheme(), "http" | "https") {
            let scheme = next.scheme().to_owned();
            return Err(fail(NetError::UnsupportedScheme(scheme), &redirects));
        }
        let visited = |u: &Url| without_fragment(u) == without_fragment(&next);
        if visited(&url) || redirects.iter().any(visited) {
            return Err(fail(NetError::RedirectLoop, &redirects));
        }
        method = redirect_method(response.status(), method);
        redirects.push(std::mem::replace(&mut url, next));
    }
}

/// Where a redirect response sends us, or `None` if it isn't one.
fn redirect_target(url: &Url, response: &reqwest::Response) -> Result<Option<Url>, NetError> {
    let status = response.status().as_u16();
    if !matches!(status, 301 | 302 | 303 | 307 | 308) {
        return Ok(None);
    }
    let Some(location) = response.headers().get(LOCATION) else {
        // A redirect status without a Location is shown as it is.
        return Ok(None);
    };
    let location = String::from_utf8_lossy(location.as_bytes()).into_owned();
    let mut next = url
        .join(location.trim())
        .map_err(|_| NetError::InvalidRedirect(location.clone()))?;
    // A Location without a fragment keeps the original one.
    if next.fragment().is_none() && url.fragment().is_some() {
        next.set_fragment(url.fragment());
    }
    Ok(Some(next))
}

/// The method to redirect with: 303 always becomes GET, and so do POSTs
/// redirected by 301 and 302, as browsers do. Others keep their method.
pub(crate) fn redirect_method(status: StatusCode, method: Method) -> Method {
    match status.as_u16() {
        303 if method != Method::HEAD => Method::GET,
        301 | 302 if method == Method::POST => Method::GET,
        _ => method,
    }
}

fn without_fragment(url: &Url) -> Url {
    let mut url = url.clone();
    url.set_fragment(None);
    url
}

/// The `Referer` to send for `referrer`: HTTP(S) only, without the
/// fragment or credentials.
fn referrer_header(referrer: &Url) -> Option<String> {
    if !matches!(referrer.scheme(), "http" | "https") {
        return None;
    }
    let mut referrer = without_fragment(referrer);
    let _ = referrer.set_username("");
    let _ = referrer.set_password(None);
    Some(referrer.into())
}

/// Reads the final response's body, within the size limit.
async fn read(
    mut response: reqwest::Response,
    url: Url,
    redirects: Vec<Url>,
    config: &Config,
    progress: &ProgressState,
) -> Result<Response, NetError> {
    let expected = response.content_length();
    if expected.is_some_and(|len| len > config.max_body) {
        return Err(NetError::BodyTooLarge);
    }
    progress.set(0, expected);
    let status = response.status();
    let headers: Vec<(String, String)> = response
        .headers()
        .iter()
        .map(|(name, value)| {
            let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
            (name.as_str().to_owned(), value)
        })
        .collect();
    let content_type = headers
        .iter()
        .find(|(name, _)| name == "content-type")
        .and_then(|(_, value)| ContentType::parse(value));

    let capacity = expected.unwrap_or(0).min(1024 * 1024) as usize;
    let mut body = Vec::with_capacity(capacity);
    while let Some(chunk) = response.chunk().await.map_err(|err| map_error(&err))? {
        if (body.len() + chunk.len()) as u64 > config.max_body {
            return Err(NetError::BodyTooLarge);
        }
        body.extend_from_slice(&chunk);
        progress.set(body.len() as u64, expected);
    }
    Ok(Response {
        url,
        redirects,
        status: status.as_u16(),
        status_text: status.canonical_reason().unwrap_or("").to_owned(),
        headers,
        content_type,
        body,
    })
}

/// Sorts a client error into DNS, connect, TLS, timeout or I/O, by what's
/// in its chain of causes, with a message a person can read.
fn map_error(err: &reqwest::Error) -> NetError {
    if err.is_timeout() {
        return NetError::Timeout;
    }
    let mut io_kind = None;
    let mut innermost = err.to_string();
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(e) = cause {
        if let Some(tls) = e.downcast_ref::<rustls::Error>() {
            return NetError::Tls(describe_tls(tls));
        }
        innermost = e.to_string();
        cause = match e.downcast_ref::<std::io::Error>() {
            Some(io) if io.kind() == std::io::ErrorKind::TimedOut => return NetError::Timeout,
            // An `io::Error`'s `source()` skips the error it wraps, which is
            // where rustls's errors are, so step into it instead.
            Some(io) => {
                io_kind = Some(io.kind());
                io.get_ref()
                    .map(|inner| inner as &(dyn std::error::Error + 'static))
            }
            None => e.source(),
        };
    }
    if !err.is_connect() {
        return NetError::Io(chain(err));
    }
    if chain(err).contains("dns error") {
        return NetError::Dns("no server has that name".to_owned());
    }
    use std::io::ErrorKind;
    let reason = match io_kind {
        Some(ErrorKind::ConnectionRefused) => "the server refused the connection",
        Some(ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted) => {
            "the connection was reset"
        }
        Some(ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable) => {
            "the server can't be reached"
        }
        Some(ErrorKind::NetworkDown) => "the network is down",
        _ => return NetError::Connect(innermost),
    };
    NetError::Connect(reason.to_owned())
}

/// Why a TLS handshake failed, in words.
fn describe_tls(err: &rustls::Error) -> String {
    use rustls::Error;
    let reason = match err {
        Error::InvalidCertificate(cert) => return describe_certificate(cert),
        Error::NoCertificatesPresented => "the server sent no certificate",
        Error::InvalidMessage(_)
        | Error::InappropriateMessage { .. }
        | Error::InappropriateHandshakeMessage { .. }
        | Error::DecryptError => "the server didn't answer with a secure connection",
        Error::AlertReceived(_) => "the server refused the secure connection",
        Error::PeerIncompatible(_) => "the server's security settings aren't supported",
        other => return other.to_string(),
    };
    reason.to_owned()
}

/// What's wrong with a server's certificate, in words.
fn describe_certificate(err: &rustls::CertificateError) -> String {
    use rustls::CertificateError as E;
    let reason = match err {
        E::Expired | E::ExpiredContext { .. } => "the certificate has expired",
        E::NotValidYet | E::NotValidYetContext { .. } => "the certificate isn't valid yet",
        E::UnknownIssuer => "the certificate isn't from a trusted authority",
        E::NotValidForName | E::NotValidForNameContext { .. } => {
            "the certificate is for a different site"
        }
        E::Revoked => "the certificate has been revoked",
        E::BadSignature
        | E::UnsupportedSignatureAlgorithmContext { .. }
        | E::UnsupportedSignatureAlgorithmForPublicKeyContext { .. } => {
            "the certificate's signature can't be checked"
        }
        // The system's verifier explains itself, with a status code on
        // the end, e.g. `“example.com” certificate is expired: -67818`.
        E::Other(other) => return without_status_code(&other.to_string()),
        _ => "the certificate isn't valid",
    };
    reason.to_owned()
}

/// `message` without a trailing `: <number>`.
fn without_status_code(message: &str) -> String {
    match message.rsplit_once(": ") {
        Some((text, code)) if code.trim_start_matches('-').parse::<i64>().is_ok() => {
            text.to_owned()
        }
        _ => message.to_owned(),
    }
}

/// An error and its causes, as one line.
fn chain(err: &dyn std::error::Error) -> String {
    let mut out = err.to_string();
    let mut cause = err.source();
    while let Some(e) = cause {
        let message = e.to_string();
        if !out.contains(&message) {
            out.push_str(": ");
            out.push_str(&message);
        }
        cause = e.source();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_methods() {
        let see_other = StatusCode::SEE_OTHER;
        assert_eq!(redirect_method(see_other, Method::POST), Method::GET);
        assert_eq!(redirect_method(see_other, Method::PUT), Method::GET);
        assert_eq!(redirect_method(see_other, Method::HEAD), Method::HEAD);
        assert_eq!(
            redirect_method(StatusCode::FOUND, Method::POST),
            Method::GET
        );
        assert_eq!(redirect_method(StatusCode::FOUND, Method::PUT), Method::PUT);
        let temporary = StatusCode::TEMPORARY_REDIRECT;
        assert_eq!(redirect_method(temporary, Method::POST), Method::POST);
    }

    #[test]
    fn certificate_errors_read_as_words() {
        use rustls::CertificateError;
        let expired = rustls::Error::InvalidCertificate(CertificateError::Expired);
        assert_eq!(describe_tls(&expired), "the certificate has expired");
        let name = rustls::Error::InvalidCertificate(CertificateError::NotValidForName);
        assert_eq!(
            describe_tls(&name),
            "the certificate is for a different site"
        );
        assert_eq!(
            without_status_code("“www.cern.ch” certificate is expired: -67818"),
            "“www.cern.ch” certificate is expired"
        );
        assert_eq!(without_status_code("a: b"), "a: b");
    }

    #[test]
    fn referrers_drop_fragments_and_credentials() {
        let url = Url::parse("https://user:pw@example.com/a?b#c").unwrap();
        assert_eq!(
            referrer_header(&url).as_deref(),
            Some("https://example.com/a?b")
        );
        assert_eq!(referrer_header(&Url::parse("file:///a").unwrap()), None);
    }
}
