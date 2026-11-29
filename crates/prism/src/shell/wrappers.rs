//! Small widgets that wrap a view to change how it takes part in focus and
//! scrolling.

use fernui::prelude::*;
use fernui::{
    Constraints, Event, EventCx, Flex, Focus, FocusHandle, LayoutCx, Node, PaintCx, Point, Size,
    Widget,
};

/// Keeps `content`'s scroll views to the scroll-into-view requests of the
/// views inside them.
///
/// Key and text events go to every widget, so while the address field
/// keeps its caret in view, a scroll view elsewhere that handles the same
/// event would take that request as its own and scroll its content
/// instead, e.g. moving the page as the address is typed. This hides any
/// request made outside `content` while it handles the event, and puts it
/// back after.
pub fn own_scroll_requests(content: impl View) -> impl View {
    Wrapper {
        content,
        focus: None,
    }
}

/// Lets `content` take keyboard focus through `handle`, e.g. so the page
/// takes it from the address field once an address is submitted. Clicking
/// it focuses it too.
pub fn focus_target(handle: FocusHandle, content: impl View) -> impl View {
    Wrapper {
        content: content.on_click(move || handle.focus()),
        focus: Some(handle),
    }
}

struct Wrapper<V> {
    content: V,
    focus: Option<FocusHandle>,
}

impl<V: View> View for Wrapper<V> {
    fn build(self) -> Box<dyn Widget> {
        Box::new(WrapperWidget {
            // Claimed while building, so it knows its window.
            focus: self.focus.map(Focus::with_handle),
            inner: self.content.build(),
        })
    }
}

struct WrapperWidget {
    inner: Box<dyn Widget>,
    focus: Option<Focus>,
}

impl Widget for WrapperWidget {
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
        if self.focus.is_some() {
            self.inner.event(cx, event);
            return;
        }
        let outside = cx.take_scroll_request();
        self.inner.event(cx, event);
        if let Some(outside) = outside {
            // One request at a time: the inner one, if `content` made one.
            let request = cx.take_scroll_request().unwrap_or(outside);
            cx.scroll_into_view(request);
        }
    }

    fn semantics(&self, origin: Point) -> Option<Node> {
        let node = self.inner.semantics(origin)?;
        Some(match &self.focus {
            Some(focus) => node.focused(focus.is_focused()),
            None => node,
        })
    }
}
