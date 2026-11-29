//! A static mockup of Prism's browser window: vertical tabs in a sidebar,
//! and a toolbar with back, forward, reload and an address field above the
//! page. Nothing navigates; it's for iterating on the look.
//!
//! Run with `cargo run -p prism --example shell_mockup [-- --appearance
//! light|dark]`, or render it with `-- --snapshot out.png [--appearance
//! light|dark] [--hover x,y]`.

use fernui::prelude::*;
use fernui::{Insets, Snapshot};

const WIDTH: f64 = 1280.0;
const HEIGHT: f64 = 800.0;
const SIDEBAR_WIDTH: f64 = 240.0;
/// The toolbar, and the sidebar's top row beside it, which holds the
/// traffic lights.
const TOOLBAR_HEIGHT: f64 = 52.0;
/// Centres the 14-point traffic lights in the toolbar row.
const BUTTON_TOP: f64 = (TOOLBAR_HEIGHT - 14.0) / 2.0;
const TAB_HEIGHT: f64 = 32.0;
/// The margin between the page card and the window's edges.
const CARD_INSET: f64 = 10.0;
/// Between the toolbar's buttons.
const TOOLBAR_SPACING: f64 = 4.0;
/// After the traffic lights, which, with the spacing, matches the margin
/// after the toolbar's last button.
const LIGHTS_GAP: f64 = CARD_INSET - TOOLBAR_SPACING;

struct Tab {
    title: &'static str,
    /// The favicon placeholder's letter and color.
    initial: &'static str,
    color: Color,
}

const TABS: [Tab; 7] = [
    Tab {
        title: "Welcome to Prism",
        initial: "P",
        color: Color::from_rgb8(0x7c, 0x5c, 0xff),
    },
    Tab {
        title: "HTML Standard — 13.2 Parsing HTML documents",
        initial: "H",
        color: Color::from_rgb8(0xe5, 0x4d, 0x2e),
    },
    Tab {
        title: "CSS Display Module Level 3",
        initial: "C",
        color: Color::from_rgb8(0x26, 0x6d, 0xd3),
    },
    Tab {
        title: "vello — Rust",
        initial: "v",
        color: Color::from_rgb8(0xb7, 0x41, 0x0e),
    },
    Tab {
        title: "Lisbon travel guide: where to eat, stay and wander",
        initial: "L",
        color: Color::from_rgb8(0x1f, 0xa4, 0x6b),
    },
    Tab {
        title: "Untitled",
        initial: "·",
        color: Color::from_rgb8(0x8e, 0x8e, 0x93),
    },
    Tab {
        title: "Inbox (3)",
        initial: "M",
        color: Color::from_rgb8(0xf2, 0xa9, 0x00),
    },
];

/// Draws the traffic lights in snapshots, which don't get the system's.
#[derive(Clone, Copy)]
enum Lights {
    System,
    Fake,
}

fn favicon(initial: &'static str, color: Color) -> impl View {
    text(initial)
        .font(Font::new(10.0, 700.0))
        .color(Color::WHITE)
        .size(16.0, 16.0)
        .align(Alignment::CENTER)
        .background(color)
        .clip_rounded(4.0)
}

fn tab_row(index: usize, selected: Signal<usize>) -> impl View {
    let tab = &TABS[index];
    let hovered = signal(false);
    let is_selected = move || selected.get() == index;
    hstack((
        favicon(tab.initial, tab.color),
        text(tab.title)
            .font(Font::new(13.0, 400.0))
            .line_limit(1)
            .fill_width()
            .align(Alignment::LEADING),
        // The close button, on the selected tab and the hovered one.
        show(
            move || is_selected() || hovered.get(),
            || {
                lucide::x()
                    .color(ThemeColor::SecondaryText)
                    .size(14.0, 14.0)
            },
        ),
    ))
    .spacing(8.0)
    .padding(Insets::new(10.0, 0.0, 8.0, 0.0))
    .height(TAB_HEIGHT)
    .fill_width()
    .background_with(move || match (is_selected(), hovered.get()) {
        (true, _) => ThemeColor::Surface.into(),
        (false, true) => ThemeColor::Separator.into(),
        (false, false) => Color::TRANSPARENT.into(),
    })
    .clip_rounded(8.0)
    .on_hover(move |hovering| hovered.set(hovering))
    .on_click(move || selected.set(index))
}

fn new_tab_row() -> impl View {
    let hovered = signal(false);
    hstack((
        lucide::plus().size(16.0, 16.0),
        text("New Tab").font(Font::new(13.0, 400.0)),
        text("").fill_width(),
    ))
    .spacing(8.0)
    .padding(Insets::new(10.0, 0.0, 8.0, 0.0))
    .height(TAB_HEIGHT)
    .fill_width()
    .foreground(ThemeColor::SecondaryText)
    .background_with(move || {
        if hovered.get() {
            ThemeColor::Separator.into()
        } else {
            Color::TRANSPARENT.into()
        }
    })
    .clip_rounded(8.0)
    .on_hover(move |hovering| hovered.set(hovering))
}

fn traffic_light(color: Color) -> impl View {
    text("")
        .size(12.0, 12.0)
        .background(color)
        .clip_rounded(6.0)
}

/// Room for the traffic lights, or fake ones in snapshots, then the same
/// gap before the toolbar's first button as after its last one.
fn traffic_lights(lights: Lights) -> impl View {
    let insets = fernui::window_insets();
    let fake = matches!(lights, Lights::Fake);
    show(
        move || fake,
        || {
            hstack((
                traffic_light(Color::from_rgb8(0xff, 0x5f, 0x57)),
                traffic_light(Color::from_rgb8(0xfe, 0xbc, 0x2e)),
                traffic_light(Color::from_rgb8(0x28, 0xc8, 0x40)),
            ))
            .spacing(8.0)
            .padding(Insets::new(BUTTON_TOP, 0.0, LIGHTS_GAP, 0.0))
        },
    )
    .otherwise(move || {
        // `x0` is the zoom button's right edge plus the close button's
        // left margin, so take that margin back off.
        text("").padding_with(move || {
            let x0 = insets.get().x0;
            let lights_end = if x0 > 0.0 { x0 - BUTTON_TOP } else { 0.0 };
            Insets::new(lights_end + LIGHTS_GAP, 0.0, 0.0, 0.0)
        })
    })
}

fn sidebar(selected: Signal<usize>) -> impl View {
    vstack((
        for_each(
            || (0..TABS.len()).collect::<Vec<_>>(),
            |i: &usize| *i,
            move |i| tab_row(i, selected),
        )
        .spacing(2.0),
        new_tab_row(),
        text("").fill_height(),
    ))
    .spacing(2.0)
    .padding(Insets::new(10.0, 0.0, 10.0, 0.0))
    .width(SIDEBAR_WIDTH)
    .fill_height()
}

fn toolbar_button(icon: lucide::Icon, label: &'static str, enabled: bool) -> impl View {
    let hovered = signal(false);
    icon.label(label)
        .color(if enabled {
            ThemeColor::Text
        } else {
            ThemeColor::SecondaryText
        })
        .size(16.0, 16.0)
        .padding(6.0)
        .background_with(move || {
            if enabled && hovered.get() {
                ThemeColor::Separator.into()
            } else {
                Color::TRANSPARENT.into()
            }
        })
        .clip_rounded(6.0)
        .on_hover(move |hovering| hovered.set(hovering))
}

fn address_field() -> impl View {
    hstack((
        lucide::file_text()
            .color(ThemeColor::SecondaryText)
            .size(14.0, 14.0),
        hstack((
            text("file:///Users/you/prism/crates/prism/pages/")
                .font(Font::new(13.0, 400.0))
                .color(ThemeColor::SecondaryText)
                .line_limit(1),
            text("welcome.html").font(Font::new(13.0, 400.0)),
        ))
        .spacing(0.0),
        text("").fill_width(),
        lucide::star()
            .color(ThemeColor::SecondaryText)
            .size(14.0, 14.0),
    ))
    .spacing(8.0)
    .padding(Insets::new(12.0, 0.0, 12.0, 0.0))
    .height(32.0)
    .fill_width()
    .background(ThemeColor::Separator)
    .clip_rounded(8.0)
}

fn toolbar(lights: Lights) -> impl View {
    hstack((
        traffic_lights(lights),
        toolbar_button(lucide::panel_left(), "Hide sidebar", true),
        toolbar_button(lucide::arrow_left(), "Back", true),
        toolbar_button(lucide::arrow_right(), "Forward", false),
        toolbar_button(lucide::rotate_cw(), "Reload", true),
        address_field().padding(Insets::new(8.0, 0.0, 0.0, 0.0)),
        toolbar_button(lucide::ellipsis(), "More", true),
    ))
    .spacing(TOOLBAR_SPACING)
    .padding(Insets::new(0.0, 0.0, CARD_INSET, 0.0))
    .height(TOOLBAR_HEIGHT)
    .fill_width()
    .window_drag_area()
}

fn paragraph(content: &'static str) -> impl View {
    text(content)
        .font(Font::new(16.0, 400.0))
        .fill_width()
        .align(Alignment::LEADING)
}

fn heading(content: &'static str, size: f32) -> impl View {
    text(content)
        .font(Font::new(size, 700.0))
        .fill_width()
        .align(Alignment::LEADING)
}

fn link(content: &'static str) -> impl View {
    text(content)
        .font(Font::new(16.0, 400.0))
        .color(ThemeColor::Accent)
}

/// Stands in for a rendered page: the welcome page, laid out by hand.
fn page() -> impl View {
    let body = vstack((
        heading("Welcome to Prism", 36.0),
        paragraph(
            "Prism is an experimental web browser with an engine written from scratch in \
             Rust. It parses HTML into a DOM, resolves CSS, lays out boxes and paints them \
             with Vello.",
        ),
        paragraph(
            "Not much works yet. This page is drawn by the shell mockup, standing in for \
             what the engine will render here once layout and painting are ready.",
        ),
        heading("Getting started", 22.0),
        vstack((
            hstack((
                text("•  "),
                text("Open a local file with "),
                link("File › Open…"),
            ))
            .spacing(0.0)
            .fill_width()
            .align(Alignment::LEADING),
            hstack((text("•  "), text("Read the "), link("engine roadmap")))
                .spacing(0.0)
                .fill_width()
                .align(Alignment::LEADING),
            hstack((
                text("•  "),
                text("Report a bug on "),
                link("the issue tracker"),
            ))
            .spacing(0.0)
            .fill_width()
            .align(Alignment::LEADING),
        ))
        .spacing(6.0)
        .fill_width()
        .align(Alignment::LEADING),
        divider(),
        text("cargo run -p prism -- page.html")
            .font(Font::new(14.0, 400.0))
            .padding(Insets::new(14.0, 10.0, 14.0, 10.0))
            .fill_width()
            .align(Alignment::LEADING)
            .background(ThemeColor::WindowBackground)
            .clip_rounded(6.0),
        text("Prism 0.0.1 · Engine scaffold")
            .font(Font::new(13.0, 400.0))
            .color(ThemeColor::SecondaryText)
            .fill_width()
            .align(Alignment::LEADING),
    ))
    .spacing(18.0)
    .max_width(680.0)
    .padding(Insets::new(48.0, 56.0, 48.0, 56.0));
    scroll_view(body.fill_width().align(Alignment::TOP))
        .fill()
        .background(ThemeColor::Surface)
        .clip_rounded(10.0)
}

fn shell(lights: Lights) -> impl View {
    let selected = signal(0);
    // The toolbar spans the window, beside the traffic lights. Below it,
    // the tabs and the page: a card inset from the window's edges, on the
    // same material as the sidebar and toolbar, with no hairlines between
    // them.
    vstack((
        toolbar(lights),
        hstack((
            sidebar(selected),
            page().padding(Insets::new(0.0, 0.0, CARD_INSET, CARD_INSET)),
        ))
        .spacing(0.0)
        .fill(),
    ))
    .spacing(0.0)
    .fill()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, path, rest @ ..] = args.as_slice()
        && flag == "--snapshot"
    {
        let mut snapshot = Snapshot::new(shell(Lights::Fake), WIDTH, HEIGHT, 2.0)
            .appearance(appearance_arg(rest).unwrap_or(Appearance::Dark));
        if let Some(i) = rest.iter().position(|a| a == "--hover")
            && let Some((x, y)) = rest[i + 1].split_once(',')
        {
            snapshot.hover(x.parse().unwrap(), y.parse().unwrap());
        }
        snapshot.save_png(path).expect("snapshot failed");
        return;
    }

    let mut app = App::new(|| shell(Lights::System))
        .title("Prism")
        .size(WIDTH, HEIGHT)
        .min_size(640.0, 400.0)
        .titlebar(Titlebar::Hidden)
        .window_buttons_at(BUTTON_TOP, BUTTON_TOP)
        .material(Material::Sidebar);
    if let Some(appearance) = appearance_arg(&args) {
        app = app.appearance(appearance);
    }
    app.run();
}

/// Parses `--appearance light|dark`.
fn appearance_arg(args: &[String]) -> Option<Appearance> {
    let i = args.iter().position(|a| a == "--appearance")?;
    match args.get(i + 1).map(String::as_str) {
        Some("light") => Some(Appearance::Light),
        Some("dark") => Some(Appearance::Dark),
        _ => panic!("--appearance takes light or dark"),
    }
}
