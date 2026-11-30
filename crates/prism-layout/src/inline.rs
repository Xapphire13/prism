//! Inline formatting contexts: styled text runs across inline elements,
//! broken into lines by Parley.

use std::borrow::Cow;

use parley::{
    Alignment, AlignmentOptions, FontContext, FontFamily, FontFamilyName, FontStyle, FontVariation,
    FontVariations, FontWeight, GenericFamily, InlineBox, InlineBoxKind, Layout, LayoutContext,
    LineHeight, OverflowWrap, PositionedLayoutItem, TextStyle, TextWrapMode, TreeBuilder,
    WhiteSpaceCollapse,
};
use prism_css::{BorderSide, ComputedStyle, Edges, GenericFontFamily, TextAlign, WhiteSpace};
use prism_dom::NodeId;

use crate::box_tree::{BlockBox, InlineItem};
use crate::floats::Floats;
use crate::fragment::{InlineFragment, InlineRect, Rect, TextBrush, TextDecorations, TextFragment};
use parley::YieldData;
use parley::setting::Tag;

/// An inline element's box metrics, resolved to px.
struct Span {
    node: NodeId,
    parent: Option<usize>,
    style_background: prism_css::Color,
    border: Edges<BorderSide>,
    padding: Edges<f32>,
    margin_left: f32,
    margin_right: f32,
    /// How far `position: relative` moves the span's content, not counting
    /// the spans around it.
    offset: (f32, f32),
    /// `visibility: hidden`: the box takes space but isn't drawn.
    hidden: bool,
}

/// The relative offset of a box with `style` from its insets, as CSS 2.2
/// § 9.4.3 gives it: `left` wins over `right` and `top` over `bottom`.
/// Percentages are of `cb_width` across, and of `cb_height` down if that's
/// definite (else they count as `auto`).
pub(crate) fn relative_offset(
    style: &ComputedStyle,
    cb_width: f32,
    cb_height: Option<f32>,
) -> (f32, f32) {
    if style.position != prism_css::Position::Relative {
        return (0.0, 0.0);
    }
    let inset = style.inset;
    let x = match (inset.left.resolve(cb_width), inset.right.resolve(cb_width)) {
        (Some(left), _) => left,
        (None, Some(right)) => -right,
        (None, None) => 0.0,
    };
    let vertical = |v: prism_css::LengthPercentageAuto| match v {
        prism_css::LengthPercentageAuto::Percent(f) => cb_height.map(|h| f * h),
        other => other.resolve(0.0),
    };
    let y = match (vertical(inset.top), vertical(inset.bottom)) {
        (Some(top), _) => top,
        (None, Some(bottom)) => -bottom,
        (None, None) => 0.0,
    };
    (x, y)
}

/// An inline formatting context's lines, and where the out-of-flow boxes
/// in it would have been: their static positions, relative to the text's
/// top-left.
pub(crate) struct InlineLayout<'b, 'a> {
    pub text: Option<TextFragment>,
    pub out_of_flow: Vec<(&'b BlockBox<'a>, f32, f32)>,
    /// Where each atomic inline's margin box goes, by its index in the
    /// sizes given, relative to the text's top-left.
    pub atomics: Vec<(usize, f32, f32)>,
    /// Where each float's margin box goes, likewise.
    pub floats: Vec<(usize, f32, f32)>,
}

/// A float in inline content, already laid out: its margin box's size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FloatSize {
    pub side: prism_css::Float,
    pub clear: prism_css::Clear,
    pub width: f32,
    pub height: f32,
}

/// What the lines hold besides text, and where they go: the sizes of
/// their atomic inlines and floats, laid out already, the floats already
/// placed in the formatting context they flow around, and where the lines'
/// top-left is in it.
pub(crate) struct LineContext<'f> {
    pub atomics: &'f [AtomicSize],
    pub floats: &'f mut Floats,
    pub origin: (f32, f32),
    pub float_sizes: &'f [FloatSize],
}

/// The bit marking an inline box as a float.
const FLOAT: u64 = 1 << 61;

/// An atomic inline (an inline-block), already laid out: what the line
/// needs to know to place it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AtomicSize {
    /// Its margin box.
    pub width: f32,
    pub height: f32,
    /// Its baseline, from the top of its margin box, or `None` to use its
    /// bottom margin edge.
    pub baseline: Option<f32>,
    pub vertical_align: prism_css::VerticalAlign,
}

/// The color of a text field's placeholder text.
const PLACEHOLDER_COLOR: prism_css::Color = prism_css::Color::rgb(0x75, 0x75, 0x75);

/// The bit marking an inline box as an atomic inline.
const ATOMIC: u64 = 1 << 62;

/// Whether an inline box id is a span's edge, rather than a placeholder,
/// atomic inline or float.
pub(crate) fn is_edge(id: u64) -> bool {
    id & (PLACEHOLDER | ATOMIC | FLOAT) == 0
}

/// Parley's vertical alignment for a computed `vertical-align`.
fn vertical_align(align: prism_css::VerticalAlign) -> parley::VerticalAlign {
    use prism_css::VerticalAlign as V;
    match align {
        V::Baseline => parley::VerticalAlign::BASELINE,
        V::Sub => parley::VerticalAlign::SUB,
        V::Super => parley::VerticalAlign::SUPER,
        V::TextTop => parley::VerticalAlign::TEXT_TOP,
        V::TextBottom => parley::VerticalAlign::TEXT_BOTTOM,
        V::Middle => parley::VerticalAlign::MIDDLE,
        V::Top => parley::VerticalAlign::TOP,
        V::Bottom => parley::VerticalAlign::BOTTOM,
        V::Length(px) => parley::VerticalAlign::length(px),
    }
}

/// The bit marking an inline box as an out-of-flow box's placeholder,
/// rather than a span's edge.
const PLACEHOLDER: u64 = 1 << 63;

impl Span {
    fn is_visible(&self) -> bool {
        !self.hidden
            && (!self.style_background.is_transparent()
                || prism_css::Side::ALL
                    .iter()
                    .any(|&side| self.border.get(side).width > 0.0))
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
pub(crate) fn layout_inline<'b, 'a>(
    layout_cx: &mut LayoutContext<TextBrush>,
    font_cx: &mut FontContext,
    container: &ComputedStyle,
    decorations: TextDecorations,
    items: &'b [InlineItem<'a>],
    context: LineContext,
    width: f32,
) -> InlineLayout<'b, 'a> {
    let LineContext {
        atomics,
        floats,
        origin,
        float_sizes: sizes,
    } = context;
    let root = text_style(container, None, decorations);
    let mut builder = layout_cx.tree_builder(font_cx, 1.0, true, &root);
    let mut spans = Vec::new();
    let mut placeholders = Vec::new();
    Pushed {
        container,
        spans: &mut spans,
        placeholders: &mut placeholders,
        atomics,
        next_atomic: 0,
        next_float: 0,
    }
    .items(&mut builder, items, None, decorations, width);
    let (mut layout, text) = builder.build();
    if text.is_empty() {
        // Floats in otherwise empty content go where its first line would.
        let placed = sizes
            .iter()
            .enumerate()
            .map(|(index, size)| {
                let (x, y) = floats.place(
                    size.side,
                    size.clear,
                    size.width,
                    size.height,
                    origin.1,
                    origin.0,
                    origin.0 + width,
                );
                (index, x - origin.0, y - origin.1)
            })
            .collect();
        return InlineLayout {
            text: None,
            out_of_flow: placeholders
                .into_iter()
                .map(|block| (block, 0.0, 0.0))
                .collect(),
            atomics: Vec::new(),
            floats: placed,
        };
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
    let indent = container.text_indent.resolve(width);
    if indent != 0.0 {
        layout.set_text_indent(indent, parley::IndentOptions::default());
    }
    let placed_floats = if floats.is_empty() && sizes.is_empty() {
        layout.break_all_lines(Some(width));
        Vec::new()
    } else {
        let line_height = container
            .line_height
            .resolve(container.font_size)
            .unwrap_or(container.font_size * 1.2);
        break_around_floats(&mut layout, floats, origin, sizes, width, line_height)
    };
    // Each span's offset, with those of the spans around it.
    let mut span_offsets: Vec<(f32, f32)> = Vec::with_capacity(spans.len());
    for span in &spans {
        let outer = span.parent.map_or((0.0, 0.0), |p| span_offsets[p]);
        span_offsets.push((outer.0 + span.offset.0, outer.1 + span.offset.1));
    }
    let inlines = inline_fragments(&layout, &spans, &span_offsets);
    let mut out_of_flow = Vec::with_capacity(placeholders.len());
    let mut placed = Vec::with_capacity(atomics.len());
    for line in layout.lines() {
        let top = line.metrics().block_min_coord;
        for item in line.items() {
            let PositionedLayoutItem::InlineBox(inline_box) = item else {
                continue;
            };
            if inline_box.id & PLACEHOLDER != 0 {
                let index = (inline_box.id & !PLACEHOLDER) as usize;
                out_of_flow.push((placeholders[index], inline_box.x, top));
            } else if inline_box.id & ATOMIC != 0 {
                let index = (inline_box.id & !ATOMIC) as usize;
                placed.push((index, inline_box.x, inline_box.y));
            }
        }
    }
    InlineLayout {
        text: Some(TextFragment {
            origin: (0.0, 0.0),
            layout,
            inlines,
            spans: spans.iter().map(|span| span.node).collect(),
            span_offsets,
            line_shifts: Vec::new(),
            ellipsis: None,
        }),
        out_of_flow,
        atomics: placed,
        floats: placed_floats,
    }
}

/// Breaks `layout`'s lines in a box `width` wide whose top-left is at
/// `origin` in a formatting context with `floats`: each line is as wide as
/// the space beside the floats it's level with over `line_height`, the
/// height it's expected to have. The floats in the lines (`sizes`) are
/// placed as they're met. Returns where they went, relative to the box.
fn break_around_floats(
    layout: &mut Layout<TextBrush>,
    floats: &mut Floats,
    origin: (f32, f32),
    sizes: &[FloatSize],
    width: f32,
    line_height: f32,
) -> Vec<(usize, f32, f32)> {
    let (left, right) = (origin.0, origin.0 + width);
    let mut placed = Vec::new();
    let mut lines = layout.break_lines();
    lines.state_mut().set_layout_max_advance(width);
    // Fits the line at the top of the current line into the space beside
    // the floats there.
    let fit = |lines: &mut parley::BreakLines<TextBrush>, floats: &Floats| {
        let y = origin.1 + lines.state().line_y() as f32;
        // The line is narrowed by every float it's level with, over the
        // height it's expected to have.
        let (start, end) = floats.band(y, line_height, left, right);
        let state = lines.state_mut();
        state.set_line_x(start - left);
        state.set_line_max_advance(end - start);
    };
    loop {
        fit(&mut lines, floats);
        match lines.break_next() {
            None => break,
            Some(YieldData::LineBreak(_)) => {}
            // No maximum height is set, so lines are never too tall.
            Some(YieldData::MaxHeightExceeded(_)) => {}
            Some(YieldData::InlineBoxBreak(data)) => {
                let index = (data.inline_box_id & !FLOAT) as usize;
                if let Some(size) = sizes.get(index) {
                    let y = origin.1 + lines.state().line_y() as f32;
                    let (x, y) = floats.place(
                        size.side,
                        size.clear,
                        size.width,
                        size.height,
                        y,
                        left,
                        right,
                    );
                    placed.push((index, x - origin.0, y - origin.1));
                }
                // Step past the box, which takes no space in the line.
                lines.state_mut().append_inline_box_to_line(
                    data.advance,
                    f32::NEG_INFINITY,
                    f32::NEG_INFINITY,
                );
            }
        }
    }
    lines.finish();
    placed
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

/// Pushes inline items into a Parley tree, keeping track of the spans,
/// out-of-flow placeholders and atomic inlines it meets.
struct Pushed<'s, 'b, 'a> {
    /// The style of the block the items are in.
    container: &'s ComputedStyle,
    spans: &'s mut Vec<Span>,
    placeholders: &'s mut Vec<&'b BlockBox<'a>>,
    /// The sizes of the atomic inlines, in tree order.
    atomics: &'s [AtomicSize],
    next_atomic: usize,
    next_float: usize,
}

impl<'b, 'a> Pushed<'_, 'b, 'a> {
    /// Pushes `items` inside span `parent` (or the block, if `None`), whose
    /// text is drawn with `decorations`.
    fn items(
        &mut self,
        builder: &mut TreeBuilder<TextBrush>,
        items: &'b [InlineItem<'a>],
        parent: Option<usize>,
        decorations: TextDecorations,
        containing_width: f32,
    ) {
        for item in items {
            match item {
                InlineItem::Text(text) => builder.push_text(text),
                InlineItem::Placeholder(text) => {
                    let mut style =
                        text_style(self.container, parent.map(|p| p as u32), decorations);
                    style.brush.color = PLACEHOLDER_COLOR;
                    builder.push_style_span(style);
                    builder.push_text(text);
                    builder.pop_style_span();
                }
                InlineItem::OutOfFlow(block) => {
                    builder.push_inline_box(edge_box(
                        PLACEHOLDER | self.placeholders.len() as u64,
                        0.0,
                    ));
                    self.placeholders.push(block);
                }
                InlineItem::Float(_) => {
                    // Placed by the line breaker when it reaches it.
                    builder.push_inline_box(InlineBox {
                        id: FLOAT | self.next_float as u64,
                        kind: InlineBoxKind::CustomOutOfFlow,
                        index: 0,
                        width: 0.0,
                        height: 0.0,
                        baseline: None,
                        vertical_align: Default::default(),
                    });
                    self.next_float += 1;
                }
                InlineItem::Atomic(_) => {
                    let index = self.next_atomic;
                    self.next_atomic += 1;
                    let size = self.atomics.get(index).copied().unwrap_or(AtomicSize {
                        width: 0.0,
                        height: 0.0,
                        baseline: None,
                        vertical_align: Default::default(),
                    });
                    builder.push_inline_box(InlineBox {
                        id: ATOMIC | index as u64,
                        kind: InlineBoxKind::InFlow,
                        index: 0,
                        width: size.width,
                        height: size.height,
                        baseline: size.baseline,
                        vertical_align: vertical_align(size.vertical_align),
                    });
                }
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
                    let margin = |m: prism_css::LengthPercentageAuto| {
                        m.resolve(containing_width).unwrap_or(0.0)
                    };
                    let index = self.spans.len();
                    self.spans.push(Span {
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
                        offset: relative_offset(style, containing_width, None),
                        hidden: !style.visibility.is_visible(),
                    });
                    builder.push_style_span(text_style(
                        style,
                        Some(index as u32),
                        *span_decorations,
                    ));
                    let start = self.spans[index].start_width();
                    if start > 0.0 {
                        builder.push_inline_box(edge_box(edge_id(index, false), start));
                    }
                    self.items(
                        builder,
                        children,
                        Some(index),
                        *span_decorations,
                        containing_width,
                    );
                    let end = self.spans[index].end_width();
                    if end > 0.0 {
                        builder.push_inline_box(edge_box(edge_id(index, true), end));
                    }
                    builder.pop_style_span();
                }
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
            hidden: !style.visibility.is_visible(),
        },
        line_height: match style.line_height {
            prism_css::LineHeight::Normal => LineHeight::MetricsRelative(1.0),
            prism_css::LineHeight::Number(factor) => LineHeight::FontSizeRelative(factor),
            prism_css::LineHeight::Px(px) => LineHeight::Absolute(px),
        },
        white_space_collapse,
        text_wrap_mode,
        overflow_wrap: OverflowWrap::Normal,
        vertical_align: vertical_align(style.vertical_align),
        word_spacing: style.word_spacing,
        letter_spacing: style.letter_spacing,
        // `font-optical-sizing: auto`: fonts with an optical size axis use
        // the cut drawn for the size the text is set at.
        font_variations: FontVariations::List(Cow::Owned(vec![FontVariation::new(
            Tag::new(b"opsz"),
            style.font_size,
        )])),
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
fn inline_fragments(
    layout: &Layout<TextBrush>,
    spans: &[Span],
    offsets: &[(f32, f32)],
) -> Vec<InlineFragment> {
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
                PositionedLayoutItem::InlineBox(edge) if !is_edge(edge.id) => {}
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
            let (dx, dy) = offsets[index];
            fragment.rects.push(InlineRect {
                rect: Rect::new(left, top, (right - left).max(0.0), bottom - top).translate(dx, dy),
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

/// The min-content and max-content widths of `items` in a block whose
/// style is `container`: the narrowest it can be without overflowing, and
/// the width it takes without breaking lines.
///
/// `atomics` are the sizes of the atomic inlines in `items`, in tree order.
pub(crate) fn inline_content_widths(
    layout_cx: &mut LayoutContext<TextBrush>,
    font_cx: &mut FontContext,
    container: &ComputedStyle,
    items: &[InlineItem],
    atomics: &[AtomicSize],
) -> (f32, f32) {
    let root = text_style(container, None, TextDecorations::NONE);
    let mut builder = layout_cx.tree_builder(font_cx, 1.0, true, &root);
    let mut spans = Vec::new();
    let mut placeholders = Vec::new();
    Pushed {
        container,
        spans: &mut spans,
        placeholders: &mut placeholders,
        atomics,
        next_atomic: 0,
        next_float: 0,
    }
    .items(&mut builder, items, None, TextDecorations::NONE, 0.0);
    let (layout, text) = builder.build();
    if text.is_empty() {
        return (0.0, 0.0);
    }
    let widths = layout.calculate_content_widths();
    (widths.min, widths.max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_uses_the_optical_size_for_its_font_size() {
        let style = ComputedStyle {
            font_size: 14.0,
            ..ComputedStyle::default()
        };
        let text = text_style(&style, None, TextDecorations::default());
        assert_eq!(
            text.font_variations,
            FontVariations::List(Cow::Owned(vec![FontVariation::new(
                Tag::new(b"opsz"),
                14.0
            )]))
        );
    }
}
