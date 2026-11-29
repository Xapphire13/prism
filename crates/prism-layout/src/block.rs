//! Block layout in normal flow: widths from the containing block, heights
//! from content, and margin collapsing.

use parley::{FontContext, LayoutContext};
use prism_css::{ComputedStyle, Edges, LengthPercentageAuto, Side};

use crate::box_tree::{BlockBox, Contents, Marker};
use crate::fragment::{BoxFragment, Fragment, MarkerFragment, MarkerKind, Rect, TextBrush};
use crate::inline::{layout_inline, layout_line};

/// Adjoining vertical margins, which collapse to the largest positive one
/// plus the most negative one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CollapsedMargin {
    positive: f32,
    negative: f32,
}

impl CollapsedMargin {
    pub(crate) fn new(margin: f32) -> Self {
        Self::default().adjoin(margin)
    }

    pub(crate) fn adjoin(self, margin: f32) -> Self {
        Self {
            positive: self.positive.max(margin),
            negative: self.negative.min(margin),
        }
    }

    pub(crate) fn adjoin_all(self, other: Self) -> Self {
        self.adjoin(other.positive).adjoin(other.negative)
    }

    pub(crate) fn resolve(self) -> f32 {
        self.positive + self.negative
    }
}

/// A laid-out block, with its border box at (0, 0) until its parent
/// places it.
pub(crate) struct LaidOut {
    pub fragment: BoxFragment,
    pub margin_left: f32,
    /// The top margin, collapsed with any first children's that adjoin it.
    pub margin_top: CollapsedMargin,
    /// The bottom margin, collapsed with any last children's that adjoin it.
    pub margin_bottom: CollapsedMargin,
    /// Whether the box is empty and its top and bottom margins adjoin, so
    /// margins collapse through it.
    pub collapses_through: bool,
}

pub(crate) struct BlockLayout<'a> {
    pub layout_cx: &'a mut LayoutContext<TextBrush>,
    pub font_cx: &'a mut FontContext,
}

impl BlockLayout<'_> {
    /// Lays out `block` in a containing block `cb_width` wide, and
    /// `cb_height` tall if that's definite.
    pub(crate) fn layout(
        &mut self,
        block: &BlockBox,
        cb_width: f32,
        cb_height: Option<f32>,
    ) -> LaidOut {
        let style = &*block.style;
        let padding = resolve_edges(style, cb_width);
        let border = Edges {
            top: style.border.top.width,
            right: style.border.right.width,
            bottom: style.border.bottom.width,
            left: style.border.left.width,
        };
        let (margin_left, content_width) = horizontal(style, cb_width, padding, border);
        let margin_vertical = |m: LengthPercentageAuto| m.resolve(cb_width).unwrap_or(0.0);
        let own_top = margin_vertical(style.margin.top);
        let own_bottom = margin_vertical(style.margin.bottom);
        let explicit_height = match style.height {
            LengthPercentageAuto::Auto => None,
            LengthPercentageAuto::Px(px) => Some(px.max(0.0)),
            LengthPercentageAuto::Percent(fraction) => cb_height.map(|h| (fraction * h).max(0.0)),
        };

        let content_x = border.left + padding.left;
        let content_y = border.top + padding.top;
        let top_adjoins = border.top == 0.0 && padding.top == 0.0;
        let bottom_adjoins =
            border.bottom == 0.0 && padding.bottom == 0.0 && explicit_height.is_none();

        let mut children = Vec::new();
        let mut margin_top = CollapsedMargin::new(own_top);
        let mut content_height;
        let mut margin_bottom = CollapsedMargin::new(own_bottom);
        let mut empty = true;

        match &block.contents {
            Contents::Inline(items) => {
                content_height = 0.0;
                if let Some(mut text) = layout_inline(
                    self.layout_cx,
                    self.font_cx,
                    style,
                    block.decorations,
                    items,
                    content_width,
                ) {
                    content_height = text.layout.height();
                    text.origin = (content_x, content_y);
                    let mut fragment = Fragment::Text(Box::new(text));
                    // Inline rects were computed relative to the layout.
                    if let Fragment::Text(text) = &mut fragment {
                        for inline in &mut text.inlines {
                            for rect in &mut inline.rects {
                                rect.rect = rect.rect.translate(content_x, content_y);
                            }
                        }
                    }
                    children.push(fragment);
                    empty = false;
                }
            }
            Contents::Blocks(blocks) => {
                let mut cursor = 0.0;
                let mut pending = CollapsedMargin::default();
                // Whether no child with content has been placed yet, so
                // children's top margins still adjoin this box's.
                let mut at_top = top_adjoins;
                for child in blocks {
                    let mut laid = self.layout(child, content_width, explicit_height);
                    let y = if laid.collapses_through {
                        if at_top {
                            margin_top = margin_top.adjoin_all(laid.margin_top);
                            0.0
                        } else {
                            pending = pending.adjoin_all(laid.margin_top);
                            cursor + pending.resolve()
                        }
                    } else if at_top {
                        margin_top = margin_top.adjoin_all(laid.margin_top);
                        at_top = false;
                        0.0
                    } else {
                        cursor + pending.adjoin_all(laid.margin_top).resolve()
                    };
                    if !laid.collapses_through {
                        cursor = y + laid.fragment.border_rect.height;
                        pending = laid.margin_bottom;
                        empty = false;
                    }
                    laid.fragment
                        .translate(content_x + laid.margin_left, content_y + y);
                    children.push(Fragment::Box(laid.fragment));
                }
                if bottom_adjoins && !empty {
                    content_height = cursor;
                    margin_bottom = margin_bottom.adjoin_all(pending);
                } else if empty {
                    content_height = 0.0;
                    margin_bottom = margin_bottom.adjoin_all(pending);
                } else {
                    content_height = cursor + pending.resolve();
                }
            }
        }

        let content_height = explicit_height.unwrap_or(content_height);
        let content_rect = Rect::new(content_x, content_y, content_width, content_height);
        let padding_rect = Rect::new(
            border.left,
            border.top,
            content_width + padding.left + padding.right,
            content_height + padding.top + padding.bottom,
        );
        let border_rect = Rect::new(
            0.0,
            0.0,
            padding_rect.width + border.left + border.right,
            padding_rect.height + border.top + border.bottom,
        );
        let collapses_through = empty
            && top_adjoins
            && bottom_adjoins
            && content_height == 0.0
            && block.marker.is_none();
        if collapses_through {
            let combined = margin_top.adjoin_all(margin_bottom);
            margin_top = combined;
            margin_bottom = combined;
        }

        let mut fragment = BoxFragment {
            node: block.node,
            border_rect,
            padding_rect,
            content_rect,
            background: style.background_color,
            border: style.border,
            children,
        };
        if let Some(marker) = &block.marker {
            let marker = self.marker(marker, style, &fragment);
            fragment.children.insert(0, Fragment::Marker(marker));
        }
        LaidOut {
            fragment,
            margin_left,
            margin_top,
            margin_bottom,
            collapses_through,
        }
    }

    /// A list item's marker, outside its content box on the first line.
    fn marker(
        &mut self,
        marker: &Marker,
        style: &ComputedStyle,
        item: &BoxFragment,
    ) -> MarkerFragment {
        let em = style.font_size;
        let content = item.content_rect;
        let baseline = item.first_baseline().unwrap_or(content.y + em * 0.9);
        let kind = match marker {
            Marker::Disc | Marker::Circle | Marker::Square => {
                let size = (em * 0.35).max(3.0);
                let rect = Rect::new(
                    content.x - em * 0.6 - size,
                    baseline - em * 0.3 - size / 2.0,
                    size,
                    size,
                );
                match marker {
                    Marker::Disc => MarkerKind::Disc(rect),
                    Marker::Circle => MarkerKind::Circle(rect),
                    _ => MarkerKind::Square(rect),
                }
            }
            Marker::Text(text) => {
                let layout = layout_line(self.layout_cx, self.font_cx, style, text);
                let line_baseline = layout
                    .lines()
                    .next()
                    .map_or(0.0, |line| line.metrics().baseline);
                MarkerKind::Text {
                    origin: (
                        content.x - em * 0.3 - layout.width(),
                        baseline - line_baseline,
                    ),
                    layout: Box::new(layout),
                }
            }
        };
        MarkerFragment {
            color: style.color,
            kind,
        }
    }
}

/// Resolves padding against the containing block's width.
fn resolve_edges(style: &ComputedStyle, cb_width: f32) -> Edges<f32> {
    let mut edges = Edges::all(0.0);
    for side in Side::ALL {
        *edges.get_mut(side) = style.padding.get(side).resolve(cb_width).max(0.0);
    }
    edges
}

/// The left margin and content width, from CSS 2.2 § 10.3.3: auto margins
/// share the space a set width leaves, centring the box.
fn horizontal(
    style: &ComputedStyle,
    cb_width: f32,
    padding: Edges<f32>,
    border: Edges<f32>,
) -> (f32, f32) {
    let left = style.margin.left.resolve(cb_width);
    let right = style.margin.right.resolve(cb_width);
    let chrome = padding.left + padding.right + border.left + border.right;
    match style.width.resolve(cb_width) {
        None => {
            let left = left.unwrap_or(0.0);
            let width = (cb_width - left - right.unwrap_or(0.0) - chrome).max(0.0);
            (left, width)
        }
        Some(width) => {
            let width = width.max(0.0);
            let remaining = cb_width - width - chrome;
            let left = match (left, right) {
                (None, None) => (remaining / 2.0).max(0.0),
                (None, Some(right)) => remaining - right,
                (Some(left), _) => left,
            };
            (left, width)
        }
    }
}
