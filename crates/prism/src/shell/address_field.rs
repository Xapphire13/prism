//! The address field: shows the selected tab's address, goes where it's
//! edited to on Enter, moving focus to the page, and reverts on Escape. While a page loads, a line
//! along its bottom shows how far it has got.

use std::cell::RefCell;
use std::path::PathBuf;

use fernui::Insets;
use fernui::prelude::*;

use crate::address;
use crate::browser::{Browser, TabId};
use crate::navigator::Navigator;

/// The selected tab's address field. Each tab gets a field of its own, so
/// its [focus handle](crate::browser::Tab::address_focus) focuses it,
/// including a new tab's before its field is built.
/// `page_focus` focuses the page, which takes focus once an address is
/// submitted.
pub fn address_field(navigator: Navigator, page_focus: FocusHandle) -> impl View {
    let browser = navigator.browser;
    for_each(
        move || vec![browser.with(Browser::selected)],
        |id| *id,
        move |id| tab_address_field(navigator, id, page_focus),
    )
    .fill_width()
}

/// Which icon leads the field, by the address's scheme.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Secure,
    Web,
    Other,
}

fn tab_address_field(navigator: Navigator, id: TabId, page_focus: FocusHandle) -> impl View {
    let browser = navigator.browser;
    let location = move || browser.with(|b| b.tab(id).map(|tab| tab.address().to_string()));
    let focus = browser.with(|b| b.tab(id).map(|tab| tab.address_focus));
    let address = signal(location().unwrap_or_default());
    // Follow the tab when it goes somewhere else, e.g. back, discarding
    // unsubmitted edits.
    let shown = RefCell::new(location());
    effect(move || {
        let now = location();
        if *shown.borrow() != now {
            if let Some(now) = &now {
                address.set(now.clone());
            }
            *shown.borrow_mut() = now;
        }
    });
    let error = signal(None::<String>);
    let revert = move || {
        error.set(None);
        if let Some(location) = location() {
            address.set(location);
        }
    };
    let submit = move || {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
        match address.with(|a| address::parse(a, &cwd)) {
            Ok(typed) => {
                error.set(None);
                navigator.navigate(typed);
                // Show it as the tab now does, e.g. a relative path made
                // absolute.
                revert();
                page_focus.focus();
            }
            Err(message) => error.set(Some(message)),
        }
    };

    let mut input = text_field(address)
        .font(Font::new(13.0, 400.0))
        .select_all_on_focus()
        .on_submit(submit)
        // Put back the tab's address, selected, as it was when focused.
        .on_cancel(move || {
            revert();
            if let Some(focus) = focus {
                focus.select_all();
            }
        });
    if let Some(focus) = focus {
        input = input.focus_handle(focus);
    }

    let kind = move || {
        browser.with(|b| match b.tab(id).map(|tab| tab.address().scheme()) {
            Some("https") => Kind::Secure,
            Some("http") => Kind::Web,
            _ => Kind::Other,
        })
    };
    let icon = |icon: lucide::Icon| icon.color(ThemeColor::SecondaryText).size(14.0, 14.0);
    // A lock for https, and a globe, labelled "Not secure", for plain http,
    // e.g. after falling back from https.
    let icon = show(
        move || kind() == Kind::Secure,
        move || icon(lucide::lock().label("Secure connection")),
    )
    .otherwise(move || {
        show(
            move || kind() == Kind::Web,
            move || icon(lucide::globe().label("Not secure")),
        )
        .otherwise(move || icon(lucide::file_text()))
    });

    let active = fernui::window_is_active();
    let field = hstack((icon, input.fill_width()))
        .spacing(8.0)
        .padding(Insets::new(12.0, 0.0, 12.0, 0.0))
        .height(32.0)
        .fill_width()
        .background(ThemeColor::Separator)
        // How far the page has loaded, along the bottom, inside the rounding.
        .overlay(
            Alignment::BOTTOM,
            show(
                move || navigator.progress(id).is_some(),
                move || progress_line(move || navigator.progress(id).flatten()).fill_width(),
            ),
        )
        .clip_rounded(8.0)
        // No edge, like the rest of the shell, until it has focus in the
        // active window.
        .border_with(2.0, move || {
            if focus.is_some_and(FocusHandle::is_focused) && active.get() {
                ThemeColor::FocusRing.into()
            } else {
                Color::TRANSPARENT.into()
            }
        });

    // Why the last address couldn't be opened, at the field's end until
    // it's submitted again or Escape reverts it.
    field.overlay(
        Alignment::TRAILING,
        show(
            move || error.with(Option::is_some),
            move || {
                text(move || error.get().unwrap_or_default())
                    .font(Font::new(12.0, 500.0))
                    .color(Color::WHITE)
                    .line_limit(1)
                    .padding(Insets::new(8.0, 3.0, 8.0, 3.0))
                    .background(Color::from_rgb8(0xd7, 0x3a, 0x2f))
                    .clip_rounded(5.0)
                    .padding(Insets::new(0.0, 0.0, 6.0, 0.0))
            },
        ),
    )
}
