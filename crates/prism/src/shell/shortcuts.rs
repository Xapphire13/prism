//! Browser keyboard shortcuts, handled before the focused view sees them.

use fernui::prelude::*;
use fernui::{
    Constraints, Event, EventCx, Flex, Key, LayoutCx, Node, PaintCx, Point, Size, Widget,
};

use crate::browser::Browser;
use crate::location::Location;

/// ⌘T opens a tab with its address field focused, ⌘L focuses the address
/// field and selects the address, ⌘W closes the tab, ⌘R reloads, and ⌘[ and ⌘] go back and forward.
pub fn shortcuts(browser: Signal<Browser>, content: impl View) -> impl View {
    Shortcuts { browser, content }
}

/// Focuses the selected tab's address field, or a new tab's as soon as its
/// field is built.
fn focus_address(browser: Signal<Browser>) {
    browser.with(|b| b.selected_tab().address_focus).focus();
}

struct Shortcuts<V> {
    browser: Signal<Browser>,
    content: V,
}

impl<V: View> View for Shortcuts<V> {
    fn build(self) -> Box<dyn Widget> {
        Box::new(ShortcutsWidget {
            browser: self.browser,
            inner: self.content.build(),
        })
    }
}

struct ShortcutsWidget {
    browser: Signal<Browser>,
    inner: Box<dyn Widget>,
}

impl Widget for ShortcutsWidget {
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
            key: Key::Character(key),
            modifiers,
        } = event
            && modifiers.command()
            && !modifiers.shift
        {
            let action: Option<fn(Signal<Browser>)> = match key.as_str() {
                "t" => Some(|browser| {
                    browser.update(|b| {
                        b.open_tab(Location::Welcome);
                    });
                    focus_address(browser);
                }),
                "l" => Some(|browser| {
                    browser
                        .with(|b| b.selected_tab().address_focus)
                        .select_all();
                }),
                "w" => Some(|browser| browser.update(|b| b.close_tab(b.selected()))),
                "r" => Some(|browser| browser.update(Browser::reload)),
                "[" => Some(|browser| browser.update(Browser::back)),
                "]" => Some(|browser| browser.update(Browser::forward)),
                _ => None,
            };
            if let Some(action) = action {
                action(self.browser);
                cx.set_handled();
                return;
            }
        }
        self.inner.event(cx, event);
    }

    fn semantics(&self, origin: Point) -> Option<Node> {
        self.inner.semantics(origin)
    }
}
