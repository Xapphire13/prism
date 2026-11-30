//! The box tree and layout.
//!
//! [`LayoutEngine::layout`] turns a [`Document`] and its computed
//! [`Styles`] into a [`PageLayout`]: a tree of positioned box, text and
//! marker fragments that painting walks and [`PageLayout::hit_test`]
//! searches. Text is shaped and broken into lines by [Parley](parley),
//! which this crate re-exports.

mod block;
mod box_tree;
mod flex;
mod floats;
mod fragment;
mod hit_test;
mod inline;
mod paint_order;

pub use fragment::{
    BackgroundLayers, BoxFragment, Clip, ControlMark, Decoration, Ellipsis, Fragment,
    InlineFragment, InlineRect, MarkerFragment, MarkerKind, PageLayout, Radii, Rect, TextBrush,
    TextDecorations, TextFragment,
};
pub use hit_test::HitResult;
pub use paint_order::PaintStep;
pub use parley;
pub use parley::Layout;

use parley::{FontContext, LayoutContext};
use prism_css::{Color, Styles};
use prism_dom::{Document, Url};

use crate::block::BlockLayout;

/// What layout needs to know about a page's images: their natural sizes
/// in CSS px, for those that have loaded.
pub trait Images {
    fn natural_size(&self, url: &Url) -> Option<(f32, f32)>;
}

/// No images: every image lays out as if it hasn't loaded.
impl Images for () {
    fn natural_size(&self, _url: &Url) -> Option<(f32, f32)> {
        None
    }
}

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

    /// Lays `document` out in a viewport `width` by `viewport_height` px,
    /// with fonts from `font_cx`. The viewport's height is the height of
    /// the initial containing block, which absolutely positioned boxes
    /// without a positioned ancestor are placed in.
    pub fn layout(
        &mut self,
        font_cx: &mut FontContext,
        document: &Document,
        styles: &Styles,
        width: f32,
        viewport_height: f32,
    ) -> PageLayout {
        self.layout_with_images(font_cx, document, styles, width, viewport_height, &())
    }

    /// Like [`layout`](Self::layout), sizing images by the natural sizes
    /// `images` gives.
    pub fn layout_with_images(
        &mut self,
        font_cx: &mut FontContext,
        document: &Document,
        styles: &Styles,
        width: f32,
        viewport_height: f32,
        images: &dyn Images,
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
            images,
            floats: Default::default(),
            origin: (0.0, 0.0),
            independent: false,
        };
        // The root's containing block is the initial containing block, the
        // size of the viewport, so a percentage height on it is definite.
        let laid = block_layout.layout(&root, width, Some(viewport_height));
        // The root's margins don't collapse with anything outside it.
        let top = laid.margin_top.resolve();
        let mut fragment = laid.fragment;
        propagate_overflow(document, styles, &mut fragment);
        fragment.translate(laid.margin_left, top);
        let flow_height = top + fragment.border_rect.height + laid.margin_bottom.resolve();
        // Absolutely positioned boxes with no positioned ancestor, and fixed
        // ones, are placed in the initial containing block: the viewport.
        let viewport = Rect::new(0.0, 0.0, width, viewport_height);
        let mut pending = laid.out_of_flow;
        while let Some(mut next) = pending.pop() {
            next.x += laid.margin_left;
            next.y += top;
            let (placed, fixed) = block_layout.layout_absolute(next, viewport);
            fragment.children.push(Fragment::Box(placed));
            pending.extend(fixed.into_iter().map(|mut p| {
                p.x -= laid.margin_left;
                p.y -= top;
                p
            }));
        }
        let height = flow_height.max(overflow_bottom(&fragment));
        let canvas_background = propagate_background(document, &mut fragment);
        PageLayout {
            root: Some(fragment),
            width,
            height: height.max(0.0),
            canvas_background,
        }
    }
}

/// The bottom of everything in `fragment` that isn't clipped: the page
/// scrolls far enough to show content overflowing its boxes, such as
/// positioned boxes below the flow.
fn overflow_bottom(fragment: &BoxFragment) -> f32 {
    let mut bottom = fragment.border_rect.bottom();
    if fragment.clip.is_some() {
        return bottom;
    }
    for child in &fragment.children {
        bottom = bottom.max(match child {
            Fragment::Box(child) => overflow_bottom(child),
            Fragment::Text(text) => text.origin.1 + text.layout.height(),
            Fragment::Marker(_) => continue,
        });
    }
    bottom
}

/// Moves the root's background, or else the body's, to the canvas, as
/// CSS 2.2 § 14.2 says.
/// The root's `overflow`, or the body's if the root's is `visible`,
/// applies to the viewport instead (CSS Overflow 3 § 3.3), so neither box
/// clips its own content for it.
fn propagate_overflow(document: &Document, styles: &Styles, root: &mut BoxFragment) {
    let root_clips = root.clip.take().is_some()
        || root
            .node
            .and_then(|node| styles.get(node))
            .is_some_and(|style| style.clips_overflow());
    if root_clips {
        return;
    }
    let Some(body) = document.body() else {
        return;
    };
    for child in &mut root.children {
        if let Fragment::Box(fragment) = child
            && fragment.node == Some(body)
        {
            fragment.clip = None;
        }
    }
}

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
