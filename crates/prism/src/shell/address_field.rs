//! The address field: shows the selected tab's location, goes where it's
//! edited to on Enter, and reverts on Escape.

use std::cell::RefCell;
use std::path::PathBuf;

use fernui::prelude::*;
use fernui::{
    Constraints, Event, EventCx, Flex, Insets, Key, LayoutCx, Node, PaintCx, Point, Size, Widget,
};

use crate::browser::{Browser, TabId};
use crate::location::Location;

/// The selected tab's address field. Each tab gets a field of its own, so
/// its [focus handle](crate::browser::Tab::address_focus) focuses it,
/// including a new tab's before its field is built.
pub fn address_field(browser: Signal<Browser>) -> impl View {
    for_each(
        move || vec![browser.with(Browser::selected)],
        |id| *id,
        move |id| tab_address_field(browser, id),
    )
    .fill_width()
}

fn tab_address_field(browser: Signal<Browser>, id: TabId) -> impl View {
    let location = move || browser.with(|b| b.tab(id).map(|tab| tab.location().to_string()));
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
        match address.with(|a| Location::parse(a, &cwd)) {
            Ok(location) => {
                error.set(None);
                browser.update(|b| b.navigate(location));
                // Show it as the tab now does, e.g. a relative path made
                // absolute.
                revert();
            }
            Err(message) => error.set(Some(message)),
        }
    };

    let mut input = text_field(address)
        .font(Font::new(13.0, 400.0))
        .select_all_on_focus()
        .on_submit(submit);
    if let Some(focus) = focus {
        input = input.focus_handle(focus);
    }

    let field = hstack((
        lucide::file_text()
            .color(ThemeColor::SecondaryText)
            .size(14.0, 14.0),
        RevertOnEscape {
            inner: input,
            on_escape: Box::new(revert),
        }
        .fill_width(),
    ))
    .spacing(8.0)
    .padding(Insets::new(12.0, 0.0, 12.0, 0.0))
    .height(32.0)
    .fill_width()
    .background(ThemeColor::Separator)
    .clip_rounded(8.0);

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

/// Calls `on_escape` when Escape is pressed while the field inside has
/// focus. `text_field` leaves Escape to the app, but has no handler for it.
struct RevertOnEscape<V> {
    inner: V,
    on_escape: Box<dyn Fn()>,
}

impl<V: View> View for RevertOnEscape<V> {
    fn build(self) -> Box<dyn Widget> {
        Box::new(RevertOnEscapeWidget {
            inner: self.inner.build(),
            on_escape: self.on_escape,
        })
    }
}

struct RevertOnEscapeWidget {
    inner: Box<dyn Widget>,
    on_escape: Box<dyn Fn()>,
}

impl RevertOnEscapeWidget {
    fn focused(&self) -> bool {
        self.inner
            .semantics(Point::ZERO)
            .is_some_and(|node| node.find(&|n| n.focused).is_some())
    }
}

impl Widget for RevertOnEscapeWidget {
    fn layout(&mut self, cx: &mut LayoutCx, constraints: Constraints) -> Size {
        self.inner.layout(cx, constraints)
    }

    fn flex(&mut self) -> Flex {
        self.inner.flex()
    }

    fn paint(&mut self, cx: &mut PaintCx, origin: Point) {
        self.inner.paint(cx, origin);
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) {
        if let Event::KeyDown {
            key: Key::Escape, ..
        } = event
            && self.focused()
        {
            (self.on_escape)();
            cx.set_handled();
            return;
        }
        self.inner.event(cx, event);
    }

    fn semantics(&self, origin: Point) -> Option<Node> {
        self.inner.semantics(origin)
    }
}
