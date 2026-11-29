//! Inline formatting contexts: styled text runs across inline elements,
//! broken into lines by Parley.

use std::borrow::Cow;

use parley::{
    Alignment, AlignmentOptions, FontContext, FontFamily, FontFamilyName, FontStyle, FontWeight,
    GenericFamily, InlineBox, InlineBoxKind, Layout, LayoutContext, LineHeight, OverflowWrap,
    PositionedLayoutItem, TextStyle, TextWrapMode, TreeBuilder, WhiteSpaceCollapse,
};
use prism_css::{BorderSide, ComputedStyle, Edges, GenericFontFamily, TextAlign, WhiteSpace};
use prism_dom::NodeId;

use crate::box_tree::InlineItem;
use crate::fragment::{InlineFragment, InlineRect, Rect, TextBrush, TextDecorations, TextFragment};

/// An inline element's box metrics, resolved to px.
struct Span {
    node: NodeId,
    parent: Option<usize>,
    style_background: prism_css::Color,
    border: Edges<BorderSide>,
    padding: Edges<f32>,
    margin_left: f32,
    margin_right: f32,
}

impl Span {
    fn is_visible(&self) -> bool {
        !self.style_background.is_transparent()
            || prism_css::Side::ALL
                .iter()
                .any(|&side| self.border.get(side).width > 0.0)
    }

    fn start_width(&self) -> f32 {
        self.margin_left + self.border.left.width + self.padding.left
    }

    fn end_width(&self) -> f32 {
        self.margin_right + self.border.right.width + self.padding.right
    }
}

/// Lays out `items` in a block `width` wide whose style is `container`,
/// with text drawn with the block's `decorations`. Returns `None` if
/// there's nothing to show, such as only collapsed white space.
pub(crate) fn layout_inline(
    layout_cx: &mut LayoutContext<TextBrush>,
    font_cx: &mut FontContext,
    container: &ComputedStyle,
    decorations: TextDecorations,
    items: &[InlineItem],
    width: f32,
) -> Option<TextFragment> {
    let root = text_style(container, None, decorations);
    let mut builder = layout_cx.tree_builder(font_cx, 1.0, true, &root);
    let mut spans = Vec::new();
    push_items(&mut builder, items, None, decorations, &mut spans, width);
    let (mut layout, text) = builder.build();
    if text.is_empty() {
        return None;
    }
    layout.set_alignment(
        match container.text_align {
            TextAlign::Left => Alignment::Left,
            TextAlign::Right => Alignment::Right,
            TextAlign::Center => Alignment::Center,
            TextAlign::Justify => Alignment::Justify,
        },
        AlignmentOptions::default(),
    );
    layout.break_all_lines(Some(width));
    let inlines = inline_fragments(&layout, &spans);
    Some(TextFragment {
        origin: (0.0, 0.0),
        layout,
        inlines,
        spans: spans.iter().map(|span| span.node).collect(),
    })
}

/// Lays out one line of `text` in `style`, unwrapped, e.g. for a list
/// marker.
pub(crate) fn layout_line(
    layout_cx: &mut LayoutContext<TextBrush>,
    font_cx: &mut FontContext,
    style: &ComputedStyle,
    text: &str,
) -> Layout<TextBrush> {
    let root = TextStyle {
        white_space_collapse: WhiteSpaceCollapse::Preserve,
        text_wrap_mode: TextWrapMode::NoWrap,
        ..text_style(style, None, TextDecorations::NONE)
    };
    let mut builder = layout_cx.tree_builder(font_cx, 1.0, true, &root);
    builder.push_text(text);
    let (mut layout, _) = builder.build();
    layout.break_all_lines(None);
    layout
}

/// The `InlineBox` id for the start or end edge of span `index`.
fn edge_id(index: usize, end: bool) -> u64 {
    ((index as u64) << 1) | u64::from(end)
}

/// Pushes `items` inside span `parent` (or the block, if `None`), whose
/// text is drawn with `decorations`.
fn push_items(
    builder: &mut TreeBuilder<TextBrush>,
    items: &[InlineItem],
    parent: Option<usize>,
    decorations: TextDecorations,
    spans: &mut Vec<Span>,
    containing_width: f32,
) {
    for item in items {
        match item {
            InlineItem::Text(text) => builder.push_text(text),
            InlineItem::LineBreak(style) => {
                builder.push_style_span(TextStyle {
                    white_space_collapse: WhiteSpaceCollapse::Preserve,
                    ..text_style(style, parent.map(|p| p as u32), decorations)
                });
                builder.push_text("\n");
                builder.pop_style_span();
            }
            InlineItem::Span {
                node,
                style,
                decorations: span_decorations,
                children,
            } => {
                let resolve = |lp: prism_css::LengthPercentage| lp.resolve(containing_width);
                let margin =
                    |m: prism_css::LengthPercentageAuto| m.resolve(containing_width).unwrap_or(0.0);
                let index = spans.len();
                spans.push(Span {
                    node: *node,
                    parent,
                    style_background: style.background_color,
                    border: style.border,
                    padding: Edges {
                        top: resolve(style.padding.top),
                        right: resolve(style.padding.right),
                        bottom: resolve(style.padding.bottom),
                        left: resolve(style.padding.left),
                    },
                    margin_left: margin(style.margin.left),
                    margin_right: margin(style.margin.right),
                });
                builder.push_style_span(text_style(style, Some(index as u32), *span_decorations));
                let start = spans[index].start_width();
                if start > 0.0 {
                    builder.push_inline_box(edge_box(edge_id(index, false), start));
                }
                push_items(
                    builder,
                    children,
                    Some(index),
                    *span_decorations,
                    spans,
                    containing_width,
                );
                let end = spans[index].end_width();
                if end > 0.0 {
                    builder.push_inline_box(edge_box(edge_id(index, true), end));
                }
                builder.pop_style_span();
            }
        }
    }
}

fn edge_box(id: u64, width: f32) -> InlineBox {
    InlineBox {
        id,
        kind: InlineBoxKind::InFlow,
        index: 0,
        width,
        height: 0.0,
        baseline: None,
        vertical_align: Default::default(),
    }
}

/// Parley's style for text in `style`, inside span `span`, drawn with
/// `decorations`.
fn text_style(
    style: &ComputedStyle,
    span: Option<u32>,
    decorations: TextDecorations,
) -> TextStyle<'static, 'static, TextBrush> {
    let families: Vec<FontFamilyName<'static>> = style
        .font_family
        .iter()
        .map(|family| match family {
            prism_css::FontFamily::Named(name) => FontFamilyName::Named(Cow::Owned(name.clone())),
            prism_css::FontFamily::Generic(generic) => FontFamilyName::Generic(match generic {
                GenericFontFamily::Serif => GenericFamily::Serif,
                GenericFontFamily::SansSerif => GenericFamily::SansSerif,
                GenericFontFamily::Monospace => GenericFamily::Monospace,
                GenericFontFamily::Cursive => GenericFamily::Cursive,
                GenericFontFamily::Fantasy => GenericFamily::Fantasy,
                GenericFontFamily::SystemUi => GenericFamily::SystemUi,
                GenericFontFamily::Emoji => GenericFamily::Emoji,
                GenericFontFamily::Math => GenericFamily::Math,
            }),
        })
        .collect();
    let (white_space_collapse, text_wrap_mode) = match style.white_space {
        WhiteSpace::Normal => (WhiteSpaceCollapse::Collapse, TextWrapMode::Wrap),
        WhiteSpace::Nowrap => (WhiteSpaceCollapse::Collapse, TextWrapMode::NoWrap),
        WhiteSpace::Pre => (WhiteSpaceCollapse::Preserve, TextWrapMode::NoWrap),
        WhiteSpace::PreWrap => (WhiteSpaceCollapse::Preserve, TextWrapMode::Wrap),
        WhiteSpace::PreLine => (WhiteSpaceCollapse::PreserveBreaks, TextWrapMode::Wrap),
    };
    TextStyle {
        font_family: FontFamily::List(Cow::Owned(families)),
        font_size: style.font_size,
        font_weight: FontWeight::new(f32::from(style.font_weight.0)),
        font_style: match style.font_style {
            prism_css::FontStyle::Normal => FontStyle::Normal,
            prism_css::FontStyle::Italic => FontStyle::Italic,
            prism_css::FontStyle::Oblique => FontStyle::Oblique(None),
        },
        brush: TextBrush {
            color: style.color,
            decorations,
            span,
        },
        line_height: match style.line_height {
            prism_css::LineHeight::Normal => LineHeight::MetricsRelative(1.0),
            prism_css::LineHeight::Number(factor) => LineHeight::FontSizeRelative(factor),
            prism_css::LineHeight::Px(px) => LineHeight::Absolute(px),
        },
        white_space_collapse,
        text_wrap_mode,
        overflow_wrap: OverflowWrap::Normal,
        ..TextStyle::default()
    }
}

/// Where a visible span reaches on one line.
#[derive(Clone, Copy)]
struct LineExtent {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    start_edge: Option<f32>,
    end_edge: Option<f32>,
}

/// The boxes of inline elements that draw something, one per line.
fn inline_fragments(layout: &Layout<TextBrush>, spans: &[Span]) -> Vec<InlineFragment> {
    if !spans.iter().any(Span::is_visible) {
        return Vec::new();
    }
    let ancestors = |mut index: Option<usize>| {
        std::iter::from_fn(move || {
            let current = index?;
            index = spans[current].parent;
            Some(current)
        })
    };
    let mut fragments: Vec<Option<InlineFragment>> = spans
        .iter()
        .map(|span| {
            span.is_visible().then(|| InlineFragment {
                node: span.node,
                background: span.style_background,
                border: span.border,
                rects: Vec::new(),
            })
        })
        .collect();

    for line in layout.lines() {
        let metrics = line.metrics();
        let mut extents: Vec<Option<LineExtent>> = vec![None; spans.len()];
        for item in line.items() {
            match item {
                PositionedLayoutItem::GlyphRun(run) => {
                    let span = run.style().brush.span.map(|s| s as usize);
                    let font = run.run().font_metrics();
                    let vertical = (run.baseline() - font.ascent, run.baseline() + font.descent);
                    let (left, right) = (run.offset(), run.offset() + run.advance());
                    for index in ancestors(span) {
                        extend(&mut extents, index, left, right, Some(vertical));
                    }
                }
                PositionedLayoutItem::InlineBox(edge) => {
                    let index = (edge.id >> 1) as usize;
                    let end = edge.id & 1 == 1;
                    for ancestor in ancestors(Some(index)) {
                        extend(&mut extents, ancestor, edge.x, edge.x + edge.width, None);
                    }
                    let extent = extents[index].as_mut().expect("just extended");
                    if end {
                        extent.end_edge = Some(edge.x + edge.width - spans[index].margin_right);
                    } else {
                        extent.start_edge = Some(edge.x + spans[index].margin_left);
                    }
                }
            }
        }

        for (index, extent) in extents.into_iter().enumerate() {
            let (Some(extent), Some(fragment)) = (extent, fragments[index].as_mut()) else {
                continue;
            };
            let span = &spans[index];
            // A line with only an edge box has no glyphs to size it by.
            let (top, bottom) = if extent.top <= extent.bottom {
                (extent.top, extent.bottom)
            } else {
                (
                    metrics.content_block_min_coord,
                    metrics.content_block_max_coord,
                )
            };
            let left = extent.start_edge.unwrap_or(extent.left);
            let right = extent.end_edge.unwrap_or(extent.right);
            let top = top - span.padding.top - span.border.top.width;
            let bottom = bottom + span.padding.bottom + span.border.bottom.width;
            fragment.rects.push(InlineRect {
                rect: Rect::new(left, top, (right - left).max(0.0), bottom - top),
                first: fragment.rects.is_empty(),
                last: false,
            });
        }
    }
    let mut fragments: Vec<InlineFragment> = fragments.into_iter().flatten().collect();
    for fragment in &mut fragments {
        if let Some(last) = fragment.rects.last_mut() {
            last.last = true;
        }
    }
    fragments
}

/// Widens span `index`'s extent on a line to cover `left..right`, and
/// `vertical` if given.
fn extend(
    extents: &mut [Option<LineExtent>],
    index: usize,
    left: f32,
    right: f32,
    vertical: Option<(f32, f32)>,
) {
    let (top, bottom) = vertical.unwrap_or((f32::MAX, f32::MIN));
    let extent = extents[index].get_or_insert(LineExtent {
        left,
        right,
        top,
        bottom,
        start_edge: None,
        end_edge: None,
    });
    extent.left = extent.left.min(left);
    extent.right = extent.right.max(right);
    extent.top = extent.top.min(top);
    extent.bottom = extent.bottom.max(bottom);
}
