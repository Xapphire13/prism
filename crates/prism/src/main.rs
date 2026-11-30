//! The Prism browser.
//!
//! `cargo run -p prism -- [address]` opens an address (`example.com`,
//! `https://…`, a path or `file:///…`), or the built-in welcome page without
//! one.
//! `--snapshot out.png [--appearance light|dark]` renders the window
//! offscreen to a PNG instead of opening it, and `--page-snapshot out.png
//! [--width px]` renders just the page, at its full height (1024px wide
//! unless given).

mod address;
mod browser;
mod navigator;
mod page;
mod shell;

use std::path::PathBuf;
use std::time::Duration;

use fernui::prelude::*;
use prism_net::{Config, Fetcher};

use crate::navigator::Navigator;
use crate::shell::{BUTTON_TOP, Lights};

const WIDTH: f64 = 1280.0;
const HEIGHT: f64 = 800.0;

fn main() {
    let mut address = None;
    let mut snapshot = None;
    let mut page_snapshot = None;
    let mut page_width = 1024.0;
    let mut page_height = None;
    let mut appearance = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--snapshot" => {
                snapshot = Some(args.next().expect("--snapshot takes an output path"));
            }
            "--page-snapshot" => {
                page_snapshot = Some(args.next().expect("--page-snapshot takes an output path"));
            }
            "--width" => {
                page_width = args
                    .next()
                    .and_then(|w| w.parse().ok())
                    .expect("--width takes a number of px");
            }
            "--height" => {
                page_height = Some(
                    args.next()
                        .and_then(|h| h.parse().ok())
                        .expect("--height takes a number of px"),
                );
            }
            "--appearance" => {
                appearance = Some(match args.next().as_deref() {
                    Some("light") => Appearance::Light,
                    Some("dark") => Appearance::Dark,
                    _ => panic!("--appearance takes light or dark"),
                });
            }
            _ => address = Some(arg),
        }
    }

    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let url = match address {
        Some(address) => address::parse(&address, &cwd).unwrap_or_else(|err| {
            eprintln!("prism: {err}");
            std::process::exit(1);
        }),
        None => address::welcome().into(),
    };
    // One for the whole app: windows share its connections, and later its
    // cookies and cache.
    let fetcher = Fetcher::new(Config::default()).unwrap_or_else(|err| {
        eprintln!("prism: couldn't start networking: {err}");
        std::process::exit(1);
    });

    if let Some(out) = page_snapshot {
        let navigator = Navigator::new(fetcher, url);
        let mut window =
            fernui::Snapshot::new(shell::shell(navigator, Lights::Fake), WIDTH, HEIGHT, 1.0);
        if window.settle(Duration::from_secs(30)).is_err() {
            eprintln!("prism: the page was still loading after 30 seconds");
        }
        let page = navigator
            .browser
            .with(|browser| browser.selected_tab().page().clone());
        shell::page_snapshot(
            page,
            page_width,
            page_height,
            appearance.unwrap_or(Appearance::Light),
        )
        .save_png(&out)
        .expect("snapshot failed");
        return;
    }

    if let Some(out) = snapshot {
        let navigator = Navigator::new(fetcher, url);
        let mut window =
            fernui::Snapshot::new(shell::shell(navigator, Lights::Fake), WIDTH, HEIGHT, 2.0)
                .appearance(appearance.unwrap_or(Appearance::Dark));
        if window.settle(Duration::from_secs(30)).is_err() {
            eprintln!("prism: the page was still loading after 30 seconds");
        }
        window.save_png(&out).expect("snapshot failed");
        return;
    }

    let mut app = App::new(move || {
        let navigator = Navigator::new(fetcher.clone(), url.clone());
        let browser = navigator.browser;
        // The title follows the selected tab, as it navigates and as tabs
        // are switched.
        let window = fernui::current_window();
        effect(move || window.set_title(browser.with(|b| b.selected_tab().window_title())));
        shell::shell(navigator, Lights::System)
    })
    .title("Prism")
    .size(WIDTH, HEIGHT)
    .min_size(640.0, 400.0)
    .titlebar(Titlebar::Hidden)
    .window_buttons_at(BUTTON_TOP, BUTTON_TOP)
    .material(Material::Sidebar);
    if let Some(appearance) = appearance {
        app = app.appearance(appearance);
    }
    app.run();
}
