//! Vertical tabs: one row per tab, then a row that opens a new one.

use fernui::Insets;
use fernui::prelude::*;

use crate::browser::{Browser, Tab, TabId};
use crate::location::Location;

const WIDTH: f64 = 240.0;
const ROW_HEIGHT: f64 = 32.0;

/// Colors for favicon placeholders, picked by the tab's location.
const FAVICON_COLORS: [Color; 6] = [
    Color::from_rgb8(0x7c, 0x5c, 0xff),
    Color::from_rgb8(0xe5, 0x4d, 0x2e),
    Color::from_rgb8(0x26, 0x6d, 0xd3),
    Color::from_rgb8(0xb7, 0x41, 0x0e),
    Color::from_rgb8(0x1f, 0xa4, 0x6b),
    Color::from_rgb8(0xf2, 0xa9, 0x00),
];

/// The placeholder favicon's letter and color, until pages have icons.
fn favicon_of(tab: &Tab) -> (String, Color) {
    let letter = tab
        .title()
        .chars()
        .find(|c| c.is_alphanumeric())
        .map_or_else(|| "·".to_owned(), |c| c.to_uppercase().collect());
    let color = match tab.location() {
        Location::Welcome => FAVICON_COLORS[0],
        location => {
            let hash = location
                .to_string()
                .bytes()
                .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b.into()));
            FAVICON_COLORS[hash as usize % FAVICON_COLORS.len()]
        }
    };
    (letter, color)
}

fn favicon(browser: Signal<Browser>, id: TabId) -> impl View {
    let favicon = move || browser.with(|b| b.tab(id).map(favicon_of));
    text(move || favicon().map(|(letter, _)| letter).unwrap_or_default())
        .font(Font::new(10.0, 700.0))
        .color(Color::WHITE)
        .size(16.0, 16.0)
        .align(Alignment::CENTER)
        .background_with(move || {
            favicon()
                .map_or(Color::TRANSPARENT, |(_, color)| color)
                .into()
        })
        .clip_rounded(4.0)
}

fn close_button(browser: Signal<Browser>, id: TabId) -> impl View {
    let hovered = signal(false);
    lucide::x()
        .label("Close tab")
        .color(ThemeColor::SecondaryText)
        .size(14.0, 14.0)
        .padding(3.0)
        .background_with(move || {
            if hovered.get() {
                ThemeColor::Separator.into()
            } else {
                Color::TRANSPARENT.into()
            }
        })
        .clip_rounded(4.0)
        .on_hover(move |hovering| hovered.set(hovering))
        .on_click(move || browser.update(|b| b.close_tab(id)))
}

fn tab_row(browser: Signal<Browser>, id: TabId) -> impl View {
    let hovered = signal(false);
    let is_selected = move || browser.with(|b| b.selected() == id);
    hstack((
        favicon(browser, id),
        text(move || browser.with(|b| b.tab(id).map(Tab::title).unwrap_or_default()))
            .font(Font::new(13.0, 400.0))
            .line_limit(1)
            .fill_width()
            .align(Alignment::LEADING),
        show(
            move || is_selected() || hovered.get(),
            move || close_button(browser, id),
        ),
    ))
    .spacing(8.0)
    .padding(Insets::new(10.0, 0.0, 5.0, 0.0))
    .height(ROW_HEIGHT)
    .fill_width()
    .background_with(move || match (is_selected(), hovered.get()) {
        (true, _) => ThemeColor::Surface.into(),
        (false, true) => ThemeColor::Separator.into(),
        (false, false) => Color::TRANSPARENT.into(),
    })
    .clip_rounded(8.0)
    .on_hover(move |hovering| hovered.set(hovering))
    .on_click(move || browser.update(|b| b.select(id)))
}

fn new_tab_row(browser: Signal<Browser>) -> impl View {
    let hovered = signal(false);
    hstack((
        lucide::plus().size(16.0, 16.0),
        text("New Tab").font(Font::new(13.0, 400.0)),
        text("").fill_width(),
    ))
    .spacing(8.0)
    .padding(Insets::new(10.0, 0.0, 8.0, 0.0))
    .height(ROW_HEIGHT)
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
    .on_click(move || {
        browser.update(|b| {
            b.open_tab(Location::Welcome);
        })
    })
}

pub fn sidebar(browser: Signal<Browser>) -> impl View {
    scroll_view(
        vstack((
            for_each(
                move || browser.with(|b| b.tabs().iter().map(|tab| tab.id).collect()),
                |id: &TabId| *id,
                move |id| tab_row(browser, id),
            )
            .spacing(2.0),
            new_tab_row(browser),
        ))
        .spacing(2.0)
        .padding(Insets::new(10.0, 0.0, 10.0, 10.0))
        .fill_width(),
    )
    .width(WIDTH)
    .fill_height()
}
