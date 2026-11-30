//! The shell driven like a window: typing, clicking and shortcuts, with
//! pages loaded from temporary files and from a server on 127.0.0.1.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::LazyLock;
use std::time::Duration;

use fernui::{CursorIcon, Key, Modifiers, Node, Role, Snapshot};
use prism_net::{Config, Fetcher, Url};

use super::*;
use crate::address::{Typed, WELCOME, welcome};
use crate::browser::Browser;

/// Points in the 1280 × 800 window, in logical coordinates.
const ADDRESS: (f64, f64) = (600.0, 26.0);
const BACK: (f64, f64) = (127.0, 26.0);
/// The reload button, or stop while loading.
const RELOAD: (f64, f64) = (191.0, 26.0);
/// The second sidebar row: a second tab, or New Tab after one tab.
const SECOND_ROW: (f64, f64) = (70.0, 102.0);
const SECOND_CLOSE: (f64, f64) = (215.0, 102.0);

/// Long enough for any local load.
const SETTLE: Duration = Duration::from_secs(10);

/// One fetcher for every test, as the app has one for every window.
fn fetcher() -> Fetcher {
    static FETCHER: LazyLock<Fetcher> = LazyLock::new(|| Fetcher::new(Config::default()).unwrap());
    FETCHER.clone()
}

fn navigator(url: Url) -> Navigator {
    Navigator::new(fetcher(), url)
}

fn command() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers {
            meta: true,
            ..Modifiers::default()
        }
    } else {
        Modifiers {
            control: true,
            ..Modifiers::default()
        }
    }
}

fn window(navigator: Navigator) -> Snapshot {
    Snapshot::new(shell(navigator, Lights::Fake), 1280.0, 800.0, 1.0)
}

fn key(window: &mut Snapshot, key: &str) {
    window.key(Key::Character(key.to_owned()), command());
}

/// Types `address` over the address field's contents and presses Enter.
fn go(window: &mut Snapshot, address: &str) {
    window.click(ADDRESS.0, ADDRESS.1);
    key(window, "a");
    window.type_text(&format!("{address}\n"));
}

fn settle(window: &mut Snapshot) {
    window.settle(SETTLE).expect("loading finished");
}

fn address_field(window: &Snapshot) -> Node {
    window
        .tree()
        .find(&|n| n.role == Role::TextInput)
        .expect("an address field")
        .clone()
}

fn address(window: &Snapshot) -> String {
    address_field(window).value.unwrap_or_default()
}

fn has_label(window: &Snapshot, label: &str) -> bool {
    window
        .tree()
        .find(&|n| n.label.as_deref() == Some(label))
        .is_some()
}

fn progress_indicators(window: &Snapshot) -> usize {
    let mut count = 0;
    let mut stack = vec![window.tree().clone()];
    while let Some(node) = stack.pop() {
        if node.role == Role::ProgressIndicator {
            count += 1;
        }
        stack.extend(node.children);
    }
    count
}

fn selected(navigator: Navigator, f: impl FnOnce(&crate::browser::Tab) -> String) -> String {
    navigator.browser.with(|b| f(b.selected_tab()))
}

/// A page in a fresh temporary folder, removed when it's dropped.
struct TempPage {
    dir: PathBuf,
    path: PathBuf,
}

impl TempPage {
    fn new(name: &str, html: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("prism-shell-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{name}.html"));
        std::fs::write(&path, html).unwrap();
        Self { dir, path }
    }

    fn url(&self) -> Url {
        Url::from_file_path(&self.path).unwrap()
    }
}

impl Drop for TempPage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A server on 127.0.0.1 answering each request with `handler(path)`,
/// which writes the whole response.
fn serve(handler: impl Fn(&str, &mut TcpStream) + Send + Sync + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let handler = std::sync::Arc::new(handler);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let handler = handler.clone();
            std::thread::spawn(move || {
                let mut head = Vec::new();
                let mut byte = [0];
                while !head.ends_with(b"\r\n\r\n") {
                    if stream.read(&mut byte).unwrap_or(0) == 0 {
                        return;
                    }
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let path = head.split(' ').nth(1).unwrap_or("/").to_owned();
                handler(&path, &mut stream);
            });
        }
    });
    addr
}

fn respond(stream: &mut TcpStream, status: &str, headers: &str, body: &str) {
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

#[test]
fn typing_an_address_and_going_back() {
    let page = TempPage::new("test page", "<title>Test Page</title><p>Hello");
    let navigator = navigator(welcome());
    let mut window = window(navigator);
    go(&mut window, &page.path.display().to_string());
    settle(&mut window);
    navigator.browser.with(|b| {
        let tab = b.selected_tab();
        assert_eq!(*tab.url(), page.url());
        assert_eq!(tab.title(), "Test Page");
        assert!(tab.can_go_back());
    });
    assert_eq!(address(&window), page.url().to_string());

    window.click(BACK.0, BACK.1);
    assert_eq!(selected(navigator, |t| t.url().to_string()), WELCOME);
    assert_eq!(address(&window), WELCOME);
}

#[test]
fn loads_pages_over_http_and_shows_where_redirects_end() {
    let addr = serve(|path, stream| match path {
        "/old" => respond(stream, "301 Moved Permanently", "Location: /new\r\n", ""),
        "/new" => respond(
            stream,
            "200 OK",
            "Content-Type: text/html; charset=utf-8\r\n",
            "<title>Moved Here</title><p>Hello over HTTP",
        ),
        _ => respond(stream, "404 Not Found", "", "<title>Nope</title>"),
    });
    let navigator = navigator(welcome());
    let mut window = window(navigator);
    // An IP address without a scheme is fetched over http.
    go(&mut window, &format!("{addr}/old"));
    settle(&mut window);
    let final_url = format!("http://{addr}/new");
    assert_eq!(selected(navigator, |t| t.url().to_string()), final_url);
    assert_eq!(selected(navigator, |t| t.title()), "Moved Here");
    assert_eq!(address(&window), final_url);

    // A 404's page is shown like any other.
    go(&mut window, &format!("http://{addr}/missing"));
    settle(&mut window);
    assert_eq!(selected(navigator, |t| t.title()), "Nope");
    assert!(!navigator.browser.with(|b| b.selected_tab().page().failed));
}

#[test]
fn failed_loads_show_an_error_page_at_the_address() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let navigator = navigator(welcome());
    let mut window = window(navigator);
    let url = format!("http://127.0.0.1:{port}/");
    go(&mut window, &url);
    settle(&mut window);
    navigator.browser.with(|b| {
        let tab = b.selected_tab();
        assert!(tab.page().failed);
        assert_eq!(tab.url().as_str(), url);
        assert!(tab.can_go_back());
    });
    assert_eq!(address(&window), url);
}

#[test]
fn a_loading_page_shows_progress_and_can_be_stopped() {
    let addr = serve(|_, stream| {
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100000\r\n\r\n<p>");
        // The rest never comes.
        std::thread::sleep(Duration::from_secs(5));
    });
    let navigator = navigator(welcome());
    let mut window = window(navigator);
    assert_eq!(progress_indicators(&window), 0);
    assert!(has_label(&window, "Reload"));

    let url = format!("http://{addr}/slow");
    go(&mut window, &url);
    window.frame();
    assert!(navigator.browser.with(|b| b.selected_tab().is_loading()));
    assert_eq!(address(&window), url, "the address shows where it's going");
    // The line in the address field and the tab's spinner.
    assert_eq!(progress_indicators(&window), 2);
    assert!(has_label(&window, "Stop") && !has_label(&window, "Reload"));
    assert_eq!(
        selected(navigator, |t| t.title()),
        "Welcome to Prism",
        "the old page stays until the new one arrives"
    );

    window.click(RELOAD.0, RELOAD.1);
    settle(&mut window);
    navigator.browser.with(|b| {
        let tab = b.selected_tab();
        assert!(!tab.is_loading());
        assert_eq!(*tab.url(), welcome());
        assert!(!tab.can_go_back());
    });
    assert_eq!(address(&window), WELCOME);
    assert_eq!(progress_indicators(&window), 0);
    assert!(has_label(&window, "Reload"));
}

#[test]
fn command_period_stops_loading() {
    let addr = serve(|_, _| std::thread::sleep(Duration::from_secs(5)));
    let navigator = navigator(welcome());
    let mut window = window(navigator);
    go(&mut window, &format!("http://{addr}/"));
    window.frame();
    assert!(navigator.browser.with(|b| b.selected_tab().is_loading()));
    key(&mut window, ".");
    settle(&mut window);
    assert!(!navigator.browser.with(|b| b.selected_tab().is_loading()));
}

#[test]
fn escape_reverts_to_the_current_address() {
    let navigator = navigator(welcome());
    let mut window = window(navigator);
    window.click(ADDRESS.0, ADDRESS.1);
    key(&mut window, "a");
    window.type_text("somewhere else");
    assert_eq!(address(&window), "somewhere else");

    window.key(Key::Escape, Modifiers::default());
    assert_eq!(address(&window), WELCOME);
    assert!(address_field(&window).focused, "the field keeps focus");
    // The reverted address is selected, so typing replaces it.
    window.type_text("x");
    assert_eq!(address(&window), "x");
    navigator.browser.with(|b| {
        assert_eq!(*b.selected_tab().url(), welcome());
        assert!(!b.selected_tab().can_go_back());
    });
}

#[test]
fn escape_clears_an_address_that_could_not_be_opened() {
    let navigator = navigator(welcome());
    let mut window = window(navigator);
    go(&mut window, "ftp://example.com");
    assert_eq!(address(&window), "ftp://example.com");
    let error_shown = |window: &Snapshot| {
        window
            .tree()
            .find(&|n| {
                n.role == Role::Text && n.label.as_deref().is_some_and(|l| l.contains("ftp"))
            })
            .is_some()
    };
    assert!(error_shown(&window), "the error is shown");

    window.key(Key::Escape, Modifiers::default());
    assert_eq!(address(&window), WELCOME);
    assert!(!error_shown(&window), "Escape clears the error");
}

#[test]
fn long_addresses_stay_on_one_line() {
    let navigator = navigator(welcome());
    let mut window = window(navigator);
    window.click(ADDRESS.0, ADDRESS.1);
    let one_line = address_field(&window).bounds.height();
    let long = format!("file:///{}", "a-very-long-folder-name/".repeat(20));
    key(&mut window, "a");
    window.type_text(&long);
    assert_eq!(address(&window), long);
    assert_eq!(address_field(&window).bounds.height(), one_line);
}

#[test]
fn command_l_focuses_the_address_and_selects_it() {
    let navigator = navigator(welcome());
    let mut window = window(navigator);
    assert!(!address_field(&window).focused);

    key(&mut window, "l");
    assert!(address_field(&window).focused);
    // Typing replaces the selected address.
    window.type_text("x");
    assert_eq!(address(&window), "x");

    // Again with the caret already in the field.
    window.type_text("yz");
    key(&mut window, "l");
    window.type_text("w");
    assert_eq!(address(&window), "w");
}

#[test]
fn command_t_opens_a_tab_with_its_address_focused() {
    let page = TempPage::new("first", "<title>First</title>");
    let navigator = navigator(page.url());
    let mut window = window(navigator);
    settle(&mut window);
    assert!(!address_field(&window).focused);

    key(&mut window, "t");
    navigator.browser.with(|b| assert_eq!(b.tabs().len(), 2));
    let field = address_field(&window);
    assert!(field.focused);
    assert_eq!(field.value.as_deref(), Some(WELCOME));
    window.type_text("x");
    assert_eq!(address(&window), "x");

    // Going back to the first tab shows its own address, unedited.
    window.click(70.0, 70.0);
    assert_eq!(
        selected(navigator, |t| t.url().to_string()),
        page.url().as_str()
    );
    assert_eq!(address(&window), page.url().to_string());
}

#[test]
fn window_title_follows_the_selected_tab() {
    let titled = TempPage::new("titled", "<title>Titled</title>");
    let untitled = TempPage::new("untitled", "<p>No title");
    let navigator = navigator(welcome());
    let mut window = window(navigator);
    let title = || navigator.browser.with(|b| b.selected_tab().window_title());

    let welcome_title = title();
    assert_ne!(welcome_title, "Prism", "the welcome page has a title");
    let first = navigator.browser.with(Browser::selected);
    navigator.navigate(titled.url());
    settle(&mut window);
    assert_eq!(title(), "Titled");
    navigator.navigate(untitled.url());
    settle(&mut window);
    assert_eq!(title(), "Prism");
    navigator.back();
    settle(&mut window);
    assert_eq!(title(), "Titled");

    navigator.open_tab(welcome());
    assert_eq!(title(), welcome_title);
    navigator.browser.update(|b| b.select(first));
    assert_eq!(title(), "Titled");
}

#[test]
fn opening_and_closing_tabs() {
    let navigator = navigator(welcome());
    let mut window = window(navigator);
    window.click(SECOND_ROW.0, SECOND_ROW.1);
    navigator.browser.with(|b| {
        assert_eq!(b.tabs().len(), 2);
        assert_eq!(b.selected(), b.tabs()[1].id);
    });

    window.click(SECOND_CLOSE.0, SECOND_CLOSE.1);
    navigator.browser.with(|b| assert_eq!(b.tabs().len(), 1));

    key(&mut window, "t");
    navigator.browser.with(|b| assert_eq!(b.tabs().len(), 2));
    key(&mut window, "w");
    navigator.browser.with(|b| assert_eq!(b.tabs().len(), 1));
}

/// Renders the window in both appearances to
/// `target/snapshots/shell/<name>-<appearance>.png`, after `setup`.
fn save_snapshots(name: &str, window_active: bool, setup: impl Fn(&mut Snapshot)) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/snapshots/shell");
    std::fs::create_dir_all(&dir).unwrap();
    for (appearance, suffix) in [(Appearance::Light, "light"), (Appearance::Dark, "dark")] {
        let navigator = navigator(welcome());
        let mut window = Snapshot::new(shell(navigator, Lights::Fake), 1280.0, 800.0, 2.0)
            .appearance(appearance)
            .window_active(window_active);
        setup(&mut window);
        window
            .save_png(dir.join(format!("{name}-{suffix}.png")))
            .unwrap();
    }
}

#[test]
fn snapshots_of_the_address_field() {
    save_snapshots("unfocused", true, |_| {});
    save_snapshots("focused-selected", true, |window| key(window, "l"));
    save_snapshots("focused-selected-inactive", false, |window| {
        key(window, "l")
    });
    save_snapshots("focused-long", true, |window| {
        key(window, "l");
        window.type_text(&format!(
            "file:///{}page.html",
            "a-very-long-folder-name/".repeat(8)
        ));
    });
    save_snapshots("unfocused-long", true, |window| {
        key(window, "l");
        window.type_text(&format!(
            "file:///{}page.html",
            "a-very-long-folder-name/".repeat(8)
        ));
        window.click(700.0, 400.0);
    });
}

#[test]
fn snapshots_of_a_page_loading() {
    // Half the body, then nothing: the line shows 50%.
    let known = serve(|_, stream| {
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2000\r\n\r\n");
        let _ = stream.write_all(&[b' '; 1000]);
        std::thread::sleep(Duration::from_secs(5));
    });
    let unknown = serve(|_, _| std::thread::sleep(Duration::from_secs(5)));
    let wait_for_half = |window: &mut Snapshot| {
        for _ in 0..200 {
            window.frame();
            let half = window
                .tree()
                .find(&|n| n.role == Role::ProgressIndicator && n.value.is_some())
                .is_some();
            if half {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the progress never arrived");
    };
    save_snapshots("loading-half", true, |window| {
        go(window, &format!("http://{known}/half"));
        window.click(700.0, 400.0);
        wait_for_half(window);
    });
    save_snapshots("loading-unknown", true, |window| {
        go(window, &format!("http://{unknown}/"));
        window.click(700.0, 400.0);
        window.frame();
    });
}

/// How many pixels in the row through the address field's top edge
/// are the focus ring's blue, at 2× scale.
fn ring_pixels(window: &mut Snapshot) -> usize {
    let png = window.render_png().expect("render failed");
    let mut reader = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    // The 32-point field is centred in the toolbar, so its top edge
    // is at 10 points; the ring is its outermost 2.
    let top = (TOOLBAR_HEIGHT - 32.0) / 2.0 + 1.0;
    let row = (top * 2.0) as usize * info.width as usize * 4;
    pixels[row..row + info.width as usize * 4]
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[2] > p[0].saturating_add(60))
        .count()
}

#[test]
fn focus_ring_shows_only_while_focused_in_the_active_window() {
    for appearance in [Appearance::Light, Appearance::Dark] {
        let snapshot = |active: bool| {
            Snapshot::new(
                shell(navigator(welcome()), Lights::Fake),
                1280.0,
                800.0,
                2.0,
            )
            .appearance(appearance)
            .window_active(active)
        };
        let mut unfocused = snapshot(true);
        assert_eq!(ring_pixels(&mut unfocused), 0, "no ring without focus");

        let mut active = snapshot(true);
        key(&mut active, "l");
        assert!(address_field(&active).focused);
        assert!(ring_pixels(&mut active) > 1000, "a ring while focused");

        let mut inactive = snapshot(false);
        key(&mut inactive, "l");
        assert!(address_field(&inactive).focused);
        assert_eq!(ring_pixels(&mut inactive), 0, "no ring while inactive");
    }
}

#[test]
fn toolbar_starts_at_the_margin_without_traffic_lights() {
    // Snapshots have no window controls, as in full screen.
    let window = Snapshot::new(
        shell(navigator(welcome()), Lights::System),
        1280.0,
        800.0,
        1.0,
    );
    let toggle = window
        .tree()
        .find(&|n| n.label.as_deref() == Some("Toggle sidebar"))
        .expect("a sidebar button")
        .bounds;
    // The button's hover area starts 6 points before its icon.
    assert_eq!(toggle.x0 - 6.0, CARD_INSET);
}

/// A long page, so it can scroll.
fn long_page() -> TempPage {
    let paragraphs = (0..200)
        .map(|i| format!("<p>Paragraph {i}</p>"))
        .collect::<String>();
    TempPage::new("long", &format!("<title>Long</title>{paragraphs}"))
}

/// The page card's pixels, at 1× scale.
fn page_pixels(window: &mut Snapshot) -> Vec<u8> {
    let png = window.render_png().expect("render failed");
    let mut reader = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    let width = info.width as usize * 4;
    // Below the toolbar and right of the sidebar.
    (100..700)
        .flat_map(|y| pixels[y * width + 250 * 4..y * width + 1200 * 4].to_vec())
        .collect()
}

#[test]
fn going_somewhere_moves_focus_from_the_address_to_the_page() {
    let page = TempPage::new("focus", "<title>Focus</title>");
    let navigator = navigator(welcome());
    let mut window = window(navigator);
    go(&mut window, &page.path.display().to_string());
    assert!(!address_field(&window).focused, "Enter leaves the field");
    settle(&mut window);
    assert!(!address_field(&window).focused);

    // An address that can't be opened keeps focus, to be fixed.
    go(&mut window, "ftp://example.com");
    assert!(address_field(&window).focused);
}

#[test]
fn typing_in_the_address_field_leaves_the_page_scrolled_where_it_was() {
    let page = long_page();
    let navigator = navigator(page.url());
    let mut window = window(navigator);
    settle(&mut window);
    let top = page_pixels(&mut window);
    window.scroll(700.0, 400.0, 600.0);
    window.frame();
    let scrolled = page_pixels(&mut window);
    assert!(scrolled != top, "the page scrolled");

    key(&mut window, "l");
    for c in "somewhere".chars() {
        window.type_text(&c.to_string());
        window.frame();
        assert!(
            page_pixels(&mut window) == scrolled,
            "the page moved after {c:?}"
        );
    }
}

/// The address `https://<addr>/page`, as typed without a scheme.
fn guessed_https(addr: &str) -> Typed {
    Typed {
        url: Url::parse(&format!("https://{addr}/page")).unwrap(),
        https_guessed: true,
    }
}

/// A plain HTTP server, which turns away TLS handshakes as real ones do.
fn http_only_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            std::thread::spawn(move || {
                let mut first = [0];
                if stream.peek(&mut first).is_ok_and(|n| n == 1) && first[0] == 0x16 {
                    let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
                    return;
                }
                let mut head = Vec::new();
                let mut byte = [0];
                while !head.ends_with(b"\r\n\r\n") {
                    if stream.read(&mut byte).unwrap_or(0) == 0 {
                        return;
                    }
                    head.push(byte[0]);
                }
                respond(&mut stream, "200 OK", "", "<title>Plain</title>");
            });
        }
    });
    addr
}

#[test]
fn a_typed_host_falls_back_to_http_when_https_fails() {
    let addr = http_only_server();
    let navigator = navigator(welcome());
    let mut window = window(navigator);
    navigator.navigate(guessed_https(&addr));
    settle(&mut window);
    let http = format!("http://{addr}/page");
    navigator.browser.with(|b| {
        let tab = b.selected_tab();
        assert!(!tab.page().failed);
        assert_eq!(tab.title(), "Plain");
        assert_eq!(tab.url().as_str(), http);
    });
    assert_eq!(address(&window), http);
    assert!(has_label(&window, "Not secure"));
    assert!(!has_label(&window, "Secure connection"));

    // Reloading the http page stays on http.
    key(&mut window, "r");
    settle(&mut window);
    assert_eq!(selected(navigator, |t| t.url().to_string()), http);
}

#[test]
fn an_explicit_https_address_doesnt_fall_back() {
    let addr = http_only_server();
    let navigator = navigator(welcome());
    let mut window = window(navigator);
    let https = format!("https://{addr}/page");
    go(&mut window, &https);
    settle(&mut window);
    navigator.browser.with(|b| {
        let tab = b.selected_tab();
        assert!(tab.page().failed);
        assert_eq!(tab.url().as_str(), https);
    });
    assert!(has_label(&window, "Secure connection"));
}

// The page and the pointer.

/// The page's bounds in the window. Its top moves up as it scrolls.
fn page_bounds(window: &Snapshot) -> fernui::Rect {
    window.get_by_role_and_label(Role::Group, "Page").bounds
}

/// The window point over page point `(x, y)`, as the page is scrolled now.
fn on_page(window: &Snapshot, x: f64, y: f64) -> (f64, f64) {
    let bounds = page_bounds(window);
    (bounds.x0 + x, bounds.y0 + y)
}

/// Block-level links and boxes 80px tall, from the top of the page.
const LINKS: &str = "<title>Links</title><style>\
    body { margin: 0; font: 30px sans-serif } \
    a, div { display: block; height: 80px } \
    #box { background: rgb(200, 0, 0) } \
    #box:hover { background: rgb(0, 160, 0) } \
    #far { margin-top: 3000px }\
    </style>\
    <a id=next href='b.html'>Next</a>\
    <a id=js href='javascript:alert(1)'>Script</a>\
    <a id=jump href='#far'>Jump</a>\
    <div id=box></div>\
    <p id=text>Plain text</p>\
    <div id=far>Far away</div>\
    <div style='height: 2000px'></div>";
const NEXT: (f64, f64) = (300.0, 40.0);
const SCRIPT: (f64, f64) = (300.0, 120.0);
const JUMP: (f64, f64) = (300.0, 200.0);
const BOX: (f64, f64) = (300.0, 280.0);

/// The links page, beside the page `b.html` it links to, in a folder
/// named for the test.
fn links_pages(test: &str) -> (TempPage, Url) {
    let page = TempPage::new(&format!("links-{test}"), LINKS);
    let next = page.dir.join("b.html");
    std::fs::write(&next, "<title>B</title><p>Page B").unwrap();
    (page, Url::from_file_path(next).unwrap())
}

fn window_pixels(window: &mut Snapshot) -> Vec<u8> {
    let png = window.render_png().expect("render failed");
    let mut reader = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut pixels).unwrap();
    pixels
}

fn pixels_near(pixels: &[u8], rgb: [u8; 3]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| (0..3).all(|i| p[i].abs_diff(rgb[i]) < 12))
        .count()
}

fn hover_page(window: &mut Snapshot, (x, y): (f64, f64)) {
    let (x, y) = on_page(window, x, y);
    window.hover(x, y);
    window.frame();
}

fn click_page(window: &mut Snapshot, (x, y): (f64, f64), modifiers: Modifiers) {
    let (x, y) = on_page(window, x, y);
    window.click_with(x, y, 1, modifiers);
}

#[test]
fn hovering_restyles_the_page() {
    let (page, _) = links_pages("hovering_restyles_the_page");
    let navigator = navigator(page.url());
    let mut window = window(navigator);
    settle(&mut window);
    let (red, green) = ([200, 0, 0], [0, 160, 0]);
    let before = window_pixels(&mut window);
    assert!(pixels_near(&before, red) > 10_000);
    assert_eq!(pixels_near(&before, green), 0);

    hover_page(&mut window, BOX);
    let hovered = window_pixels(&mut window);
    assert!(pixels_near(&hovered, green) > 10_000, "the box turns green");
    assert_eq!(pixels_near(&hovered, red), 0);

    // Off the box, and out of the window.
    hover_page(&mut window, NEXT);
    assert!(pixels_near(&window_pixels(&mut window), red) > 10_000);
    hover_page(&mut window, BOX);
    window.leave_window();
    window.frame();
    assert!(pixels_near(&window_pixels(&mut window), red) > 10_000);
}

#[test]
fn scrolling_under_a_still_pointer_hovers_once_it_settles() {
    let (page, _) = links_pages("scrolling_under_a_still_pointer");
    let mut window = window(navigator(page.url()));
    settle(&mut window);
    let (red, green) = ([200, 0, 0], [0, 160, 0]);
    // Over the link above the box, then scroll the box up under the
    // pointer.
    hover_page(&mut window, JUMP);
    assert_eq!(window.cursor(), CursorIcon::Pointer);
    let (x, y) = on_page(&window, JUMP.0, JUMP.1);
    window.scroll(x, y, BOX.1 - JUMP.1);
    window.frame();
    let scrolling = window_pixels(&mut window);
    assert!(pixels_near(&scrolling, red) > 10_000, "not hovered yet");
    assert_eq!(pixels_near(&scrolling, green), 0);
    assert_eq!(window.cursor(), CursorIcon::Pointer, "the link's, still");

    // Not until the page has been still for the whole delay...
    let just_short = page_view::HOVER_DELAY - Duration::from_millis(1);
    window.advance(just_short);
    assert!(pixels_near(&window_pixels(&mut window), red) > 10_000);
    // ...and then it's hovered.
    window.advance(Duration::from_millis(1));
    let settled = window_pixels(&mut window);
    assert!(pixels_near(&settled, green) > 10_000, "the box turns green");
    assert_eq!(pixels_near(&settled, red), 0);
    assert_eq!(window.cursor(), CursorIcon::Default);
}

#[test]
fn hovering_a_link_shows_where_it_goes() {
    let (page, next) = links_pages("hovering_a_link_shows_where_it_goes");
    let navigator = navigator(page.url());
    let mut window = window(navigator);
    settle(&mut window);
    assert!(!has_label(&window, next.as_str()));
    hover_page(&mut window, NEXT);
    assert!(has_label(&window, next.as_str()));
    hover_page(&mut window, BOX);
    assert!(!has_label(&window, next.as_str()));
    // Scripts don't run, so script links go nowhere.
    hover_page(&mut window, SCRIPT);
    assert!(
        !window
            .tree()
            .find(&|n| n
                .label
                .as_deref()
                .is_some_and(|l| l.starts_with("javascript")))
            .is_some()
    );
}

#[test]
fn a_link_under_the_status_line_stays_hovered_and_can_be_clicked() {
    // One link covering the whole page, so it's under the status line.
    let page = TempPage::new(
        "link-under-status",
        "<title>Tall</title><style>body { margin: 0 } \
         a { display: block; height: 3000px }</style><a href='b.html'>Tall</a>",
    );
    let next = page.dir.join("b.html");
    std::fs::write(&next, "<title>B</title><p>Page B").unwrap();
    let next = Url::from_file_path(next).unwrap();
    let navigator = navigator(page.url());
    let mut window = window(navigator);
    settle(&mut window);
    hover_page(&mut window, (300.0, 40.0));
    let status = |window: &Snapshot| {
        window
            .tree()
            .find(&|n| n.role == Role::Text && n.label.as_deref() == Some(next.as_str()))
            .map(|n| n.bounds)
    };
    let bubble = status(&window).expect("the status line shows");
    let (x, y) = (bubble.center().x, bubble.center().y);
    window.hover(x, y);
    window.frame();
    assert!(status(&window).is_some(), "the link stays hovered");
    assert_eq!(window.cursor(), CursorIcon::Pointer);
    window.click(x, y);
    settle(&mut window);
    navigator
        .browser
        .with(|b| assert_eq!(*b.selected_tab().url(), next));
}

#[test]
fn clicking_a_link_follows_it() {
    let (page, next) = links_pages("clicking_a_link_follows_it");
    let navigator = navigator(page.url());
    let mut window = window(navigator);
    settle(&mut window);
    click_page(&mut window, NEXT, Modifiers::default());
    settle(&mut window);
    navigator.browser.with(|b| {
        assert_eq!(b.tabs().len(), 1);
        let tab = b.selected_tab();
        assert_eq!(*tab.url(), next);
        assert_eq!(tab.title(), "B");
        assert!(tab.can_go_back());
    });
    assert_eq!(address(&window), next.to_string());
}

#[test]
fn command_clicking_a_link_opens_it_in_a_background_tab() {
    let (page, next) = links_pages("command_clicking_a_link_opens_it_in_a_background_tab");
    let navigator = navigator(page.url());
    let mut window = window(navigator);
    settle(&mut window);
    click_page(&mut window, NEXT, command());
    settle(&mut window);
    navigator.browser.with(|b| {
        assert_eq!(b.tabs().len(), 2);
        assert_eq!(
            *b.selected_tab().url(),
            page.url(),
            "the page stays showing"
        );
        assert_eq!(*b.tabs()[1].url(), next);
        assert_eq!(b.tabs()[1].title(), "B");
    });
}

#[test]
fn script_links_and_presses_that_leave_the_link_do_nothing() {
    let (page, _) = links_pages("script_links_and_presses_that_leave_the_link_do_nothing");
    let navigator = navigator(page.url());
    let mut window = window(navigator);
    settle(&mut window);
    click_page(&mut window, SCRIPT, Modifiers::default());
    // Pressing a link and releasing elsewhere isn't a click.
    let from = on_page(&window, NEXT.0, NEXT.1);
    let to = on_page(&window, BOX.0, BOX.1);
    window.drag(from, to);
    settle(&mut window);
    navigator.browser.with(|b| {
        let tab = b.selected_tab();
        assert_eq!(b.tabs().len(), 1);
        assert_eq!(*tab.url(), page.url());
        assert!(!tab.is_loading() && !tab.can_go_back());
    });
}

#[test]
fn fragment_links_scroll_without_loading() {
    let (page, _) = links_pages("fragment_links_scroll_without_loading");
    let navigator = navigator(page.url());
    let mut window = window(navigator);
    settle(&mut window);
    let top = page_bounds(&window).y0;
    click_page(&mut window, JUMP, Modifiers::default());
    window.frame();
    navigator.browser.with(|b| {
        let tab = b.selected_tab();
        assert!(!tab.is_loading());
        assert!(!tab.can_go_back());
        assert_eq!(*tab.url(), page.url());
    });
    // #far starts 3000px below the page's first 400 or so.
    let scrolled = top - page_bounds(&window).y0;
    assert!(
        scrolled > 3300.0 && scrolled < 3600.0,
        "scrolled {scrolled}px"
    );
    // An empty fragment goes back to the top.
    std::fs::write(&page.path, LINKS.replace("#far", "#")).unwrap();
    navigator.reload();
    settle(&mut window);
    click_page(&mut window, JUMP, Modifiers::default());
    window.frame();
    assert_eq!(page_bounds(&window).y0, top);
}

#[test]
fn the_page_asks_for_a_cursor() {
    let page = Rc::new(crate::page::Page::from_html(LINKS, None));
    let interaction = page_view::Interaction {
        navigator: navigator(welcome()),
        offset: signal(0.0),
        hovered_link: signal(None),
        cursor: signal(prism_css::Cursor::Auto),
    };
    let canvas = page_view::PageCanvas::new(move || page.clone()).interactive(interaction);
    let mut window = Snapshot::new(canvas, 600.0, 3600.0, 1.0);
    window.frame();
    let cursor_at = |window: &mut Snapshot, (x, y): (f64, f64)| {
        let (x, y) = on_page(window, x, y);
        window.hover(x, y);
        interaction.cursor.get()
    };
    use prism_css::Cursor;
    assert_eq!(cursor_at(&mut window, (10.0, 40.0)), Cursor::Pointer);
    assert_eq!(cursor_at(&mut window, BOX), Cursor::Default);
    // The paragraph's text starts below its 30px margin.
    assert_eq!(cursor_at(&mut window, (20.0, 370.0)), Cursor::Text);
    window.leave_window();
    assert_eq!(interaction.cursor.get(), Cursor::Auto);
}

#[test]
fn the_pointer_shows_the_pages_cursor() {
    let (page, _) = links_pages("the_pointer_shows_the_pages_cursor");
    let mut window = window(navigator(page.url()));
    settle(&mut window);
    let cursor_at = |window: &mut Snapshot, point| {
        hover_page(window, point);
        window.cursor()
    };
    assert_eq!(cursor_at(&mut window, NEXT), CursorIcon::Pointer);
    assert_eq!(cursor_at(&mut window, BOX), CursorIcon::Default);
    assert_eq!(cursor_at(&mut window, (20.0, 370.0)), CursorIcon::Text);
    assert_eq!(cursor_at(&mut window, NEXT), CursorIcon::Pointer);
    // Off the page, over the sidebar, it's the arrow again.
    window.hover(100.0, 700.0);
    assert_eq!(window.cursor(), CursorIcon::Default);
}

#[test]
fn cursor_none_hides_the_pointer() {
    let page = TempPage::new(
        "cursor-none",
        "<title>Hidden</title><style>body { margin: 0 }          div { height: 200px }</style>         <div style='cursor: none'></div><div></div>",
    );
    let mut window = window(navigator(page.url()));
    settle(&mut window);
    hover_page(&mut window, (300.0, 100.0));
    assert_eq!(window.cursor(), fernui::Cursor::Hidden);
    // It shows again off that element.
    hover_page(&mut window, (300.0, 300.0));
    assert_eq!(window.cursor(), CursorIcon::Default);
}

/// How many of `pixels` are dark, as text is.
fn dark_pixels(pixels: &[u8]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[..3].iter().all(|&c| c < 100))
        .count()
}

#[test]
fn a_very_long_page_draws_and_scrolls() {
    // Hundreds of thousands of glyphs: far more than Vello's buffers take
    // in one frame, which then draws nothing at all, unless only the part
    // in view is painted.
    let words = "snooker cue ball table cushion pocket break frame ".repeat(6);
    let paragraphs = (0..3000)
        .map(|i| format!("<p>{i} {words}</p>"))
        .collect::<String>();
    let page = TempPage::new(
        "very-long",
        &format!("<title>Very long</title>{paragraphs}"),
    );
    let mut window = window(navigator(page.url()));
    settle(&mut window);
    let top = page_pixels(&mut window);
    assert!(dark_pixels(&top) > 10_000, "the top of the page drew");

    for _ in 0..40 {
        window.scroll(700.0, 400.0, 2000.0);
    }
    window.frame();
    let scrolled = page_pixels(&mut window);
    assert!(page_bounds(&window).y0 < -70_000.0, "the page scrolled far");
    assert!(scrolled != top);
    assert!(dark_pixels(&scrolled) > 10_000, "the scrolled page drew");
}

#[test]
fn the_scroll_indicator_shows_over_a_white_page_in_dark_mode() {
    let page = long_page();
    let mut window = window(navigator(page.url())).appearance(Appearance::Dark);
    settle(&mut window);
    let pixels = window_pixels(&mut window);
    // The strip along the page card's right edge, where the indicator is.
    let strip: Vec<u8> = (60..790)
        .flat_map(|y| pixels[(y * 1280 + 1255) * 4..(y * 1280 + 1268) * 4].to_vec())
        .collect();
    // The light appearance's indicator, black at 30% over white; the dark
    // one, white over white, wouldn't show at all.
    let thumb = pixels_near(&strip, [0xb3, 0xb3, 0xb3]);
    assert!(thumb > 50, "{thumb} indicator pixels");
}

#[test]
fn images_load_after_the_page_is_shown() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="20"><rect width="30" height="20" fill="red"/></svg>"#;
    let addr = serve(move |path, stream| match path {
        "/" => respond(
            stream,
            "200 OK",
            "Content-Type: text/html\r\n",
            "<title>Pictures</title><img src=a.svg><img src=/a.svg><img src=broken.svg>",
        ),
        "/a.svg" => respond(stream, "200 OK", "Content-Type: image/svg+xml\r\n", svg),
        "/broken.svg" => respond(
            stream,
            "200 OK",
            "Content-Type: image/svg+xml\r\n",
            "<svg nope",
        ),
        _ => respond(stream, "404 Not Found", "", ""),
    });
    let navigator = navigator(welcome());
    let mut window = window(navigator);
    go(&mut window, &format!("http://{addr}/"));
    settle(&mut window);
    let page = navigator.browser.with(|b| b.selected_tab().page().clone());
    let images = &page.images;
    // The same image is fetched once.
    assert_eq!(images.urls().len(), 2);
    let image = images
        .get(&Url::parse(&format!("http://{addr}/a.svg")).unwrap())
        .expect("the image loaded");
    assert_eq!((image.natural_width, image.natural_height), (30.0, 20.0));
    // A broken image is left out.
    assert!(
        images
            .get(&Url::parse(&format!("http://{addr}/broken.svg")).unwrap())
            .is_none()
    );
}

/// The computed style of the element with id `id` on the selected tab's
/// page.
fn style_of(navigator: Navigator, id: &str) -> prism_css::ComputedStyle {
    let page = navigator.browser.with(|b| b.selected_tab().page().clone());
    let node = page.document.element_by_id(id).expect("the element");
    page.styles()[node].clone()
}

#[test]
fn linked_and_imported_style_sheets_load_before_the_page_shows() {
    let addr = serve(|path, stream| match path {
        "/" => respond(
            stream,
            "200 OK",
            "Content-Type: text/html; charset=windows-1252\r\n",
            "<!DOCTYPE html><title>Styled</title>\
             <link rel=stylesheet href=css/main.css>\
             <link rel=stylesheet href=not-css.txt>\
             <p id=p>x</p><p id=q>y</p><p id=r>z</p>",
        ),
        "/css/main.css" => respond(
            stream,
            "200 OK",
            "Content-Type: text/css\r\n",
            "@import 'more.css'; #p { color: rgb(0, 128, 0); background-image: url(dot.svg) }",
        ),
        "/css/more.css" => respond(
            stream,
            "200 OK",
            "Content-Type: text/css\r\n",
            "#q { color: rgb(0, 0, 255) } #p { color: red }",
        ),
        "/not-css.txt" => respond(
            stream,
            "200 OK",
            "Content-Type: text/plain\r\n",
            "#r { color: red }",
        ),
        _ => respond(stream, "404 Not Found", "", ""),
    });
    let navigator = navigator(welcome());
    let mut window = window(navigator);
    go(&mut window, &format!("http://{addr}/"));
    settle(&mut window);
    let green = prism_css::Color::rgb(0, 128, 0);
    let p = style_of(navigator, "p");
    // main.css comes after what it imports, so wins.
    assert_eq!(p.color, green);
    assert_eq!(
        style_of(navigator, "q").color,
        prism_css::Color::rgb(0, 0, 255)
    );
    // A sheet that isn't served as CSS is ignored outside quirks mode.
    assert_eq!(style_of(navigator, "r").color, prism_css::Color::BLACK);
    // The background image's URL is relative to its sheet.
    assert_eq!(
        p.background_image[0].url().unwrap().as_str(),
        format!("http://{addr}/css/dot.svg")
    );
}

#[test]
fn a_slow_style_sheet_restyles_the_page_when_it_arrives() {
    let addr = serve(|path, stream| match path {
        "/" => respond(
            stream,
            "200 OK",
            "Content-Type: text/html\r\n",
            "<!DOCTYPE html><title>Slow</title><link rel=stylesheet href=slow.css><p id=p>x</p>",
        ),
        "/slow.css" => {
            std::thread::sleep(Duration::from_millis(2500));
            respond(
                stream,
                "200 OK",
                "Content-Type: text/css\r\n",
                "#p { color: rgb(0, 128, 0) }",
            );
        }
        _ => respond(stream, "404 Not Found", "", ""),
    });
    let navigator = navigator(welcome());
    let mut window = window(navigator);
    go(&mut window, &format!("http://{addr}/"));
    // The page shows once the sheet has held it up long enough: the time
    // limit is on the snapshot's clock, so it passes while the server
    // holds the sheet back.
    let start = std::time::Instant::now();
    while selected(navigator, |t| t.title()) != "Slow" {
        assert!(start.elapsed() < SETTLE, "the page showed");
        window.advance(Duration::from_millis(100));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(style_of(navigator, "p").color, prism_css::Color::BLACK);
    settle(&mut window);
    assert_eq!(
        style_of(navigator, "p").color,
        prism_css::Color::rgb(0, 128, 0)
    );
}

#[test]
fn a_noscript_refresh_goes_to_the_page_for_browsers_without_scripts() {
    let addr = serve(|path, stream| match path {
        "/" => respond(
            stream,
            "200 OK",
            "Content-Type: text/html\r\n",
            "<title>App</title><noscript><meta http-equiv=refresh content='0; url=\"/html\"'></noscript>",
        ),
        "/html" => respond(
            stream,
            "200 OK",
            "Content-Type: text/html\r\n",
            "<title>No scripts</title>",
        ),
        _ => respond(stream, "404 Not Found", "", ""),
    });
    let navigator = navigator(welcome());
    let mut window = window(navigator);
    go(&mut window, &format!("http://{addr}/"));
    settle(&mut window);
    assert_eq!(selected(navigator, |t| t.title()), "No scripts");
    assert_eq!(
        selected(navigator, |t| t.url().to_string()),
        format!("http://{addr}/html")
    );
    // It replaced the page it came from.
    window.click(BACK.0, BACK.1);
    assert_eq!(selected(navigator, |t| t.url().to_string()), WELCOME);
}
