//! Fetching from a scripted server on 127.0.0.1, and from `file:` and
//! `data:` URLs, awaited by an executor that isn't tokio's, as FernUI's
//! isn't.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Mutex;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use prism_net::{Config, Destination, Fetcher, NetError, Request, Response, Url};
use support::{Server, block_on, respond};

mod support {
    use std::future::Future;
    use std::pin::pin;
    use std::sync::Arc;
    use std::task::{Context, Poll, Wake};

    use super::*;

    struct Unpark(std::thread::Thread);

    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }

    /// Polls `future` on this thread until it's ready, parking between
    /// wakes, and panics if that takes more than ten seconds.
    pub fn block_on<F: Future>(future: F) -> F::Output {
        let waker = Arc::new(Unpark(std::thread::current())).into();
        let mut cx = Context::from_waker(&waker);
        let mut future = pin!(future);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
                return output;
            }
            let now = Instant::now();
            assert!(now < deadline, "the future took more than ten seconds");
            std::thread::park_timeout(deadline - now);
        }
    }

    /// A request the server received.
    #[derive(Clone, Debug)]
    pub struct Seen {
        pub method: String,
        pub path: String,
        pub headers: Vec<(String, String)>,
    }

    impl Seen {
        pub fn header(&self, name: &str) -> Option<&str> {
            self.headers
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str())
        }
    }

    type Handler = dyn Fn(&Seen, &mut TcpStream) + Send + Sync;

    /// An HTTP/1.1 server on 127.0.0.1 that answers each connection on a
    /// thread of its own with `handler`, which writes the whole response.
    pub struct Server {
        pub addr: SocketAddr,
        seen: Arc<Mutex<Vec<Seen>>>,
    }

    impl Server {
        pub fn start(handler: impl Fn(&Seen, &mut TcpStream) + Send + Sync + 'static) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let seen = Arc::new(Mutex::new(Vec::new()));
            let handler: Arc<Handler> = Arc::new(handler);
            let log = seen.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { return };
                    let (handler, log) = (handler.clone(), log.clone());
                    std::thread::spawn(move || {
                        // A TLS handshake gets a 400, as from a real HTTP
                        // server spoken to over https.
                        let mut first = [0];
                        if stream.peek(&mut first).is_ok_and(|n| n == 1) && first[0] == 0x16 {
                            let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
                            return;
                        }
                        let Some(request) = read_request(&mut stream) else {
                            return;
                        };
                        log.lock().unwrap().push(request.clone());
                        handler(&request, &mut stream);
                    });
                }
            });
            Self { addr, seen }
        }

        pub fn url(&self, path: &str) -> Url {
            Url::parse(&format!("http://{}{path}", self.addr)).unwrap()
        }

        pub fn seen(&self) -> Vec<Seen> {
            self.seen.lock().unwrap().clone()
        }
    }

    /// Reads a request's head from `stream`. Requests here have no body.
    pub fn read_request(stream: &mut impl Read) -> Option<Seen> {
        let mut head = Vec::new();
        let mut byte = [0];
        while !head.ends_with(b"\r\n\r\n") {
            if stream.read(&mut byte).ok()? == 0 {
                return None;
            }
            head.push(byte[0]);
        }
        let head = String::from_utf8(head).ok()?;
        let mut lines = head.split("\r\n");
        let mut start = lines.next()?.split(' ');
        let (method, path) = (start.next()?.to_owned(), start.next()?.to_owned());
        let headers = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(n, v)| (n.trim().to_owned(), v.trim().to_owned()))
            .collect();
        Some(Seen {
            method,
            path,
            headers,
        })
    }

    /// Writes a complete response with a `Content-Length`, closing the
    /// connection after it.
    pub fn respond(stream: &mut impl Write, status: &str, headers: &[(&str, &str)], body: &[u8]) {
        let mut out = format!("HTTP/1.1 {status}\r\n");
        for (name, value) in headers {
            out.push_str(&format!("{name}: {value}\r\n"));
        }
        out.push_str(&format!(
            "Content-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        ));
        let _ = stream.write_all(out.as_bytes());
        let _ = stream.write_all(body);
        let _ = stream.flush();
    }
}

fn fetcher() -> Fetcher {
    Fetcher::new(Config::default()).unwrap()
}

fn fetch(fetcher: &Fetcher, url: Url) -> Result<Response, NetError> {
    block_on(fetcher.fetch(url))
}

/// Writes response headers, then `body` a byte every 20 ms until the
/// connection breaks, reporting when it does.
fn trickle_until_closed(stream: &mut TcpStream, closed: &mpsc::Sender<()>) {
    let _ = stream
        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\nConnection: close\r\n\r\nstart");
    for _ in 0..500 {
        std::thread::sleep(Duration::from_millis(20));
        if stream
            .write_all(b"x")
            .and_then(|()| stream.flush())
            .is_err()
        {
            let _ = closed.send(());
            return;
        }
    }
}

#[test]
fn fetches_a_page_with_its_headers() {
    let server = Server::start(|_, stream| {
        respond(
            stream,
            "200 OK",
            &[
                ("Content-Type", "text/html; charset=utf-8"),
                ("X-Test", "yes"),
            ],
            b"<p>hello</p>",
        );
    });
    let url = server.url("/page");
    let response = fetch(&fetcher(), url.clone()).unwrap();
    assert_eq!(response.url, url);
    assert!(response.redirects.is_empty());
    assert_eq!(
        (response.status, response.status_text.as_str()),
        (200, "OK")
    );
    assert!(response.is_success());
    assert_eq!(response.header("X-TEST"), Some("yes"));
    let content_type = response.content_type.unwrap();
    assert!(content_type.is_html());
    assert_eq!(content_type.charset.as_deref(), Some("utf-8"));
    assert_eq!(response.body, b"<p>hello</p>");

    let seen = &server.seen()[0];
    assert_eq!((seen.method.as_str(), seen.path.as_str()), ("GET", "/page"));
    assert_eq!(seen.header("user-agent"), Some("Prism/0.0.1"));
    assert!(seen.header("accept").unwrap().starts_with("text/html,"));
    assert_eq!(seen.header("accept-language"), Some("en-US,en;q=0.9"));
    let encodings = seen.header("accept-encoding").unwrap();
    assert!(
        encodings.contains("gzip") && encodings.contains("br"),
        "{encodings}"
    );
    assert_eq!(seen.header("referer"), None);
}

#[test]
fn sends_accept_by_destination_and_the_referrer() {
    let server = Server::start(|_, stream| respond(stream, "200 OK", &[], b""));
    let referrer = Url::parse("https://example.com/page#top").unwrap();
    let request = Request::new(server.url("/style.css"))
        .destination(Destination::Style)
        .referrer(referrer);
    block_on(fetcher().fetch(request)).unwrap();
    let seen = &server.seen()[0];
    assert_eq!(seen.header("accept"), Some("text/css,*/*;q=0.1"));
    assert_eq!(seen.header("referer"), Some("https://example.com/page"));
}

#[test]
fn error_statuses_are_responses() {
    let server = Server::start(|seen, stream| match seen.path.as_str() {
        "/missing" => respond(stream, "404 Not Found", &[], b"no such page"),
        "/broken" => respond(stream, "500 Internal Server Error", &[], b"oops"),
        _ => respond(stream, "204 No Content", &[], b""),
    });
    let fetcher = fetcher();
    let missing = fetch(&fetcher, server.url("/missing")).unwrap();
    assert_eq!(
        (missing.status, missing.status_text.as_str()),
        (404, "Not Found")
    );
    assert!(!missing.is_success());
    assert_eq!(missing.body, b"no such page");
    assert_eq!(fetch(&fetcher, server.url("/broken")).unwrap().status, 500);
    let empty = fetch(&fetcher, server.url("/empty")).unwrap();
    assert_eq!(empty.status, 204);
    assert!(empty.body.is_empty());
    assert_eq!(empty.content_type, None);
}

#[test]
fn reads_chunked_bodies() {
    let server = Server::start(|_, stream| {
        let _ = stream.write_all(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n\
              5\r\nhello\r\n1\r\n \r\n5\r\nworld\r\n0\r\n\r\n",
        );
    });
    let response = fetch(&fetcher(), server.url("/")).unwrap();
    assert_eq!(response.body, b"hello world");
}

#[test]
fn decompresses_gzip_and_brotli() {
    let text = "compressed ".repeat(100);
    let gzip = {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(text.as_bytes()).unwrap();
        encoder.finish().unwrap()
    };
    let br = {
        let mut out = Vec::new();
        let mut writer = brotli::CompressorWriter::new(&mut out, 4096, 5, 22);
        writer.write_all(text.as_bytes()).unwrap();
        drop(writer);
        out
    };
    let server = Server::start(move |seen, stream| {
        let (encoding, body) = if seen.path == "/gzip" {
            ("gzip", &gzip)
        } else {
            ("br", &br)
        };
        respond(stream, "200 OK", &[("Content-Encoding", encoding)], body);
    });
    let fetcher = fetcher();
    for path in ["/gzip", "/br"] {
        let response = fetch(&fetcher, server.url(path)).unwrap();
        assert_eq!(response.body, text.as_bytes(), "{path}");
    }
}

#[test]
fn follows_redirect_chains() {
    let server = Server::start(|seen, stream| {
        let to = |stream: &mut TcpStream, status: &str, location: &str| {
            respond(stream, status, &[("Location", location)], b"");
        };
        match seen.path.as_str() {
            "/a" => {
                let absolute = format!("http://{}/dir/b", seen.header("host").unwrap());
                to(stream, "301 Moved Permanently", &absolute);
            }
            "/dir/b" => to(stream, "302 Found", "c"),
            "/dir/c" => to(stream, "303 See Other", "/d"),
            "/d" => to(stream, "307 Temporary Redirect", "/e"),
            "/e" => to(stream, "308 Permanent Redirect", "/final"),
            _ => respond(stream, "200 OK", &[], b"arrived"),
        }
    });
    let response = fetch(&fetcher(), server.url("/a#section")).unwrap();
    assert_eq!(response.body, b"arrived");
    // The fragment carries over to a Location without one.
    assert_eq!(response.url, server.url("/final#section"));
    let hops: Vec<_> = response.redirects.iter().map(Url::path).collect();
    assert_eq!(hops, ["/a", "/dir/b", "/dir/c", "/d", "/e"]);
    let seen = server.seen();
    assert!(seen.iter().all(|s| s.method == "GET"));
    assert_eq!(seen.last().unwrap().path, "/final");
}

#[test]
fn a_redirect_without_a_location_is_the_response() {
    let server = Server::start(|_, stream| respond(stream, "302 Found", &[], b"stay"));
    let response = fetch(&fetcher(), server.url("/")).unwrap();
    assert_eq!(
        (response.status, response.body.as_slice()),
        (302, &b"stay"[..])
    );
}

#[test]
fn stops_redirect_loops_and_long_chains() {
    let server = Server::start(|seen, stream| {
        let location = match seen.path.as_str() {
            "/x" => "/y".to_owned(),
            "/y" => "/x".to_owned(),
            "/ftp" => "ftp://example.com/file".to_owned(),
            "/bad" => "http://[not-a-host/".to_owned(),
            path => {
                let n: u32 = path.trim_start_matches("/n/").parse().unwrap();
                format!("/n/{}", n + 1)
            }
        };
        respond(stream, "302 Found", &[("Location", &location)], b"");
    });
    let fetcher = fetcher();
    assert_eq!(
        fetch(&fetcher, server.url("/x")),
        Err(NetError::RedirectLoop)
    );
    assert_eq!(
        fetch(&fetcher, server.url("/ftp")),
        Err(NetError::UnsupportedScheme("ftp".to_owned()))
    );
    assert!(matches!(
        fetch(&fetcher, server.url("/bad")),
        Err(NetError::InvalidRedirect(_))
    ));
    let before = server.seen().len();
    assert_eq!(
        fetch(&fetcher, server.url("/n/0")),
        Err(NetError::TooManyRedirects)
    );
    // The first request and twenty redirects.
    assert_eq!(server.seen().len() - before, 21);
}

#[test]
fn cancelling_stops_a_fetch_mid_body() {
    let (closed_tx, closed) = mpsc::channel();
    let closed_tx = Mutex::new(closed_tx);
    let server = Server::start(move |_, stream| {
        let tx = closed_tx.lock().unwrap().clone();
        trickle_until_closed(stream, &tx);
    });
    let fetcher = fetcher();
    let fetch = fetcher.fetch(server.url("/slow"));
    let mut progress = fetch.progress();
    while progress.received() == 0 {
        assert!(block_on(progress.changed()));
    }
    let started = Instant::now();
    fetch.canceller().cancel();
    assert_eq!(block_on(fetch), Err(NetError::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(1));
    closed
        .recv_timeout(Duration::from_secs(5))
        .expect("the connection was closed");
    assert!(progress.is_finished());
}

#[test]
fn dropping_a_fetch_cancels_it() {
    let (closed_tx, closed) = mpsc::channel();
    let closed_tx = Mutex::new(closed_tx);
    let server = Server::start(move |_, stream| {
        let tx = closed_tx.lock().unwrap().clone();
        trickle_until_closed(stream, &tx);
    });
    let fetcher = fetcher();
    let fetch = fetcher.fetch(server.url("/slow"));
    let mut progress = fetch.progress();
    while progress.received() == 0 {
        assert!(block_on(progress.changed()));
    }
    drop(fetch);
    closed
        .recv_timeout(Duration::from_secs(5))
        .expect("the connection was closed");
}

#[test]
fn dropping_the_fetcher_cancels_its_fetches() {
    let server = Server::start(|_, stream| {
        let (tx, _rx) = mpsc::channel();
        trickle_until_closed(stream, &tx);
    });
    let fetcher = fetcher();
    let fetch = fetcher.fetch(server.url("/slow"));
    let mut progress = fetch.progress();
    while progress.received() == 0 {
        assert!(block_on(progress.changed()));
    }
    drop(fetcher);
    assert_eq!(block_on(fetch), Err(NetError::Cancelled));
}

#[test]
fn times_out_when_the_server_stalls() {
    let server = Server::start(|seen, stream| {
        if seen.path == "/body" {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\npartial");
        }
        // Headers, or the rest of the body, never come.
        std::thread::sleep(Duration::from_secs(3));
    });
    let fetcher = Fetcher::new(Config {
        read_timeout: Duration::from_millis(300),
        ..Config::default()
    })
    .unwrap();
    for path in ["/headers", "/body"] {
        let started = Instant::now();
        assert_eq!(
            fetch(&fetcher, server.url(path)),
            Err(NetError::Timeout),
            "{path}"
        );
        assert!(started.elapsed() < Duration::from_secs(2), "{path}");
    }
}

#[test]
fn refuses_bodies_over_the_limit() {
    let server = Server::start(|seen, stream| {
        let body = vec![b'x'; 5000];
        if seen.path == "/declared" {
            respond(stream, "200 OK", &[], &body);
        } else {
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
            );
            for piece in body.chunks(1000) {
                let _ = stream.write_all(format!("{:x}\r\n", piece.len()).as_bytes());
                let _ = stream.write_all(piece);
                let _ = stream.write_all(b"\r\n");
            }
            let _ = stream.write_all(b"0\r\n\r\n");
        }
    });
    let fetcher = Fetcher::new(Config {
        max_body: 1000,
        ..Config::default()
    })
    .unwrap();
    for path in ["/declared", "/chunked"] {
        assert_eq!(
            fetch(&fetcher, server.url(path)),
            Err(NetError::BodyTooLarge),
            "{path}"
        );
    }
}

#[test]
fn reports_progress_until_finished() {
    let server = Server::start(|_, stream| {
        let _ = stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 50000\r\nConnection: close\r\n\r\n");
        for _ in 0..5 {
            let _ = stream.write_all(&[b'x'; 10000]);
            let _ = stream.flush();
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    let fetcher = fetcher();
    let fetch = fetcher.fetch(server.url("/"));
    let mut progress = fetch.progress();
    let mut seen = Vec::new();
    while block_on(progress.changed()) {
        seen.push(progress.received());
    }
    assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
    assert_eq!(progress.received(), 50000);
    assert_eq!(progress.expected(), Some(50000));
    assert_eq!(progress.fraction(), Some(1.0));
    assert!(progress.is_finished());
    assert_eq!(block_on(fetch).unwrap().body.len(), 50000);
}

#[test]
fn connection_and_dns_failures() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    // Nothing listens there now.
    let refused = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
    let fetcher = fetcher();
    assert!(
        matches!(fetch(&fetcher, refused.clone()), Err(NetError::Connect(_))),
        "{:?}",
        fetch(&fetcher, refused)
    );
    let unknown = Url::parse("http://no-such-host.invalid/").unwrap();
    let result = fetch(&fetcher, unknown);
    assert!(matches!(result, Err(NetError::Dns(_))), "{result:?}");
}

#[test]
fn rejects_other_schemes() {
    let fetcher = fetcher();
    for (url, scheme) in [("prism://welcome", "prism"), ("ftp://example.com/", "ftp")] {
        assert_eq!(
            fetch(&fetcher, Url::parse(url).unwrap()),
            Err(NetError::UnsupportedScheme(scheme.to_owned()))
        );
    }
}

#[test]
fn reads_files() {
    let dir = std::env::temp_dir().join(format!("prism-net-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("my page.html");
    std::fs::write(&path, "<p>local</p>").unwrap();
    let fetcher = fetcher();

    let url = Url::from_file_path(&path).unwrap();
    let response = fetch(&fetcher, url.clone()).unwrap();
    assert_eq!((response.url, response.status), (url, 200));
    assert!(response.content_type.unwrap().is_html());
    assert_eq!(response.body, b"<p>local</p>");

    let missing = Url::from_file_path(dir.join("missing.html")).unwrap();
    assert_eq!(fetch(&fetcher, missing), Err(NetError::NotFound));
    let folder = Url::from_directory_path(&dir).unwrap();
    assert!(matches!(fetch(&fetcher, folder), Err(NetError::Io(_))));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn decodes_data_urls() {
    let fetcher = fetcher();
    let data = |s: &str| fetch(&fetcher, Url::parse(s).unwrap());

    let text = data("data:text/plain;charset=Shift_JIS,hello%20world").unwrap();
    assert_eq!(text.body, b"hello world");
    let content_type = text.content_type.unwrap();
    assert_eq!(content_type.essence, "text/plain");
    assert_eq!(content_type.charset.as_deref(), Some("Shift_JIS"));

    let html = data("data:text/html;base64,PHA+aGk8L3A+").unwrap();
    assert_eq!(html.body, b"<p>hi</p>");
    // Without a type, data: URLs are US-ASCII text.
    assert_eq!(
        data("data:,x").unwrap().content_type.unwrap().essence,
        "text/plain"
    );
    assert!(matches!(
        data("data:;base64,%%%"),
        Err(NetError::BadDataUrl(_))
    ));
}

#[test]
fn runs_blocking_work_off_the_calling_thread() {
    let fetcher = fetcher();
    let caller = std::thread::current().id();
    let other = block_on(fetcher.run_blocking(move || std::thread::current().id() != caller));
    assert_eq!(other, Ok(true));
    let panicked = block_on(fetcher.run_blocking(|| -> u32 { panic!("bad page") }));
    assert_eq!(panicked, Err(NetError::Internal("bad page".to_owned())));
}

mod tls {
    use std::sync::Arc;

    use rcgen::{
        BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
        KeyUsagePurpose, date_time_ymd,
    };
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};

    use super::*;

    /// The civil date `days` days after 1970-01-01.
    fn ymd(days: i64) -> (i32, u8, u8) {
        // Howard Hinnant's `civil_from_days`.
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
        let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
        (year, month, day)
    }

    fn validity(params: &mut CertificateParams) {
        let today = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64
            / 86_400;
        let (y, m, d) = ymd(today - 1);
        params.not_before = date_time_ymd(y, m, d);
        let (y, m, d) = ymd(today + 30);
        params.not_after = date_time_ymd(y, m, d);
    }

    /// A certificate authority's DER, and a server on 127.0.0.1 with a
    /// certificate for `localhost` it signed.
    fn start_server() -> (Vec<u8>, SocketAddr) {
        start_server_answering("200 OK", &[])
    }

    /// As [`start_server`], answering every request with `status` and
    /// `headers`.
    pub(super) fn start_server_answering(
        status: &'static str,
        headers: &'static [(&'static str, &'static str)],
    ) -> (Vec<u8>, SocketAddr) {
        let ca_key = KeyPair::generate().unwrap();
        let mut ca_params = CertificateParams::new(Vec::<String>::new()).unwrap();
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        ca_params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        validity(&mut ca_params);
        let ca = ca_params.self_signed(&ca_key).unwrap();
        let issuer = Issuer::new(ca_params, ca_key);

        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(vec!["localhost".to_owned()]).unwrap();
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        validity(&mut params);
        let cert = params.signed_by(&key, &issuer).unwrap();

        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![cert.der().clone()],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
            )
            .unwrap();
        let config = Arc::new(config);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let config = config.clone();
                std::thread::spawn(move || {
                    let connection = rustls::ServerConnection::new(config).unwrap();
                    let mut tls = rustls::StreamOwned::new(connection, stream);
                    if support::read_request(&mut tls).is_some() {
                        respond(&mut tls, status, headers, b"secure");
                    }
                    tls.conn.send_close_notify();
                    let _ = tls.flush();
                });
            }
        });
        (ca.der().to_vec(), addr)
    }

    /// A TLS server whose certificate isn't trusted, for a fallback whose
    /// http attempt fails too.
    pub(super) fn start_server_for_fallback() -> (Vec<u8>, SocketAddr) {
        start_server()
    }

    #[test]
    fn trusts_only_known_certificate_authorities() {
        let (ca, addr) = start_server();
        let url = Url::parse(&format!("https://localhost:{}/", addr.port())).unwrap();

        let untrusting = fetcher();
        let result = fetch(&untrusting, url.clone());
        assert!(matches!(result, Err(NetError::Tls(_))), "{result:?}");

        let trusting = Fetcher::new(Config {
            extra_root_certs: vec![ca],
            ..Config::default()
        })
        .unwrap();
        assert_eq!(fetch(&trusting, url).unwrap().body, b"secure");
    }
}

/// Against real sites: `cargo test -p prism-net -- --ignored`.
mod network {
    use super::*;

    #[test]
    #[ignore = "uses the network"]
    fn fetches_real_sites() {
        let fetcher = fetcher();
        let response = fetch(&fetcher, Url::parse("https://example.com/").unwrap()).unwrap();
        assert_eq!(response.status, 200);
        assert!(response.content_type.unwrap().is_html());

        let plain = fetch(&fetcher, Url::parse("http://info.cern.ch/").unwrap()).unwrap();
        assert_eq!(plain.status, 200);
    }

    #[test]
    #[ignore = "uses the network"]
    fn rejects_bad_certificates() {
        let fetcher = fetcher();
        for url in [
            "https://expired.badssl.com/",
            "https://self-signed.badssl.com/",
        ] {
            let result = fetch(&fetcher, Url::parse(url).unwrap());
            assert!(matches!(result, Err(NetError::Tls(_))), "{url}: {result:?}");
        }
    }

    #[test]
    #[ignore = "uses the network"]
    fn follows_real_redirects() {
        let url = Url::parse("https://httpbin.org/redirect/3").unwrap();
        let response = fetch(&fetcher(), url).unwrap();
        assert_eq!(response.redirects.len(), 3);
        assert_eq!(response.url.path(), "/get");
    }
}

/// Trying `http` when a typed address's guessed `https` can't be reached.
mod http_fallback {
    use super::*;

    /// `url` with its scheme swapped to `https`.
    fn https(url: &Url) -> Url {
        let mut url = url.clone();
        url.set_scheme("https").unwrap();
        url
    }

    #[test]
    fn falls_back_when_the_handshake_fails() {
        // A plain HTTP server can't complete a TLS handshake.
        let server = Server::start(|_, stream| respond(stream, "200 OK", &[], b"plain"));
        let http = server.url("/page");
        let fetcher = fetcher();

        let request = Request::new(https(&http)).http_fallback(true);
        let response = block_on(fetcher.fetch(request)).unwrap();
        assert_eq!(response.url, http);
        assert_eq!(response.body, b"plain");
        assert!(response.redirects.is_empty());

        // Only when asked.
        let result = block_on(fetcher.fetch(https(&http)));
        assert!(matches!(result, Err(NetError::Tls(_))), "{result:?}");
    }

    #[test]
    fn falls_back_when_https_is_refused() {
        // Something listens on the port over http, so https and http share
        // it: here, as with a site that only serves http on port 80.
        let server = Server::start(|_, stream| respond(stream, "200 OK", &[], b"plain"));
        let request = Request::new(https(&server.url("/"))).http_fallback(true);
        assert_eq!(block_on(fetcher().fetch(request)).unwrap().body, b"plain");

        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let nowhere = Url::parse(&format!("https://127.0.0.1:{port}/")).unwrap();
        // Both fail: the https error is the one reported.
        let result = block_on(fetcher().fetch(Request::new(nowhere).http_fallback(true)));
        assert_eq!(
            result,
            Err(NetError::Connect(
                "the server refused the connection".to_owned()
            ))
        );
    }

    #[test]
    fn reports_the_https_error_when_http_fails_too() {
        let (_, addr) = tls::start_server_for_fallback();
        let url = Url::parse(&format!("https://localhost:{}/", addr.port())).unwrap();
        let result = block_on(fetcher().fetch(Request::new(url).http_fallback(true)));
        assert_eq!(
            result,
            Err(NetError::Tls(
                "the certificate isn't from a trusted authority".to_owned()
            ))
        );
    }

    #[test]
    fn error_statuses_and_redirect_targets_dont_fall_back() {
        let (ca, missing) = tls::start_server_answering("404 Not Found", &[]);
        let fetcher = Fetcher::new(Config {
            extra_root_certs: vec![ca],
            ..Config::default()
        })
        .unwrap();
        let url = Url::parse(&format!("https://localhost:{}/", missing.port())).unwrap();
        let response = block_on(fetcher.fetch(Request::new(url.clone()).http_fallback(true)));
        let response = response.unwrap();
        assert_eq!((response.status, response.url), (404, url));

        // A trusted https page redirecting to an https address that can't
        // handshake: the redirect target isn't retried over http.
        let plain = Server::start(|_, stream| respond(stream, "200 OK", &[], b"plain"));
        let target = https(&plain.url("/target"));
        let location: &'static str = Box::leak(target.to_string().into_boxed_str());
        let headers: &'static [(&'static str, &'static str)] =
            Box::leak(vec![("Location", location)].into_boxed_slice());
        let (ca, redirecting) = tls::start_server_answering("302 Found", headers);
        let fetcher = Fetcher::new(Config {
            extra_root_certs: vec![ca],
            ..Config::default()
        })
        .unwrap();
        let url = Url::parse(&format!("https://localhost:{}/", redirecting.port())).unwrap();
        let result = block_on(fetcher.fetch(Request::new(url).http_fallback(true)));
        assert!(matches!(result, Err(NetError::Tls(_))), "{result:?}");
        assert!(
            plain.seen().is_empty(),
            "the target wasn't fetched over http"
        );
    }
}
