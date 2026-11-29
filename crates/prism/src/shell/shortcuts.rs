//! Browser keyboard shortcuts, handled before the focused view sees them.

use fernui::prelude::*;
use fernui::{
    Constraints, Event, EventCx, Flex, Key, LayoutCx, Node, PaintCx, Point, Size, Widget,
};

use crate::address;
use crate::navigator::Navigator;

/// ⌘T opens a tab with its address field focused, ⌘L focuses the address
/// field and selects the address, ⌘W closes the tab, ⌘R reloads, ⌘. stops
/// loading, and ⌘[ and ⌘] go back and forward.
pub fn shortcuts(navigator: Navigator, content: impl View) -> impl View {
    Shortcuts { navigator, content }
}

/// Focuses the selected tab's address field, or a new tab's as soon as its
/// field is built.
fn focus_address(navigator: Navigator) {
    navigator
        .browser
        .with(|b| b.selected_tab().address_focus)
        .focus();
}

struct Shortcuts<V> {
    navigator: Navigator,
    content: V,
}

impl<V: View> View for Shortcuts<V> {
    fn build(self) -> Box<dyn Widget> {
        Box::new(ShortcutsWidget {
            navigator: self.navigator,
            inner: self.content.build(),
        })
    }
}

struct ShortcutsWidget {
    navigator: Navigator,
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
            let action: Option<fn(Navigator)> = match key.as_str() {
                "t" => Some(|navigator| {
                    navigator.open_tab(address::welcome());
                    focus_address(navigator);
                }),
                "l" => Some(|navigator| {
                    navigator
                        .browser
                        .with(|b| b.selected_tab().address_focus)
                        .select_all();
                }),
                "w" => Some(|navigator| navigator.update(|b| b.close_tab(b.selected()))),
                "r" => Some(Navigator::reload),
                "." => Some(Navigator::stop),
                "[" => Some(Navigator::back),
                "]" => Some(Navigator::forward),
                _ => None,
            };
            if let Some(action) = action {
                action(self.navigator);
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
