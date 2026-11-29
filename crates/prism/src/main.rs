//! The Prism browser.
//!
//! `cargo run -p prism -- [page.html] [--snapshot out.png]` opens a local
//! HTML file, or a built-in welcome page without one. `--snapshot` renders
//! offscreen to a PNG instead of opening a window.

use std::path::PathBuf;

use fernui::prelude::*;
use prism_dom::{Document, NodeId};

const WELCOME: &str = include_str!("../pages/welcome.html");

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

/// Until there's layout, the page shows its body text with whitespace
/// collapsed.
fn body_text(document: &Document) -> String {
    let text = document
        .body()
        .map(|body| document.text_content(body))
        .unwrap_or_default();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn browser(document: &Document) -> impl View + use<> {
    let title = title(document).unwrap_or_else(|| "Untitled".to_owned());
    let body = body_text(document);
    vstack((
        text(title).font(Font::HEADLINE),
        scroll_view(text(body).padding(16.0).fill_width()).fill(),
    ))
    .spacing(8.0)
    .padding(16.0)
    .background(ThemeColor::Surface)
}

fn main() {
    let mut page = None;
    let mut snapshot = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--snapshot" {
            snapshot = Some(args.next().expect("--snapshot takes an output path"));
        } else {
            page = Some(PathBuf::from(arg));
        }
    }

    let html = match &page {
        Some(path) => std::fs::read_to_string(path).unwrap_or_else(|err| {
            let path = path.display();
            eprintln!("prism: couldn't read {path}: {err}");
            std::process::exit(1);
        }),
        None => WELCOME.to_owned(),
    };
    let document = Document::parse_html(&html);
    let window_title = title(&document).map_or("Prism".to_owned(), |t| format!("{t} — Prism"));

    if let Some(out) = snapshot {
        fernui::Snapshot::new(browser(&document), 800.0, 600.0, 2.0)
            .save_png(&out)
            .expect("snapshot failed");
        return;
    }

    App::new(move || browser(&document))
        .title(window_title)
        .size(1024.0, 768.0)
        .run();
}
