//! The address field: shows the selected tab's location, and goes where
//! it's edited to on Enter.

use std::path::PathBuf;
use std::rc::Rc;

use fernui::prelude::*;
use fernui::{
    Constraints, Event, EventCx, Flex, Insets, Key, LayoutCx, Node, PaintCx, Point, Size, Widget,
};

use crate::browser::Browser;
use crate::location::Location;

pub fn address_field(browser: Signal<Browser>) -> impl View {
    let address = signal(String::new());
    // Follow the selected tab, discarding unsubmitted edits when it changes.
    effect(move || {
        let shown = browser.with(|b| b.selected_tab().location().to_string());
        address.set(shown);
    });
    let error = signal(None::<String>);
    let reset = move || {
        error.set(None);
        address.set(browser.with(|b| b.selected_tab().location().to_string()));
    };
    let submit = move || {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
        match address.with(|a| Location::parse(a, &cwd)) {
            Ok(location) => {
                error.set(None);
                browser.update(|b| b.navigate(location));
                // Show it as the tab now does, e.g. a relative path made
                // absolute.
                reset();
            }
            Err(message) => error.set(Some(message)),
        }
    };

    let field = hstack((
        lucide::file_text()
            .color(ThemeColor::SecondaryText)
            .size(14.0, 14.0),
        SubmitOnEnter {
            inner: text_editor(address).font(Font::new(13.0, 400.0)),
            on_submit: Rc::new(submit),
            on_cancel: Rc::new(reset),
        }
        .height(18.0)
        .fill_width()
        .clip_rounded(0.0),
    ))
    .spacing(8.0)
    .padding(Insets::new(12.0, 0.0, 12.0, 0.0))
    .height(32.0)
    .fill_width()
    .background(ThemeColor::Separator)
    .clip_rounded(8.0);

    // Why the last address couldn't be opened, at the field's end until
    // it's submitted again or Escape resets it.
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

/// Wraps a text editor so that Enter, while it has focus, submits instead
/// of starting a new line, and Escape cancels.
struct SubmitOnEnter<V> {
    inner: V,
    on_submit: Rc<dyn Fn()>,
    on_cancel: Rc<dyn Fn()>,
}

impl<V: View> View for SubmitOnEnter<V> {
    fn build(self) -> Box<dyn Widget> {
        Box::new(SubmitOnEnterWidget {
            inner: self.inner.build(),
            on_submit: self.on_submit,
            on_cancel: self.on_cancel,
        })
    }
}

struct SubmitOnEnterWidget {
    inner: Box<dyn Widget>,
    on_submit: Rc<dyn Fn()>,
    on_cancel: Rc<dyn Fn()>,
}

impl SubmitOnEnterWidget {
    fn focused(&self) -> bool {
        fn any_focused(node: &Node) -> bool {
            node.focused || node.children.iter().any(any_focused)
        }
        self.inner
            .semantics(Point::ZERO)
            .is_some_and(|node| any_focused(&node))
    }
}

impl Widget for SubmitOnEnterWidget {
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
        match event {
            Event::KeyDown {
                key: Key::Enter, ..
            } if self.focused() => {
                (self.on_submit)();
                cx.set_handled();
            }
            Event::KeyDown {
                key: Key::Escape, ..
            } if self.focused() => {
                (self.on_cancel)();
                cx.set_handled();
            }
            _ => self.inner.event(cx, event),
        }
    }

    fn semantics(&self, origin: Point) -> Option<Node> {
        self.inner.semantics(origin)
    }
}
