//! Letting a view take keyboard focus through a handle.

use fernui::prelude::*;
use fernui::{
    Constraints, Event, EventCx, Flex, Focus, FocusHandle, LayoutCx, Node, PaintCx, Point, Role,
    Size, Widget,
};

/// Lets `content` take keyboard focus through `handle`, e.g. so the page
/// takes it from the address field once an address is submitted. Clicking
/// it focuses it too.
pub fn focus_target(handle: FocusHandle, content: impl View) -> impl View {
    FocusTarget {
        // A container a click focuses, not a button.
        content: content.on_click(move || handle.focus()).role(Role::Group),
        handle,
    }
}

struct FocusTarget<V> {
    content: V,
    handle: FocusHandle,
}

impl<V: View> View for FocusTarget<V> {
    fn build(self) -> Box<dyn Widget> {
        Box::new(FocusTargetWidget {
            // Claimed while building, so it knows its window.
            focus: Focus::with_handle(self.handle),
            inner: self.content.build(),
        })
    }
}

struct FocusTargetWidget {
    inner: Box<dyn Widget>,
    focus: Focus,
}

impl Widget for FocusTargetWidget {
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
        self.inner.event(cx, event);
    }

    fn semantics(&self, origin: Point) -> Option<Node> {
        let node = self.inner.semantics(origin)?;
        Some(node.focused(self.focus.is_focused()))
    }
}
