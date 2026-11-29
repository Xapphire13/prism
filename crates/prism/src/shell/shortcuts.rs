//! Browser keyboard shortcuts, handled before the focused view sees them.

use fernui::prelude::*;
use fernui::{
    Constraints, Event, EventCx, Flex, Key, LayoutCx, Node, PaintCx, Point, Size, Widget,
};

use crate::browser::Browser;
use crate::location::Location;

/// ⌘T opens a tab, ⌘W closes it, ⌘R reloads, and ⌘[ and ⌘] go back and
/// forward.
pub fn shortcuts(browser: Signal<Browser>, content: impl View) -> impl View {
    Shortcuts { browser, content }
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
            let action: Option<fn(&mut Browser)> = match key.as_str() {
                "t" => Some(|b| {
                    b.open_tab(Location::Welcome);
                }),
                "w" => Some(|b| b.close_tab(b.selected())),
                "r" => Some(Browser::reload),
                "[" => Some(Browser::back),
                "]" => Some(Browser::forward),
                _ => None,
            };
            if let Some(action) = action {
                self.browser.update(action);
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
