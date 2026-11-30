//! Block layout in normal flow (widths from the containing block, heights
//! from content, and margin collapsing), relative offsets, and absolutely
//! positioned boxes.

use parley::{FontContext, LayoutContext};
use prism_css::{BoxSizing, ComputedStyle, Edges, LengthPercentageAuto, Position, Side};

use crate::box_tree::{BlockBox, Contents, Control, InlineItem, Marker};
use crate::fragment::ControlMark;
use prism_css::Appearance;

/// The room a drop-down list leaves at its end for its arrow.
const SELECT_ARROW_SPACE: f32 = 16.0;
use crate::flex::FlexContainer;
use crate::floats::Floats;
use crate::fragment::{BoxFragment, Fragment, MarkerFragment, MarkerKind, Rect, TextBrush};
use crate::inline::{
    AtomicSize, FloatSize, LineContext, inline_content_widths, layout_inline, layout_line,
    relative_offset,
};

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

/// An absolutely positioned box waiting for its containing block to be
/// laid out, with its static position: where its margin box's top-left
/// would have been in normal flow.
pub(crate) struct Pending<'b, 'a> {
    pub block: &'b BlockBox<'a>,
    pub x: f32,
    pub y: f32,
}

impl Pending<'_, '_> {
    pub(crate) fn translate(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
    }
}

/// An atomic inline, laid out with its border box at its margins' top-left
/// corner, so at the top-left of its margin box, ready for its line.
struct LaidAtomic<'b, 'a> {
    laid: LaidOut<'b, 'a>,
    size: AtomicSize,
}

/// A laid-out block, with its border box at (0, 0) until its parent
/// places it.
pub(crate) struct LaidOut<'b, 'a> {
    pub fragment: BoxFragment,
    pub margin_left: f32,
    /// The top margin, collapsed with any first children's that adjoin it.
    pub margin_top: CollapsedMargin,
    /// The bottom margin, collapsed with any last children's that adjoin it.
    pub margin_bottom: CollapsedMargin,
    /// Whether the box is empty and its top and bottom margins adjoin, so
    /// margins collapse through it.
    pub collapses_through: bool,
    /// Absolutely positioned descendants whose containing block is further
    /// out, with static positions relative to this box's border box.
    pub out_of_flow: Vec<Pending<'b, 'a>>,
}

pub(crate) struct BlockLayout<'a> {
    pub layout_cx: &'a mut LayoutContext<TextBrush>,
    pub font_cx: &'a mut FontContext,
    pub images: &'a dyn crate::Images,
    /// The floats of the block formatting context being laid out.
    pub floats: Floats,
    /// Where the next box laid out has its border box's top-left, in that
    /// formatting context. Set before laying out each child, from where
    /// it's expected to go.
    pub origin: (f32, f32),
    /// Set to lay the next box out as a formatting context of its own,
    /// whatever its style, as flex items are; cleared as it's used.
    pub independent: bool,
}

impl BlockLayout<'_> {
    /// Lays out the in-flow `block` in a containing block `cb_width` wide,
    /// and `cb_height` tall if that's definite.
    pub(crate) fn layout<'b, 'a>(
        &mut self,
        block: &'b BlockBox<'a>,
        cb_width: f32,
        cb_height: Option<f32>,
    ) -> LaidOut<'b, 'a> {
        let style = &*block.style;
        let padding = resolve_edges(style, cb_width);
        let border = border_widths(style);
        let natural = self.natural_size(block, cb_width, cb_height);
        let (margin_left, content_width) =
            horizontal(style, cb_width, padding, border, natural.map(|(w, _)| w));
        let height = natural.and_then(|(_, h)| h);
        self.layout_sized(
            block,
            content_width,
            margin_left,
            cb_width,
            cb_height,
            height,
        )
    }

    /// The content size of a replaced element or form control, where it
    /// sizes itself: its width, and its height if it gives one. `None` for
    /// other boxes, which are sized by their containing block and content.
    pub(crate) fn natural_size(
        &mut self,
        block: &BlockBox,
        cb_width: f32,
        cb_height: Option<f32>,
    ) -> Option<(f32, Option<f32>)> {
        if let Some((width, height)) = self.replaced_size(block, cb_width, cb_height) {
            return Some((width, Some(height)));
        }
        let control = block.control.as_ref()?;
        let style = &*block.style;
        let sizing = Sizing::new(style, resolve_edges(style, cb_width), border_widths(style));
        let line_height = style
            .line_height
            .resolve(style.font_size)
            .unwrap_or(style.font_size * 1.2);
        let (width, height) = match control {
            Control::TextField { size } => (self.char_width(style) * *size as f32, None),
            Control::Select { labels } => {
                let widest = labels
                    .iter()
                    .map(|label| layout_line(self.layout_cx, self.font_cx, style, label).width())
                    .fold(0.0, f32::max);
                let arrow = if style.appearance == Appearance::Auto {
                    SELECT_ARROW_SPACE
                } else {
                    0.0
                };
                (widest + arrow, None)
            }
            Control::TextArea { cols, rows } => (
                self.char_width(style) * *cols as f32,
                Some(line_height * *rows as f32),
            ),
            Control::InputButton
            | Control::Button
            | Control::Checkbox { .. }
            | Control::Radio { .. } => return None,
        };
        let width = sizing
            .width(cb_width)
            .unwrap_or_else(|| sizing.clamp_width(width, cb_width));
        let height = match sizing.height(cb_height) {
            Some(_) => None,
            None => height.map(|h| sizing.clamp_height(h, cb_height)),
        };
        Some((sizing.clamp_width(width, cb_width), height))
    }

    /// The width of a character in `style`'s font, for sizing fields by
    /// their `size` and `cols`.
    fn char_width(&mut self, style: &ComputedStyle) -> f32 {
        layout_line(self.layout_cx, self.font_cx, style, "0").width()
    }

    /// The content size of a replaced element, from its own size where its
    /// `width` or `height` is `auto`: its image's natural size, scaled to
    /// keep its aspect ratio when the other is set. An image that hasn't
    /// loaded has no size. `None` for other boxes.
    fn replaced_size(
        &self,
        block: &BlockBox,
        cb_width: f32,
        cb_height: Option<f32>,
    ) -> Option<(f32, f32)> {
        let Contents::Replaced(replaced) = &block.contents else {
            return None;
        };
        let style = &*block.style;
        let sizing = Sizing::new(style, resolve_edges(style, cb_width), border_widths(style));
        let natural = replaced
            .image
            .as_ref()
            .and_then(|url| self.images.natural_size(url));
        let ratio = natural
            .filter(|&(w, h)| w > 0.0 && h > 0.0)
            .map(|(w, h)| w / h);
        let (width, height) = match (sizing.width(cb_width), sizing.height(cb_height)) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, ratio.map_or(natural.map_or(0.0, |n| n.1), |r| w / r)),
            (None, Some(h)) => (ratio.map_or(natural.map_or(0.0, |n| n.0), |r| h * r), h),
            (None, None) => natural.unwrap_or((0.0, 0.0)),
        };
        Some((
            sizing.clamp_width(width, cb_width),
            sizing.clamp_height(height, cb_height),
        ))
    }

    /// Lays out `block` with a content box `content_width` wide, in a
    /// containing block `cb_width` wide and maybe `cb_height` tall. Its
    /// height is `height` if given, else its own or its content's.
    fn layout_sized<'b, 'a>(
        &mut self,
        block: &'b BlockBox<'a>,
        content_width: f32,
        margin_left: f32,
        cb_width: f32,
        cb_height: Option<f32>,
        height: Option<f32>,
    ) -> LaidOut<'b, 'a> {
        let style = &*block.style;
        let padding = resolve_edges(style, cb_width);
        let border = border_widths(style);
        let margin_vertical = |m: LengthPercentageAuto| m.resolve(cb_width).unwrap_or(0.0);
        let own_top = margin_vertical(style.margin.top);
        let own_bottom = margin_vertical(style.margin.bottom);
        let sizing = Sizing::new(style, padding, border);
        let explicit_height = height
            .or_else(|| sizing.height(cb_height))
            .map(|h| sizing.clamp_height(h, cb_height));

        let content_x = border.left + padding.left;
        let content_y = border.top + padding.top;
        // A box that starts a block formatting context keeps its children's
        // margins and floats inside it.
        let contains_margins =
            establishes_formatting_context(style) || std::mem::take(&mut self.independent);
        let new_context = contains_margins || block.is_float();
        let outer_floats = new_context.then(|| std::mem::take(&mut self.floats));
        let origin = if new_context { (0.0, 0.0) } else { self.origin };
        let content_origin = (origin.0 + content_x, origin.1 + content_y);
        let top_adjoins = border.top == 0.0 && padding.top == 0.0 && !contains_margins;
        let bottom_adjoins = border.bottom == 0.0
            && padding.bottom == 0.0
            && explicit_height.is_none()
            && !contains_margins;

        let mut children = Vec::new();
        let mut margin_top = CollapsedMargin::new(own_top);
        let mut content_height;
        let mut margin_bottom = CollapsedMargin::new(own_bottom);
        let mut empty = true;
        let mut out_of_flow = Vec::new();

        // A multi-column box lays its content out a column wide, then
        // splits it into columns.
        let columns = (style.is_multicol() && !matches!(block.contents, Contents::Replaced(_)))
            .then(|| Columns::new(style, content_width));
        let flow_width = columns.map_or(content_width, |c| c.width);
        match &block.contents {
            Contents::Inline(items) => {
                let content_width = flow_width;
                content_height = 0.0;
                let mut atomics = Vec::new();
                self.layout_atomics(items, content_width, &mut atomics);
                let sizes: Vec<AtomicSize> = atomics.iter().map(|a| a.size).collect();
                let mut inline_floats = Vec::new();
                self.layout_inline_floats(items, content_width, &mut inline_floats);
                let float_sizes: Vec<FloatSize> = inline_floats
                    .iter()
                    .map(|(_, size, (side, clear))| FloatSize {
                        side: *side,
                        clear: *clear,
                        width: size.width,
                        height: size.height,
                    })
                    .collect();
                let inline = layout_inline(
                    self.layout_cx,
                    self.font_cx,
                    style,
                    block.decorations,
                    items,
                    LineContext {
                        atomics: &sizes,
                        floats: &mut self.floats,
                        origin: content_origin,
                        float_sizes: &float_sizes,
                    },
                    content_width,
                );
                let mut inline_floats: Vec<Option<_>> =
                    inline_floats.into_iter().map(Some).collect();
                for (index, x, y) in inline.floats {
                    let Some((mut laid, _, _)) = inline_floats[index].take() else {
                        continue;
                    };
                    let (dx, dy) = (content_x + x, content_y + y);
                    laid.fragment.translate(dx, dy);
                    out_of_flow.extend(laid.out_of_flow.into_iter().map(|mut p| {
                        p.translate(dx, dy);
                        p
                    }));
                    children.push(Fragment::Box(laid.fragment));
                }
                out_of_flow.extend(inline.out_of_flow.into_iter().map(|(block, x, y)| Pending {
                    block,
                    x: content_x + x,
                    y: content_y + y,
                }));
                let mut atomics: Vec<Option<LaidAtomic>> = atomics.into_iter().map(Some).collect();
                let mut placed = Vec::new();
                for (index, x, y) in inline.atomics {
                    let Some(mut atomic) = atomics[index].take() else {
                        continue;
                    };
                    let (dx, dy) = (content_x + x, content_y + y);
                    atomic.laid.fragment.translate(dx, dy);
                    out_of_flow.extend(atomic.laid.out_of_flow.into_iter().map(|mut p| {
                        p.translate(dx, dy);
                        p
                    }));
                    placed.push(Fragment::Box(atomic.laid.fragment));
                }
                if let Some(mut text) = inline.text {
                    content_height = text.layout.height();
                    text.origin = (content_x, content_y);
                    // Lines that overflow a box clipping them end in "…".
                    if style.text_overflow == prism_css::TextOverflow::Ellipsis
                        && style.overflow_x.clips()
                    {
                        let lines: Vec<usize> = text
                            .layout
                            .lines()
                            .enumerate()
                            .filter(|(_, line)| {
                                let metrics = line.metrics();
                                metrics.offset + metrics.advance > content_width + 0.5
                            })
                            .map(|(index, _)| index)
                            .collect();
                        if !lines.is_empty() {
                            text.ellipsis = Some(Box::new(crate::fragment::Ellipsis {
                                lines,
                                end: content_width,
                                layout: layout_line(self.layout_cx, self.font_cx, style, "…"),
                            }));
                        }
                    }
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
                children.extend(placed);
            }
            Contents::Replaced(_) => {
                // Sized by `height`, which replaced elements always get.
                content_height = 0.0;
                empty = false;
            }
            Contents::Blocks(items) if style.is_flex_container() => {
                let limit = |v: LengthPercentageAuto| {
                    v.resolve_definite(cb_height)
                        .map(|v| sizing.content(v, sizing.chrome_y))
                };
                let container = FlexContainer {
                    style,
                    width: content_width,
                    height: explicit_height,
                    min_height: limit(style.min_height),
                    max_height: limit(style.max_height),
                };
                let flex = self.layout_flex(&container, items);
                content_height = flex.content_height;
                empty = flex.children.is_empty();
                for mut child in flex.children {
                    child.translate(content_x, content_y);
                    children.push(child);
                }
                out_of_flow.extend(flex.out_of_flow.into_iter().map(|mut p| {
                    p.translate(content_x, content_y);
                    p
                }));
            }
            Contents::Blocks(blocks) => {
                let content_width = flow_width;
                let mut cursor = 0.0;
                let mut pending = CollapsedMargin::default();
                // Whether no child with content has been placed yet, so
                // children's top margins still adjoin this box's.
                let mut at_top = top_adjoins;
                for child in blocks {
                    if child.is_float() {
                        let (mut laid, size) = self.shrink_to_fit(child, content_width);
                        let line = if at_top {
                            0.0
                        } else {
                            cursor + pending.resolve()
                        };
                        let (x, y) = self.floats.place(
                            child.style.float,
                            child.style.clear,
                            size.width,
                            size.height,
                            content_origin.1 + line,
                            content_origin.0,
                            content_origin.0 + content_width,
                        );
                        let (dx, dy) = (x - origin.0, y - origin.1);
                        laid.fragment.translate(dx, dy);
                        out_of_flow.extend(laid.out_of_flow.into_iter().map(|mut p| {
                            p.translate(dx, dy);
                            p
                        }));
                        children.push(Fragment::Box(laid.fragment));
                        continue;
                    }
                    if child.is_out_of_flow() {
                        let y = if at_top {
                            0.0
                        } else {
                            cursor + pending.resolve()
                        };
                        out_of_flow.push(Pending {
                            block: child,
                            x: content_x,
                            y: content_y + y,
                        });
                        continue;
                    }
                    // Where the child is expected to go, for its lines to flow
                    // around floats: its top margin collapses with what's
                    // pending, and `clear` moves it below floats.
                    let own_margin =
                        |m: LengthPercentageAuto| m.resolve(content_width).unwrap_or(0.0);
                    let mut expected = if at_top {
                        0.0
                    } else {
                        cursor
                            + pending
                                .adjoin_all(leading_margin(child, content_width))
                                .resolve()
                    };
                    let cleared = (child.style.clear != prism_css::Clear::None)
                        .then(|| self.floats.clearance(child.style.clear))
                        .flatten()
                        .map(|bottom| bottom - content_origin.1);
                    if let Some(cleared) = cleared {
                        expected = expected.max(cleared);
                    }
                    // A box that starts its own formatting context goes beside
                    // floats, not under them.
                    let mut moved_down = None;
                    // It moves down past floats until it fits beside them.
                    let (cb, shift) = if establishes_formatting_context(&child.style)
                        && !self.floats.is_empty()
                    {
                        let needed = self.contribution(child).0;
                        let start_y = expected;
                        let fit = loop {
                            let y = content_origin.1 + expected;
                            let (start, end) = self.floats.band(
                                y,
                                1.0,
                                content_origin.0,
                                content_origin.0 + content_width,
                            );
                            let full = end - start >= content_width - 0.01;
                            if full || end - start >= needed {
                                break (end - start, start - content_origin.0);
                            }
                            match self.floats.next_edge_below(y) {
                                Some(edge) => expected = edge - content_origin.1,
                                None => break (content_width, 0.0),
                            }
                        };
                        if expected > start_y {
                            moved_down = Some(expected);
                        }
                        fit
                    } else {
                        (content_width, 0.0)
                    };
                    self.origin = (
                        content_origin.0 + shift + own_margin(child.style.margin.left),
                        content_origin.1 + expected,
                    );
                    let mut laid = self.layout(child, cb, explicit_height);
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
                    // Clearance puts the child below the floats, whatever its
                    // margins.
                    // Moving down past floats is clearance too.
                    let cleared = match (cleared, moved_down) {
                        (Some(a), Some(b)) => Some(a.max(b)),
                        (a, b) => a.or(b),
                    };
                    let mut has_clearance = false;
                    let y = match cleared {
                        Some(cleared) if cleared > y => {
                            at_top = false;
                            has_clearance = true;
                            cleared
                        }
                        _ => y,
                    };
                    // A box with clearance doesn't let margins collapse
                    // through it, even when it's empty.
                    if !laid.collapses_through || has_clearance {
                        cursor = y + laid.fragment.border_rect.height;
                        pending = laid.margin_bottom;
                        empty = false;
                    }
                    let (dx, dy) = (content_x + shift + laid.margin_left, content_y + y);
                    laid.fragment.translate(dx, dy);
                    out_of_flow.extend(laid.out_of_flow.into_iter().map(|mut p| {
                        p.translate(dx, dy);
                        p
                    }));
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

        if let Some(columns) = columns
            && columns.count > 1
        {
            content_height = split_into_columns(&mut children, columns, content_y);
        }
        // A formatting context's root is tall enough to hold its floats.
        if let Some(outer) = outer_floats {
            if let Some(bottom) = self.floats.bottom() {
                content_height = content_height.max(bottom - content_y);
            }
            self.floats = outer;
        }
        // A one-line control is a line tall even with nothing in it.
        if block.control.as_ref().is_some_and(Control::centres_content)
            && !matches!(block.control, Some(Control::Button))
        {
            content_height =
                content_height.max(layout_line(self.layout_cx, self.font_cx, style, "0").height());
        }
        let natural_height = content_height;
        let content_height =
            explicit_height.unwrap_or_else(|| sizing.clamp_height(content_height, cb_height));
        // A field or button centres its line down its height.
        if block.control.as_ref().is_some_and(Control::centres_content)
            && content_height > natural_height
        {
            let dy = (content_height - natural_height) / 2.0;
            for child in &mut children {
                child.translate(0.0, dy);
            }
        }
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
            position: style.position,
            z_index: style.z_index,
            opacity: style.opacity,
            visible: style.visibility.is_visible(),
            clip: style.clips_overflow().then_some(padding_rect),
            background_layers: crate::fragment::BackgroundLayers::of(style),
            corners: (!style
                .border_radius
                .iter()
                .all(prism_css::CornerRadius::is_zero))
            .then(|| Box::new(style.border_radius)),
            shadows: (!style.box_shadow.is_empty()).then(|| style.box_shadow.clone()),
            filter: (!style.filter.is_empty()).then(|| style.filter.clone()),
            control: match block.control {
                _ if style.appearance != Appearance::Auto => None,
                Some(Control::Select { .. }) => Some(ControlMark::SelectArrow),
                Some(Control::Checkbox { checked }) => Some(ControlMark::Checkbox { checked }),
                Some(Control::Radio { checked }) => Some(ControlMark::Radio { checked }),
                _ => None,
            }
            .map(|mark| (mark, style.color)),
            image: match &block.contents {
                Contents::Replaced(replaced) => replaced.image.clone().map(Box::new),
                _ => None,
            },
        };
        if let Some(marker) = &block.marker {
            let marker = self.marker(marker, style, &fragment);
            fragment.children.insert(0, Fragment::Marker(marker));
        }
        // A positioned box is the containing block of the absolutely
        // positioned boxes inside it; fixed ones wait for the viewport.
        if style.position.is_positioned() {
            let (inside, outside): (Vec<_>, Vec<_>) = out_of_flow
                .into_iter()
                .partition(|p| p.block.style.position != Position::Fixed);
            out_of_flow = outside;
            for pending in inside {
                let (laid, fixed) = self.layout_absolute(pending, padding_rect);
                fragment.children.push(Fragment::Box(laid));
                out_of_flow.extend(fixed);
            }
        }
        let (dx, dy) = relative_offset(style, cb_width, cb_height);
        if (dx, dy) != (0.0, 0.0) {
            fragment.translate(dx, dy);
            for pending in &mut out_of_flow {
                pending.translate(dx, dy);
            }
        }
        LaidOut {
            fragment,
            margin_left,
            margin_top,
            margin_bottom,
            collapses_through,
            out_of_flow,
        }
    }

    /// Lays out `block` as a formatting context of its own, with a content
    /// box `width` wide, and `height` tall if given, in a containing block
    /// `cb_width` wide and maybe `cb_height` tall, with its border box's
    /// top-left at (0, 0). Its margins are left to the caller.
    pub(crate) fn layout_independent<'b, 'a>(
        &mut self,
        block: &'b BlockBox<'a>,
        width: f32,
        cb_width: f32,
        cb_height: Option<f32>,
        height: Option<f32>,
    ) -> LaidOut<'b, 'a> {
        self.independent = true;
        let laid = self.layout_sized(block, width, 0.0, cb_width, cb_height, height);
        self.independent = false;
        laid
    }

    /// Lays out the absolutely positioned `pending` against the containing
    /// block `cb`, a padding box in the coordinates its static position is
    /// in, as CSS 2.2 §§ 10.3.7 and 10.6.4 say. Returns its fragment, placed,
    /// and the fixed boxes inside it, which wait for the viewport.
    pub(crate) fn layout_absolute<'b, 'a>(
        &mut self,
        pending: Pending<'b, 'a>,
        cb: Rect,
    ) -> (BoxFragment, Vec<Pending<'b, 'a>>) {
        let block = pending.block;
        let style = &*block.style;
        let padding = resolve_edges(style, cb.width);
        let border = border_widths(style);
        let chrome_x = padding.left + padding.right + border.left + border.right;
        let chrome_y = padding.top + padding.bottom + border.top + border.bottom;
        let margin = |m: LengthPercentageAuto| m.resolve(cb.width);
        let (margin_left, margin_right) = (margin(style.margin.left), margin(style.margin.right));
        let (margin_top, margin_bottom) = (margin(style.margin.top), margin(style.margin.bottom));
        let inset_x = |v: LengthPercentageAuto| v.resolve(cb.width);
        let inset_y = |v: LengthPercentageAuto| v.resolve(cb.height);
        let (left, right) = (inset_x(style.inset.left), inset_x(style.inset.right));
        let (top, bottom) = (inset_y(style.inset.top), inset_y(style.inset.bottom));
        let static_left = pending.x - cb.x;
        let static_top = pending.y - cb.y;

        // Across.
        let sizing = Sizing::new(style, padding, border);
        let natural = self.natural_size(block, cb.width, Some(cb.height));
        let width = natural.map(|(w, _)| w).or_else(|| {
            sizing
                .width(cb.width)
                .map(|w| sizing.clamp_width(w, cb.width))
        });
        let width_set = width.is_some() && !style.inset.left.is_auto();
        let (ml, mr) = (margin_left.unwrap_or(0.0), margin_right.unwrap_or(0.0));
        let (left, width) = match width {
            None => {
                let mut shrink_to_fit = |available: f32| {
                    let (min, max) = self.intrinsic_widths(block);
                    sizing.clamp_width(max.min(available.max(min)), cb.width)
                };
                match (left, right) {
                    (None, None) => {
                        let available = cb.width - static_left - ml - mr - chrome_x;
                        (static_left, shrink_to_fit(available))
                    }
                    (None, Some(right)) => {
                        let width = shrink_to_fit(cb.width - right - ml - mr - chrome_x);
                        (cb.width - right - width - chrome_x - ml - mr, width)
                    }
                    (Some(left), None) => {
                        (left, shrink_to_fit(cb.width - left - ml - mr - chrome_x))
                    }
                    (Some(left), Some(right)) => (
                        left,
                        sizing.clamp_width(
                            (cb.width - left - right - ml - mr - chrome_x).max(0.0),
                            cb.width,
                        ),
                    ),
                }
            }
            Some(width) => match (left, right) {
                (None, None) => (static_left, width),
                (None, Some(right)) => (cb.width - right - width - chrome_x - ml - mr, width),
                (Some(left), _) => (left, width),
            },
        };
        // With both insets and the width set, auto margins take up what's
        // left: shared, centring the box, or all on one side.
        let ml = match (right, width_set) {
            (Some(right), true) => {
                let remaining = cb.width - left - right - width - chrome_x;
                match (margin_left, margin_right) {
                    (None, None) => (remaining / 2.0).max(0.0),
                    (None, Some(mr)) => remaining - mr,
                    _ => ml,
                }
            }
            _ => ml,
        };

        // Down: with both insets set and no height, the box fills between.
        let (mt, mb) = (margin_top.unwrap_or(0.0), margin_bottom.unwrap_or(0.0));
        let stretch = match (top, bottom, sizing.height(Some(cb.height))) {
            (Some(top), Some(bottom), None) => {
                Some((cb.height - top - bottom - mt - mb - chrome_y).max(0.0))
            }
            _ => None,
        };
        let stretch = natural.and_then(|(_, h)| h).or(stretch);
        let mut laid = self.layout_sized(block, width, 0.0, cb.width, Some(cb.height), stretch);
        let height = laid.fragment.border_rect.height;
        let top = match (top, bottom) {
            (Some(top), _) => top,
            (None, Some(bottom)) => cb.height - bottom - height - mt - mb,
            (None, None) => static_top,
        };
        let (dx, dy) = (cb.x + left + ml, cb.y + top + mt);
        laid.fragment.translate(dx, dy);
        for pending in &mut laid.out_of_flow {
            pending.translate(dx, dy);
        }
        (laid.fragment, laid.out_of_flow)
    }

    /// The min-content and max-content widths of `block`'s content box.
    pub(crate) fn intrinsic_widths(&mut self, block: &BlockBox) -> (f32, f32) {
        match &block.contents {
            Contents::Inline(_) if let Some((width, _)) = self.natural_size(block, 0.0, None) => {
                (width, width)
            }
            Contents::Inline(items) => {
                // Inline-blocks at their narrowest for the min-content
                // width, and at their widest for the max-content width.
                let mut narrowest = Vec::new();
                let mut widest = Vec::new();
                self.atomic_contributions(items, &mut narrowest, &mut widest);
                let (min, _) = inline_content_widths(
                    self.layout_cx,
                    self.font_cx,
                    &block.style,
                    items,
                    &narrowest,
                );
                let (_, max) = inline_content_widths(
                    self.layout_cx,
                    self.font_cx,
                    &block.style,
                    items,
                    &widest,
                );
                (min, max)
            }
            Contents::Replaced(_) => {
                let width = self.natural_size(block, 0.0, None).map_or(0.0, |(w, _)| w);
                (width, width)
            }
            Contents::Blocks(items) if block.style.is_flex_container() => {
                // A row's items sit side by side, so their widths add up,
                // unless they can wrap; a column's are as wide as the
                // widest.
                let style = &*block.style;
                let gap = match style.column_gap {
                    LengthPercentageAuto::Px(px) => px.max(0.0),
                    _ => 0.0,
                };
                let (mut min, mut max, mut count) = (0.0f32, 0.0f32, 0);
                let row = style.flex_direction.is_row();
                let wraps = style.flex_wrap != prism_css::FlexWrap::NoWrap;
                for item in items.iter().filter(|item| !item.is_out_of_flow()) {
                    let (item_min, item_max) = self.contribution(item);
                    count += 1;
                    if row {
                        min = if wraps {
                            min.max(item_min)
                        } else {
                            min + item_min
                        };
                        max += item_max;
                    } else {
                        min = min.max(item_min);
                        max = max.max(item_max);
                    }
                }
                if row && count > 1 {
                    let gaps = gap * (count - 1) as f32;
                    max += gaps;
                    if !wraps {
                        min += gaps;
                    }
                }
                (min, max)
            }
            Contents::Blocks(blocks) => {
                let (mut min, mut max) = (0.0f32, 0.0f32);
                for child in blocks.iter().filter(|child| !child.is_out_of_flow()) {
                    let (child_min, child_max) = self.contribution(child);
                    min = min.max(child_min);
                    max = max.max(child_max);
                }
                (min, max)
            }
        }
    }

    /// Lays out `block` at its own width or else shrunk to fit a containing
    /// block `cb_width` wide, as inline-blocks and floats are, with its
    /// margin box's top-left at (0, 0). Returns it, and its margin box's
    /// size and baseline.
    fn shrink_to_fit<'b, 'a>(
        &mut self,
        block: &'b BlockBox<'a>,
        cb_width: f32,
    ) -> (LaidOut<'b, 'a>, AtomicSize) {
        let style = &*block.style;
        let margin = |m: LengthPercentageAuto| m.resolve(cb_width).unwrap_or(0.0);
        let (ml, mr) = (margin(style.margin.left), margin(style.margin.right));
        let (mt, mb) = (margin(style.margin.top), margin(style.margin.bottom));
        let padding = resolve_edges(style, cb_width);
        let border = border_widths(style);
        let chrome = padding.left + padding.right + border.left + border.right;
        let sizing = Sizing::new(style, padding, border);
        let natural = self.natural_size(block, cb_width, None);
        let width = match natural.map(|(w, _)| w).or_else(|| sizing.width(cb_width)) {
            Some(width) => width,
            None => {
                let (min, max) = self.intrinsic_widths(block);
                max.min((cb_width - ml - mr - chrome).max(min))
            }
        };
        let width = sizing.clamp_width(width, cb_width);
        let height = natural.and_then(|(_, h)| h);
        let mut laid = self.layout_sized(block, width, ml, cb_width, None, height);
        let fragment = &laid.fragment;
        // A box that clips its content has its baseline at its bottom margin
        // edge, as does one with no lines; a form control's baseline is its
        // text's, though it clips.
        let baseline = (!style.clips_overflow() || block.control.is_some())
            .then(|| fragment.last_baseline())
            .flatten()
            .map(|baseline| mt + baseline);
        let size = AtomicSize {
            width: ml + fragment.border_rect.width + mr,
            height: mt + fragment.border_rect.height + mb,
            baseline,
            vertical_align: style.vertical_align,
        };
        laid.fragment.translate(ml, mt);
        for pending in &mut laid.out_of_flow {
            pending.translate(ml, mt);
        }
        (laid, size)
    }

    /// Lays out the floats in `items`, in tree order, shrunk to fit a line
    /// box `cb_width` wide.
    fn layout_inline_floats<'b, 'a>(
        &mut self,
        items: &'b [InlineItem<'a>],
        cb_width: f32,
        out: &mut Vec<(
            LaidOut<'b, 'a>,
            AtomicSize,
            (prism_css::Float, prism_css::Clear),
        )>,
    ) {
        for item in items {
            match item {
                InlineItem::Span { children, .. } => {
                    self.layout_inline_floats(children, cb_width, out);
                }
                InlineItem::Float(block) => {
                    let (laid, size) = self.shrink_to_fit(block, cb_width);
                    out.push((laid, size, (block.style.float, block.style.clear)));
                }
                _ => {}
            }
        }
    }

    /// Lays out the atomic inlines in `items`, in tree order, in a line box
    /// `cb_width` wide: each at its own width, or else shrunk to fit.
    fn layout_atomics<'b, 'a>(
        &mut self,
        items: &'b [InlineItem<'a>],
        cb_width: f32,
        out: &mut Vec<LaidAtomic<'b, 'a>>,
    ) {
        for item in items {
            match item {
                InlineItem::Span { children, .. } => self.layout_atomics(children, cb_width, out),
                InlineItem::Atomic(block) => {
                    let (laid, size) = self.shrink_to_fit(block, cb_width);
                    out.push(LaidAtomic { laid, size });
                }
                _ => {}
            }
        }
    }

    /// The min-content and max-content contributions of the atomic inlines
    /// in `items`, as sizes for measuring a line's content widths.
    fn atomic_contributions(
        &mut self,
        items: &[InlineItem],
        narrowest: &mut Vec<AtomicSize>,
        widest: &mut Vec<AtomicSize>,
    ) {
        let size = |width| AtomicSize {
            width,
            height: 0.0,
            baseline: None,
            vertical_align: Default::default(),
        };
        for item in items {
            match item {
                InlineItem::Span { children, .. } => {
                    self.atomic_contributions(children, narrowest, widest);
                }
                InlineItem::Atomic(block) => {
                    let (min, max) = self.contribution(block);
                    narrowest.push(size(min));
                    widest.push(size(max));
                }
                _ => {}
            }
        }
    }

    /// What `block` adds to its container's min-content and max-content
    /// widths: its margin box at its own widths. Percentages count as zero.
    fn contribution(&mut self, block: &BlockBox) -> (f32, f32) {
        let style = &*block.style;
        let fixed = |m: LengthPercentageAuto| match m {
            LengthPercentageAuto::Px(px) => px,
            _ => 0.0,
        };
        let padding = resolve_edges(style, 0.0);
        let border = border_widths(style);
        let outer = fixed(style.margin.left)
            + fixed(style.margin.right)
            + padding.left
            + padding.right
            + border.left
            + border.right;
        let sizing = Sizing::new(style, padding, border);
        let (min, max) = match style.width.fixed() {
            Some(width) => {
                let width = sizing.content(width, sizing.chrome_x);
                (width, width)
            }
            None => self.intrinsic_widths(block),
        };
        // Only fixed limits count: percentages of an unknown width don't.
        let limit = |v: LengthPercentageAuto| v.fixed().map(|v| sizing.content(v, sizing.chrome_x));
        let clamp = |w: f32| {
            let w = limit(style.max_width).map_or(w, |max| w.min(max));
            limit(style.min_width).map_or(w, |min| w.max(min))
        };
        (clamp(min) + outer, clamp(max) + outer)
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

/// A box's `width`, `height` and their limits, as content-box sizes in
/// px: `box-sizing: border-box` sizes include padding and borders, which
/// come out here.
pub(crate) struct Sizing<'s> {
    style: &'s ComputedStyle,
    pub chrome_x: f32,
    pub chrome_y: f32,
}

impl<'s> Sizing<'s> {
    pub(crate) fn new(style: &'s ComputedStyle, padding: Edges<f32>, border: Edges<f32>) -> Self {
        Self {
            style,
            chrome_x: padding.left + padding.right + border.left + border.right,
            chrome_y: padding.top + padding.bottom + border.top + border.bottom,
        }
    }

    pub(crate) fn content(&self, size: f32, chrome: f32) -> f32 {
        match self.style.box_sizing {
            BoxSizing::ContentBox => size.max(0.0),
            BoxSizing::BorderBox => (size - chrome).max(0.0),
        }
    }

    /// The content width `width` asks for, or `None` for `auto`, before
    /// the limits.
    pub(crate) fn width(&self, cb_width: f32) -> Option<f32> {
        let width = self.style.width.resolve(cb_width)?;
        Some(self.content(width, self.chrome_x))
    }

    /// `width` within `min-width` and `max-width`.
    pub(crate) fn clamp_width(&self, width: f32, cb_width: f32) -> f32 {
        let limit =
            |v: LengthPercentageAuto| v.resolve(cb_width).map(|v| self.content(v, self.chrome_x));
        let mut width = width;
        if let Some(max) = limit(self.style.max_width) {
            width = width.min(max);
        }
        if let Some(min) = limit(self.style.min_width) {
            width = width.max(min);
        }
        width
    }

    /// The content height `height` asks for, or `None` for `auto` or a
    /// percentage of an indefinite height.
    pub(crate) fn height(&self, cb_height: Option<f32>) -> Option<f32> {
        let height = self.style.height.resolve_definite(cb_height)?;
        Some(self.content(height, self.chrome_y))
    }

    /// `height` within `min-height` and `max-height`; percentages of an
    /// indefinite height don't limit.
    pub(crate) fn clamp_height(&self, height: f32, cb_height: Option<f32>) -> f32 {
        let limit = |v: LengthPercentageAuto| {
            v.resolve_definite(cb_height)
                .map(|v| self.content(v, self.chrome_y))
        };
        let mut height = height;
        if let Some(max) = limit(self.style.max_height) {
            height = height.min(max);
        }
        if let Some(min) = limit(self.style.min_height) {
            height = height.max(min);
        }
        height
    }
}

/// The top margin `block` is expected to have once collapsed with the
/// top margins of its first in-flow descendants, as far as they adjoin:
/// through no border, padding or new formatting context, and past empty
/// boxes that margins collapse through. Used to guess where a box goes
/// before it's laid out, for floats beside it.
fn leading_margin(block: &BlockBox, cb_width: f32) -> CollapsedMargin {
    let style = &*block.style;
    let margin = |m: LengthPercentageAuto| m.resolve(cb_width).unwrap_or(0.0);
    let mut collapsed = CollapsedMargin::new(margin(style.margin.top));
    let padding_top = style.padding.top.resolve(cb_width);
    if style.border.top.width != 0.0 || padding_top != 0.0 || establishes_formatting_context(style)
    {
        return collapsed;
    }
    let Contents::Blocks(children) = &block.contents else {
        return collapsed;
    };
    let width = cb_width;
    for child in children
        .iter()
        .filter(|c| !c.is_out_of_flow() && !c.is_float())
    {
        collapsed = collapsed.adjoin_all(leading_margin(child, width));
        if !is_plainly_empty(child) {
            break;
        }
        // Margins collapse through an empty box: its bottom margin too.
        collapsed = collapsed.adjoin(margin(child.style.margin.bottom));
    }
    collapsed
}

/// Whether `block` is empty with nothing to stop margins collapsing
/// through it: no content, height, border or padding.
fn is_plainly_empty(block: &BlockBox) -> bool {
    let style = &*block.style;
    let empty = match &block.contents {
        Contents::Inline(items) => items.iter().all(|item| {
            matches!(item, InlineItem::OutOfFlow(_))
                || crate::box_tree::is_collapsible_space(item, style.white_space)
        }),
        Contents::Blocks(children) => children
            .iter()
            .all(|c| c.is_out_of_flow() || c.is_float() || is_plainly_empty(c)),
        Contents::Replaced(_) => false,
    };
    empty
        && block.marker.is_none()
        && style.height.is_auto()
        && style.min_height.is_auto()
        && prism_css::Side::ALL.iter().all(|&side| {
            style.border.get(side).width == 0.0
                && style.padding.get(side).resolve(0.0) == 0.0
                && !style.padding.get(side).has_percent()
        })
}

/// How a multi-column box divides its width: how many columns, how wide,
/// and the gap between them.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Columns {
    count: usize,
    width: f32,
    gap: f32,
}

impl Columns {
    /// The columns of a box with `style` and a content box `available`
    /// wide, as CSS Multi-column Layout § 3.4 works them out.
    fn new(style: &ComputedStyle, available: f32) -> Self {
        let gap = style
            .column_gap
            .resolve(available)
            .unwrap_or(style.font_size)
            .max(0.0);
        let count = match (style.column_width.resolve(available), style.column_count) {
            (Some(width), count) => {
                let fit = ((available + gap) / (width.max(1.0) + gap))
                    .floor()
                    .max(1.0) as usize;
                count.map_or(fit, |count| fit.min(count as usize))
            }
            (None, Some(count)) => count as usize,
            (None, None) => 1,
        }
        .max(1);
        let width = ((available - gap * (count - 1) as f32) / count as f32).max(0.0);
        Self { count, width, gap }
    }
}

/// Splits `children`, laid out in one column, into `columns`, with each
/// column as short as it can be: breaks go between lines of inline
/// content, or between block boxes. Returns the columns' height.
fn split_into_columns(children: &mut [Fragment], columns: Columns, content_y: f32) -> f32 {
    let inline = children.iter().any(|c| matches!(c, Fragment::Text(_)));
    // The pieces that can't be split, top to bottom.
    let mut pieces: Vec<(f32, f32)> = Vec::new();
    for child in children.iter() {
        match child {
            Fragment::Text(text) => {
                for line in text.layout.lines() {
                    let metrics = line.metrics();
                    pieces.push((
                        text.origin.1 + metrics.block_min_coord,
                        text.origin.1 + metrics.block_max_coord,
                    ));
                }
            }
            Fragment::Box(fragment) if !inline && !fragment.position.is_out_of_flow() => {
                pieces.push((fragment.border_rect.y, fragment.border_rect.bottom()));
            }
            _ => {}
        }
    }
    let Some(&(first, _)) = pieces.first() else {
        return 0.0;
    };
    let last = pieces.iter().map(|p| p.1).fold(first, f32::max);
    // Where each column starts, at a given height.
    let starts = |height: f32| {
        let mut starts = vec![first];
        for &(top, bottom) in &pieces {
            let start = *starts.last().expect("one at least");
            if bottom - start > height + 0.01 && top > start {
                starts.push(top);
            }
        }
        starts
    };
    // The shortest height that fits in the columns there are.
    let tallest = pieces.iter().map(|(t, b)| b - t).fold(0.0, f32::max);
    let (mut low, mut high) = (tallest, (last - first).max(tallest));
    if starts(low).len() <= columns.count {
        high = low;
    } else {
        for _ in 0..30 {
            let mid = (low + high) / 2.0;
            if starts(mid).len() <= columns.count {
                high = mid;
            } else {
                low = mid;
            }
        }
    }
    let starts = starts(high);
    // How far something at `y` moves: into the column it falls in.
    let shift = |y: f32| {
        let column = starts
            .iter()
            .rposition(|&start| start <= y + 0.01)
            .unwrap_or(0);
        (
            column as f32 * (columns.width + columns.gap),
            first - starts[column],
        )
    };
    for child in children.iter_mut() {
        match child {
            Fragment::Text(text) => {
                let tops: Vec<f32> = text
                    .layout
                    .lines()
                    .map(|line| text.origin.1 + line.metrics().block_min_coord)
                    .collect();
                let mut shifts: Vec<(usize, f32, f32)> = Vec::new();
                for (index, &top) in tops.iter().enumerate() {
                    let (dx, dy) = shift(top);
                    if shifts.last().is_none_or(|&(_, x, y)| (x, y) != (dx, dy)) {
                        shifts.push((index, dx, dy));
                    }
                }
                text.line_shifts = shifts;
                for inline in &mut text.inlines {
                    for piece in &mut inline.rects {
                        let (dx, dy) = shift(piece.rect.y + piece.rect.height / 2.0);
                        piece.rect = piece.rect.translate(dx, dy);
                    }
                }
            }
            Fragment::Box(fragment) => {
                let rect = fragment.border_rect;
                // Inline boxes go with their line; blocks go by their top.
                let y = if inline {
                    rect.y + rect.height / 2.0
                } else {
                    rect.y
                };
                let (dx, dy) = shift(y);
                fragment.translate(dx, dy);
            }
            Fragment::Marker(_) => {}
        }
    }
    // The tallest column's content.
    let height = pieces
        .iter()
        .map(|&(top, bottom)| {
            let start = starts[starts.iter().rposition(|&s| s <= top + 0.01).unwrap_or(0)];
            bottom - start
        })
        .fold(0.0, f32::max);
    height + (first - content_y)
}

/// Whether a block box starts a new block formatting context (CSS 2.2
/// § 9.4.1), so its children's margins don't collapse with its own:
/// absolutely positioned boxes, inline-blocks, and boxes that clip their
/// overflow.
fn establishes_formatting_context(style: &ComputedStyle) -> bool {
    style.position.is_out_of_flow()
        || style.clips_overflow()
        || style.display == prism_css::Display::InlineBlock
        || style.is_flex_container()
        || style.is_multicol()
}

/// The widths of a box's borders.
pub(crate) fn border_widths(style: &ComputedStyle) -> Edges<f32> {
    Edges {
        top: style.border.top.width,
        right: style.border.right.width,
        bottom: style.border.bottom.width,
        left: style.border.left.width,
    }
}

/// Resolves padding against the containing block's width.
pub(crate) fn resolve_edges(style: &ComputedStyle, cb_width: f32) -> Edges<f32> {
    let mut edges = Edges::all(0.0);
    for side in Side::ALL {
        *edges.get_mut(side) = style.padding.get(side).resolve(cb_width).max(0.0);
    }
    edges
}

/// The left margin and content width, from CSS 2.2 § 10.3.3: auto margins
/// share the space a set width leaves, centring the box.
///
/// `width` is a replaced element's used width, which stands in for `width`.
fn horizontal(
    style: &ComputedStyle,
    cb_width: f32,
    padding: Edges<f32>,
    border: Edges<f32>,
    width: Option<f32>,
) -> (f32, f32) {
    let sizing = Sizing::new(style, padding, border);
    let left = style.margin.left.resolve(cb_width);
    let right = style.margin.right.resolve(cb_width);
    let chrome = sizing.chrome_x;
    // An auto width fills the line; the limits can turn it into a set one,
    // which auto margins then centre.
    let width = match width.or_else(|| sizing.width(cb_width)) {
        Some(width) => Some(sizing.clamp_width(width, cb_width)),
        None => {
            let fill = (cb_width - left.unwrap_or(0.0) - right.unwrap_or(0.0) - chrome).max(0.0);
            let clamped = sizing.clamp_width(fill, cb_width);
            if clamped == fill {
                return (left.unwrap_or(0.0), fill);
            }
            Some(clamped)
        }
    };
    let width = width.unwrap_or(0.0);
    let remaining = cb_width - width - chrome;
    let left = match (left, right) {
        (None, None) => (remaining / 2.0).max(0.0),
        (None, Some(right)) => remaining - right,
        (Some(left), _) => left,
    };
    (left, width)
}
