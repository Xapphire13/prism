//! The box tree and layout.
//!
//! [`LayoutEngine::layout`] turns a [`Document`] and its computed
//! [`Styles`] into a [`PageLayout`]: a tree of positioned box, text and
//! marker fragments that painting walks and [`PageLayout::hit_test`]
//! searches. Text is shaped and broken into lines by [Parley](parley),
//! which this crate re-exports.

mod block;
mod box_tree;
mod fragment;
mod hit_test;
mod inline;

pub use fragment::{
    BoxFragment, Decoration, Fragment, InlineFragment, InlineRect, MarkerFragment, MarkerKind,
    PageLayout, Rect, TextBrush, TextDecorations, TextFragment,
};
pub use hit_test::HitResult;
pub use parley;
pub use parley::Layout;

use parley::{FontContext, LayoutContext};
use prism_css::{Color, Styles};
use prism_dom::Document;

use crate::block::BlockLayout;

/// Lays out pages. It keeps Parley's scratch space between layouts, so
/// reuse one rather than making one per page.
#[derive(Default)]
pub struct LayoutEngine {
    layout_cx: LayoutContext<TextBrush>,
}

impl LayoutEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Lays `document` out in a viewport `width` px wide, with fonts from
    /// `font_cx`.
    pub fn layout(
        &mut self,
        font_cx: &mut FontContext,
        document: &Document,
        styles: &Styles,
        width: f32,
    ) -> PageLayout {
        let Some(root) = box_tree::build(document, styles) else {
            return PageLayout {
                width,
                ..PageLayout::default()
            };
        };
        let mut block_layout = BlockLayout {
            layout_cx: &mut self.layout_cx,
            font_cx,
        };
        let laid = block_layout.layout(&root, width, None);
        // The root's margins don't collapse with anything outside it.
        let top = laid.margin_top.resolve();
        let mut fragment = laid.fragment;
        fragment.translate(laid.margin_left, top);
        let height = top + fragment.border_rect.height + laid.margin_bottom.resolve();
        let canvas_background = propagate_background(document, &mut fragment);
        PageLayout {
            root: Some(fragment),
            width,
            height: height.max(0.0),
            canvas_background,
        }
    }
}

/// Moves the root's background, or else the body's, to the canvas, as
/// CSS 2.2 § 14.2 says.
fn propagate_background(document: &Document, root: &mut BoxFragment) -> Color {
    if !root.background.is_transparent() {
        return std::mem::replace(&mut root.background, Color::TRANSPARENT);
    }
    let Some(body) = document.body() else {
        return Color::TRANSPARENT;
    };
    for child in &mut root.children {
        if let Fragment::Box(fragment) = child
            && fragment.node == Some(body)
        {
            return std::mem::replace(&mut fragment.background, Color::TRANSPARENT);
        }
    }
    Color::TRANSPARENT
}

#[cfg(test)]
mod tests;
