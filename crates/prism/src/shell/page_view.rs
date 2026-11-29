//! The page card. Until the engine lays out and paints, it shows the
//! page's title and body text.

use fernui::Insets;
use fernui::prelude::*;

use crate::browser::Browser;

pub fn page_view(browser: Signal<Browser>) -> impl View {
    let page = move || browser.with(|b| b.selected_tab().page().clone());
    let title = move || browser.with(|b| b.selected_tab().title());

    // Start each page, and each tab, at the top.
    let offset = signal(0.0);
    effect(move || {
        browser.with(|b| {
            let _ = (b.selected(), b.selected_tab().page());
        });
        offset.set(0.0);
    });

    let body = vstack((
        text(title)
            .font(Font::new(28.0, 700.0))
            .fill_width()
            .align(Alignment::LEADING),
        // A page that couldn't load explains why, in secondary text.
        show(
            move || page().failed,
            move || {
                text(move || page().body.clone())
                    .font(Font::new(16.0, 400.0))
                    .color(ThemeColor::SecondaryText)
            },
        )
        .otherwise(move || text(move || page().body.clone()).font(Font::new(16.0, 400.0)))
        .fill_width()
        .align(Alignment::LEADING),
    ))
    .spacing(16.0)
    .max_width(680.0)
    .padding(Insets::new(48.0, 48.0, 48.0, 48.0));

    scroll_view(body.fill_width().align(Alignment::TOP))
        .offset(offset)
        .fill()
        .background(ThemeColor::Surface)
        .clip_rounded(10.0)
}
