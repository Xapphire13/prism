//! The Prism browser.
//!
//! `cargo run -p prism -- [page.html | file:///…]` opens a local HTML file,
//! or the built-in welcome page without one.
//! `--snapshot out.png [--appearance light|dark]` renders the window
//! offscreen to a PNG instead of opening it.

mod browser;
mod location;
mod page;
mod shell;

use std::path::PathBuf;

use fernui::prelude::*;

use crate::browser::Browser;
use crate::location::Location;
use crate::shell::{BUTTON_TOP, Lights};

const WIDTH: f64 = 1280.0;
const HEIGHT: f64 = 800.0;

fn main() {
    let mut address = None;
    let mut snapshot = None;
    let mut appearance = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--snapshot" => {
                snapshot = Some(args.next().expect("--snapshot takes an output path"));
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
    let location = match address {
        Some(address) => Location::parse(&address, &cwd).unwrap_or_else(|err| {
            eprintln!("prism: {err}");
            std::process::exit(1);
        }),
        None => Location::Welcome,
    };

    if let Some(out) = snapshot {
        let browser = signal(Browser::new(location));
        fernui::Snapshot::new(shell::shell(browser, Lights::Fake), WIDTH, HEIGHT, 2.0)
            .appearance(appearance.unwrap_or(Appearance::Dark))
            .save_png(&out)
            .expect("snapshot failed");
        return;
    }

    let mut app = App::new(move || {
        let browser = signal(Browser::new(location));
        // The title follows the selected tab, as it navigates and as tabs
        // are switched.
        let window = fernui::current_window();
        effect(move || window.set_title(browser.with(|b| b.selected_tab().window_title())));
        shell::shell(browser, Lights::System)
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
