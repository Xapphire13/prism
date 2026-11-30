//! Flex layout: a flex container's items laid out along a main axis,
//! growing and shrinking to fill it, wrapped into lines and aligned, as
//! CSS Flexible Box Layout 1 § 9 says.
//!
//! The container is laid out as a block, which calls [`layout_flex`] for
//! its content. Positions here are relative to the container's content
//! box; sizes are content-box sizes ("inner") unless they say they're
//! outer (margin box) or border-box sizes.
//!
//! [`layout_flex`]: BlockLayout::layout_flex

use prism_css::{Align, ComputedStyle, FlexBasis, FlexWrap, LengthPercentageAuto};

use crate::block::{BlockLayout, LaidOut, Pending, Sizing, border_widths, resolve_edges};
use crate::box_tree::{BlockBox, Contents};
use crate::fragment::Fragment;

/// A flex container, as its items see it.
pub(crate) struct FlexContainer<'s> {
    pub style: &'s ComputedStyle,
    /// The width of its content box.
    pub width: f32,
    /// The height of its content box, if that's definite.
    pub height: Option<f32>,
    /// Its `min-height` and `max-height`, as content heights; `None` for
    /// no limit.
    pub min_height: Option<f32>,
    pub max_height: Option<f32>,
}

/// What laying out a flex container's content gives.
pub(crate) struct FlexOut<'b, 'a> {
    /// The items, placed relative to the content box, in the order they
    /// paint: `order` first, then document order.
    pub children: Vec<Fragment>,
    /// The content height the items need.
    pub content_height: f32,
    pub out_of_flow: Vec<Pending<'b, 'a>>,
}

/// The two axes of a flex container: the main axis, along which items are
/// laid out, and the cross axis, across it.
#[derive(Clone, Copy)]
struct Axes {
    /// Whether the main axis is horizontal (`row`).
    row: bool,
    /// Whether items go from the main axis's end (`*-reverse`).
    reversed: bool,
    /// Whether lines stack from the cross axis's end (`wrap-reverse`).
    wrap_reversed: bool,
}

/// One flex item and what's been worked out about it.
struct Item<'b, 'a> {
    block: &'b BlockBox<'a>,
    /// Margins in flow terms: main start, main end, cross start, cross
    /// end. `None` for `auto`.
    margins: [Option<f32>; 4],
    /// Padding and borders along the main and cross axes.
    chrome_main: f32,
    chrome_cross: f32,
    /// The main size's limits, as content sizes.
    min_main: f32,
    max_main: f32,
    /// The flex base size and the hypothetical main size (the base size
    /// within the limits), as content sizes.
    base: f32,
    hypothetical: f32,
    /// The main size flexing settles on.
    target: f32,
    frozen: bool,
    /// The item laid out at its main size, with its border-box cross size
    /// and, for row containers, its first baseline below its border box's
    /// top.
    laid: Option<LaidOut<'b, 'a>>,
    cross: f32,
    baseline: Option<f32>,
    /// Where it ends up: its margin box's offsets along the main and cross
    /// axes, before reversing.
    main_offset: f32,
    cross_offset: f32,
}

impl Item<'_, '_> {
    fn margin_main(&self) -> f32 {
        self.margins[0].unwrap_or(0.0) + self.margins[1].unwrap_or(0.0)
    }

    fn margin_cross(&self) -> f32 {
        self.margins[2].unwrap_or(0.0) + self.margins[3].unwrap_or(0.0)
    }

    /// The outer (margin-box) size along the main axis for content size
    /// `inner`.
    fn outer_main(&self, inner: f32) -> f32 {
        inner + self.chrome_main + self.margin_main()
    }

    fn outer_cross(&self) -> f32 {
        self.cross + self.margin_cross()
    }
}

/// A line of items, by index into the items.
struct Line {
    items: std::ops::Range<usize>,
    /// Its cross size, and where it starts along the cross axis.
    cross: f32,
    offset: f32,
    /// The furthest any baseline-aligned item's baseline is below its
    /// margin box's cross start.
    baseline: f32,
}

impl BlockLayout<'_> {
    /// Lays out the flex `items` of a flex container, the in-flow ones as
    /// flex items and the out-of-flow ones as boxes to place later at the
    /// content box's start.
    pub(crate) fn layout_flex<'b, 'a>(
        &mut self,
        container: &FlexContainer,
        children: &'b [BlockBox<'a>],
    ) -> FlexOut<'b, 'a> {
        let style = container.style;
        let axes = Axes {
            row: style.flex_direction.is_row(),
            reversed: style.flex_direction.is_reversed(),
            wrap_reversed: style.flex_wrap == FlexWrap::WrapReverse,
        };
        let gap = |gap: LengthPercentageAuto, basis: Option<f32>| match gap {
            LengthPercentageAuto::Auto => 0.0,
            other => other.resolve_definite(basis).unwrap_or(0.0).max(0.0),
        };
        let column_gap = gap(style.column_gap, Some(container.width));
        let row_gap = gap(style.row_gap, container.height);
        let (main_gap, cross_gap) = if axes.row {
            (column_gap, row_gap)
        } else {
            (row_gap, column_gap)
        };

        let mut out_of_flow = Vec::new();
        let mut in_flow: Vec<&'b BlockBox<'a>> = Vec::new();
        for child in children {
            if child.is_out_of_flow() {
                out_of_flow.push(Pending {
                    block: child,
                    x: 0.0,
                    y: 0.0,
                });
            } else {
                in_flow.push(child);
            }
        }
        // `order` first, keeping document order among equals.
        in_flow.sort_by_key(|child| child.style.order);

        // § 9.2: the main size items fill, if it's known. A column
        // container's height is often not, and then is the items' own.
        let main_space = if axes.row {
            Some(container.width)
        } else {
            container.height
        };
        let mut items: Vec<Item> = in_flow
            .into_iter()
            .map(|block| self.flex_item(block, container, axes, main_space))
            .collect();

        // § 9.3: lines.
        let single_line = style.flex_wrap == FlexWrap::NoWrap;
        let wrap_limit = main_space
            .or_else(|| (!axes.row).then_some(container.max_height).flatten())
            .unwrap_or(f32::INFINITY);
        let mut lines: Vec<Line> = Vec::new();
        let mut start = 0;
        let mut used = 0.0;
        for (index, item) in items.iter().enumerate() {
            let outer = item.outer_main(item.hypothetical);
            let with_gap = if index > start { used + main_gap } else { used };
            if !single_line && index > start && with_gap + outer > wrap_limit + 0.01 {
                lines.push(Line::new(start..index));
                start = index;
                used = outer;
            } else {
                used = with_gap + outer;
            }
        }
        if start < items.len() || lines.is_empty() {
            lines.push(Line::new(start..items.len()));
        }

        // § 9.7: flexible lengths, line by line. The container's main size,
        // if not known, is what the items need, within its limits.
        let inner_main = main_space.unwrap_or_else(|| {
            let needed = lines
                .iter()
                .map(|line| {
                    let items = &items[line.items.clone()];
                    items
                        .iter()
                        .map(|item| item.outer_main(item.hypothetical))
                        .sum::<f32>()
                        + main_gap * items.len().saturating_sub(1) as f32
                })
                .fold(0.0, f32::max);
            clamp_option(needed, container.min_height, container.max_height)
        });
        for line in &lines {
            resolve_flexible_lengths(&mut items[line.items.clone()], inner_main, main_gap);
        }

        // § 9.4: cross sizes. Each item is laid out at its main size.
        for item in &mut items {
            self.lay_out_item(item, container, axes, None);
        }
        let inner_cross = if axes.row {
            container.height
        } else {
            Some(container.width)
        };
        for line in &mut lines {
            let line_items = &items[line.items.clone()];
            let mut ascent: f32 = 0.0;
            let mut descent: f32 = 0.0;
            let mut cross: f32 = 0.0;
            for item in line_items {
                let outer = item.outer_cross();
                match self_baseline(item, style, axes) {
                    Some(baseline) => {
                        ascent = ascent.max(baseline);
                        descent = descent.max(outer - baseline);
                    }
                    None => cross = cross.max(outer),
                }
            }
            line.baseline = ascent;
            line.cross = cross.max(ascent + descent);
        }
        // A single line fills a container of known cross size.
        if single_line && let (Some(cross), Some(line)) = (inner_cross, lines.first_mut()) {
            line.cross = cross;
        }
        let lines_cross = lines.iter().map(|line| line.cross).sum::<f32>()
            + cross_gap * lines.len().saturating_sub(1) as f32;
        // The container's cross size: known, or what its lines need, within
        // its limits for a row container's height.
        let container_cross = match inner_cross {
            Some(cross) => cross,
            None => clamp_option(lines_cross, container.min_height, container.max_height),
        };

        // § 9.4 step 15 and § 8.4: lines spread across the cross axis.
        let free = container_cross - lines_cross;
        let count = lines.len() as f32;
        let (mut position, between) = if single_line {
            (0.0, 0.0)
        } else {
            match style.align_content {
                Align::Normal | Align::Stretch if free > 0.0 => {
                    for line in &mut lines {
                        line.cross += free / count;
                    }
                    (0.0, 0.0)
                }
                // Lines are placed from the flex start, and mirrored for
                // `wrap-reverse`; `start` and `end` are the writing mode's.
                Align::FlexEnd => (free, 0.0),
                Align::Start if axes.wrap_reversed => (free, 0.0),
                Align::End if !axes.wrap_reversed => (free, 0.0),
                Align::Center => (free / 2.0, 0.0),
                Align::SpaceBetween if free > 0.0 && lines.len() > 1 => (0.0, free / (count - 1.0)),
                Align::SpaceAround if free > 0.0 => (free / count / 2.0, free / count),
                Align::SpaceEvenly if free > 0.0 => (free / (count + 1.0), free / (count + 1.0)),
                Align::SpaceAround | Align::SpaceEvenly => (free / 2.0, 0.0),
                _ => (0.0, 0.0),
            }
        };
        for line in &mut lines {
            line.offset = position;
            position += line.cross + cross_gap + between;
        }

        // § 9.4 step 11: stretched items take their line's cross size.
        for line in &lines {
            for item in &mut items[line.items.clone()] {
                if stretches(item, style, axes) {
                    let cross = (line.cross - item.margin_cross() - item.chrome_cross).max(0.0);
                    let cross = self.clamp_cross(item, container, axes, cross);
                    if (cross + item.chrome_cross - item.cross).abs() > 0.01 {
                        self.lay_out_item(item, container, axes, Some(cross));
                    }
                }
            }
        }

        // § 9.5 and § 9.6: alignment along each line, and across it.
        for line in &lines {
            let line_items = &mut items[line.items.clone()];
            justify(line_items, style, axes, inner_main, main_gap);
            for item in line_items.iter_mut() {
                item.cross_offset = line.offset + align_in_line(item, line, style, axes);
            }
        }

        // Place the items, reversing what needs it.
        let mut fragments = Vec::with_capacity(items.len());
        let mut out = FlexOut {
            children: Vec::new(),
            content_height: 0.0,
            out_of_flow,
        };
        for item in items {
            let Some(mut laid) = item.laid else {
                continue;
            };
            let border_main = item.target + item.chrome_main;
            let mut main = item.main_offset + item.margins[0].unwrap_or(0.0);
            if axes.reversed {
                main = inner_main - main - border_main;
            }
            let mut cross = item.cross_offset + item.margins[2].unwrap_or(0.0);
            if axes.wrap_reversed {
                cross = container_cross - cross - item.cross;
            }
            let (dx, dy) = if axes.row {
                (main, cross)
            } else {
                (cross, main)
            };
            laid.fragment.translate(dx, dy);
            out.out_of_flow
                .extend(laid.out_of_flow.into_iter().map(|mut p| {
                    p.translate(dx, dy);
                    p
                }));
            fragments.push(Fragment::Box(laid.fragment));
        }
        out.children = fragments;
        out.content_height = if axes.row {
            container_cross
        } else {
            inner_main
        };
        out
    }

    /// Sets an item up: its margins, chrome and limits, its flex base size
    /// and hypothetical main size (§ 9.2 step 3).
    fn flex_item<'b, 'a>(
        &mut self,
        block: &'b BlockBox<'a>,
        container: &FlexContainer,
        axes: Axes,
        main_space: Option<f32>,
    ) -> Item<'b, 'a> {
        let style = &*block.style;
        // Percentages of margins and padding are of the container's width,
        // on both axes.
        let margin = |m: LengthPercentageAuto| m.resolve(container.width);
        let padding = resolve_edges(style, container.width);
        let border = border_widths(style);
        let sizing = Sizing::new(style, padding, border);
        let m = &style.margin;
        let (margins, chrome_main, chrome_cross) = if axes.row {
            (
                [
                    margin(m.left),
                    margin(m.right),
                    margin(m.top),
                    margin(m.bottom),
                ],
                sizing.chrome_x,
                sizing.chrome_y,
            )
        } else {
            (
                [
                    margin(m.top),
                    margin(m.bottom),
                    margin(m.left),
                    margin(m.right),
                ],
                sizing.chrome_y,
                sizing.chrome_x,
            )
        };
        let mut item = Item {
            block,
            margins,
            chrome_main,
            chrome_cross,
            min_main: 0.0,
            max_main: f32::INFINITY,
            base: 0.0,
            hypothetical: 0.0,
            target: 0.0,
            frozen: false,
            laid: None,
            cross: 0.0,
            baseline: None,
            main_offset: 0.0,
            cross_offset: 0.0,
        };
        // The main size property, if it's definite.
        let main_size = if axes.row {
            sizing.width(container.width)
        } else {
            sizing.height(container.height)
        };
        let (min, max) = if axes.row {
            (style.min_width, style.max_width)
        } else {
            (style.min_height, style.max_height)
        };
        let limit = |v: LengthPercentageAuto| {
            let basis = if axes.row {
                Some(container.width)
            } else {
                container.height
            };
            v.resolve_definite(basis)
                .map(|v| sizing.content(v, chrome_main))
        };
        let max_main = limit(max).unwrap_or(f32::INFINITY);
        let mut content_main = None;

        // The flex base size.
        let base = match style.flex_basis {
            FlexBasis::Size(LengthPercentageAuto::Auto) => main_size,
            FlexBasis::Size(basis) => basis
                .resolve_definite(main_space)
                .map(|b| sizing.content(b, chrome_main)),
            FlexBasis::Content => None,
        };
        let base = match base {
            Some(base) => base,
            None => *content_main
                .get_or_insert_with(|| self.content_main_size(block, container, axes, &item)),
        };
        // The automatic minimum size: an item doesn't shrink below its
        // content (or its own size, if smaller), unless it clips.
        let min_main = match limit(min) {
            Some(min) => min,
            None if style.clips_overflow() => 0.0,
            None => {
                let content_min = if axes.row {
                    self.min_content_width(block, container)
                } else {
                    content_main
                        .unwrap_or_else(|| self.content_main_size(block, container, axes, &item))
                };
                let content_min = content_min.min(max_main);
                match main_size {
                    Some(size) => content_min.min(size),
                    None => content_min,
                }
            }
        };
        item.min_main = min_main;
        item.max_main = max_main.max(min_main);
        item.base = base;
        item.hypothetical = base.clamp(item.min_main, item.max_main);
        item
    }

    /// An item's content size along the main axis: its max-content width
    /// for a row, or its height at its width for a column.
    fn content_main_size(
        &mut self,
        block: &BlockBox,
        container: &FlexContainer,
        axes: Axes,
        item: &Item,
    ) -> f32 {
        if axes.row {
            if let Some((width, _)) = self.replaced_natural(block, container) {
                return width;
            }
            return self.intrinsic_widths(block).1;
        }
        let width = self.column_item_width(item, container);
        if let Some((natural_width, height)) = self.replaced_natural(block, container) {
            return match height {
                Some(height) if natural_width > 0.0 && block.style.height.is_auto() => {
                    height * width / natural_width
                }
                Some(height) => height,
                None => 0.0,
            };
        }
        let laid = self.flex_item_layout(block, width, container, None);
        (laid.fragment.border_rect.height - item.chrome_main).max(0.0)
    }

    /// An item's min-content width, for a row container's automatic
    /// minimum size.
    fn min_content_width(&mut self, block: &BlockBox, container: &FlexContainer) -> f32 {
        if let Some((width, _)) = self.replaced_natural(block, container) {
            return width;
        }
        self.intrinsic_widths(block).0
    }

    /// A replaced element's or form control's natural content size.
    fn replaced_natural(
        &mut self,
        block: &BlockBox,
        container: &FlexContainer,
    ) -> Option<(f32, Option<f32>)> {
        self.natural_size(block, container.width, container.height)
    }

    /// A column container's item's width: its own, stretched to a
    /// single-line container, or else shrunk to fit.
    fn column_item_width(&mut self, item: &Item, container: &FlexContainer) -> f32 {
        let block = item.block;
        let style = &*block.style;
        let padding = resolve_edges(style, container.width);
        let border = border_widths(style);
        let sizing = Sizing::new(style, padding, border);
        let available = (container.width - item.margin_cross() - item.chrome_cross).max(0.0);
        let column = Axes {
            row: false,
            reversed: false,
            wrap_reversed: false,
        };
        let width = if let Some(width) = sizing.width(container.width) {
            width
        } else if let Some((width, _)) = self.replaced_natural(block, container) {
            width
        } else if stretches(item, container.style, column)
            && container.style.flex_wrap == FlexWrap::NoWrap
        {
            // A single line's stretched items are as wide as the container
            // from the start (§ 9.8 1); on more lines they're sized to
            // their content until the lines' sizes are known.
            available
        } else {
            let (min, max) = self.intrinsic_widths(block);
            max.min(available.max(min))
        };
        sizing.clamp_width(width, container.width)
    }

    /// Lays `item` out at its main size, and at `cross` (a content size)
    /// across if given, recording its cross size and baseline.
    fn lay_out_item(
        &mut self,
        item: &mut Item,
        container: &FlexContainer,
        axes: Axes,
        cross: Option<f32>,
    ) {
        let block = item.block;
        let laid = if axes.row {
            let height = cross.or_else(|| {
                // A replaced element keeps its shape as it flexes.
                self.replaced_natural(block, container)
                    .and_then(|(width, height)| {
                        let height = height?;
                        Some(if width > 0.0 && block.style.height.is_auto() {
                            height * item.target / width
                        } else {
                            height
                        })
                    })
            });
            self.flex_item_layout(block, item.target, container, height)
        } else {
            let width = match cross {
                Some(width) => width,
                None => self.column_item_width(item, container),
            };
            self.flex_item_layout(block, width, container, Some(item.target))
        };
        let fragment = &laid.fragment;
        item.cross = if axes.row {
            fragment.border_rect.height
        } else {
            fragment.border_rect.width
        };
        item.baseline = fragment.first_baseline();
        item.laid = Some(laid);
    }

    /// Lays out a flex item `width` wide (its content box), and `height`
    /// tall if given, as the formatting context of its own that every
    /// flex item is.
    fn flex_item_layout<'b, 'a>(
        &mut self,
        block: &'b BlockBox<'a>,
        width: f32,
        container: &FlexContainer,
        height: Option<f32>,
    ) -> LaidOut<'b, 'a> {
        self.layout_independent(block, width, container.width, container.height, height)
    }

    /// `cross`, an item's content cross size, within its limits.
    fn clamp_cross(&self, item: &Item, container: &FlexContainer, axes: Axes, cross: f32) -> f32 {
        let style = &*item.block.style;
        let padding = resolve_edges(style, container.width);
        let border = border_widths(style);
        let sizing = Sizing::new(style, padding, border);
        if axes.row {
            sizing.clamp_height(cross, container.height)
        } else {
            sizing.clamp_width(cross, container.width)
        }
    }
}

impl Line {
    fn new(items: std::ops::Range<usize>) -> Self {
        Self {
            items,
            cross: 0.0,
            offset: 0.0,
            baseline: 0.0,
        }
    }
}

/// `value` within the limits that are given.
fn clamp_option(value: f32, min: Option<f32>, max: Option<f32>) -> f32 {
    let value = max.map_or(value, |max| value.min(max));
    min.map_or(value, |min| value.max(min))
}

/// An item's `align-self`, with `auto` taking the container's
/// `align-items` and `normal` meaning `stretch`.
fn align_self(item: &Item, container: &ComputedStyle) -> Align {
    let align = match item.block.style.align_self {
        Align::Auto => container.align_items,
        own => own,
    };
    match align {
        Align::Normal => Align::Stretch,
        other => other,
    }
}

/// Whether `item` stretches to its line's cross size (§ 9.4 step 11):
/// `align-self: stretch`, an `auto` cross size and no `auto` cross margins.
fn stretches(item: &Item, container: &ComputedStyle, axes: Axes) -> bool {
    let style = &*item.block.style;
    let cross_size = if axes.row { style.height } else { style.width };
    let replaced = matches!(item.block.contents, Contents::Replaced(_));
    align_self(item, container) == Align::Stretch
        && cross_size.is_auto()
        && item.margins[2].is_some()
        && item.margins[3].is_some()
        && !replaced
}

/// The baseline `item` aligns by, below its margin box's cross start, if
/// it's baseline-aligned in a row container.
fn self_baseline(item: &Item, container: &ComputedStyle, axes: Axes) -> Option<f32> {
    let aligned = matches!(
        align_self(item, container),
        Align::Baseline | Align::LastBaseline
    );
    if !axes.row || !aligned || item.margins[2].is_none() || item.margins[3].is_none() {
        return None;
    }
    // Without a baseline of its own, its border box's bottom stands in.
    let baseline = item.baseline.unwrap_or(item.cross);
    Some(item.margins[2].unwrap_or(0.0) + baseline)
}

/// Resolves the flexible lengths of a line's items (§ 9.7), setting each
/// one's target main size, to fill `inner_main` with `gap` between items.
fn resolve_flexible_lengths(items: &mut [Item], inner_main: f32, gap: f32) {
    let gaps = gap * items.len().saturating_sub(1) as f32;
    let used: f32 = items
        .iter()
        .map(|item| item.outer_main(item.hypothetical))
        .sum();
    let growing = used + gaps < inner_main;
    let factor = |item: &Item| {
        if growing {
            item.block.style.flex_grow
        } else {
            item.block.style.flex_shrink
        }
    };
    // Items that can't flex keep their hypothetical size.
    for item in items.iter_mut() {
        item.target = item.hypothetical;
        item.frozen = factor(item) == 0.0
            || (growing && item.base > item.hypothetical)
            || (!growing && item.base < item.hypothetical);
    }
    let free_space = |items: &[Item]| {
        inner_main
            - gaps
            - items
                .iter()
                .map(|item| {
                    let size = if item.frozen { item.target } else { item.base };
                    item.outer_main(size)
                })
                .sum::<f32>()
    };
    let initial_free = free_space(items);
    // Each round freezes at least one item, so this ends.
    for _ in 0..=items.len() {
        if items.iter().all(|item| item.frozen) {
            break;
        }
        let mut remaining = free_space(items);
        let factors: f32 = items.iter().filter(|item| !item.frozen).map(&factor).sum();
        // Factors adding up to less than 1 take only that share of the
        // space.
        if factors < 1.0 {
            let share = initial_free * factors;
            if share.abs() < remaining.abs() {
                remaining = share;
            }
        }
        if remaining != 0.0 && remaining.is_finite() {
            if growing {
                for item in items.iter_mut().filter(|item| !item.frozen) {
                    item.target = item.base + remaining * factor(item) / factors;
                }
            } else {
                let scaled: f32 = items
                    .iter()
                    .filter(|item| !item.frozen)
                    .map(|item| factor(item) * item.base)
                    .sum();
                for item in items.iter_mut().filter(|item| !item.frozen) {
                    item.target = if scaled > 0.0 {
                        item.base + remaining * factor(item) * item.base / scaled
                    } else {
                        item.base
                    };
                }
            }
        } else {
            for item in items.iter_mut().filter(|item| !item.frozen) {
                item.target = item.base;
            }
        }
        // Fix what breaks the items' limits, then freeze those that broke
        // them the way most did.
        let mut total = 0.0;
        let mut violations = Vec::with_capacity(items.len());
        for item in items.iter_mut() {
            if item.frozen {
                violations.push(0.0);
                continue;
            }
            let clamped = item.target.clamp(item.min_main, item.max_main).max(0.0);
            let violation = clamped - item.target;
            total += violation;
            violations.push(violation);
            item.target = clamped;
        }
        for (item, violation) in items.iter_mut().zip(violations) {
            if item.frozen {
                continue;
            }
            item.frozen = total == 0.0
                || (total > 0.0 && violation > 0.0)
                || (total < 0.0 && violation < 0.0);
        }
    }
}

/// Places a line's items along the main axis (§ 9.5): `auto` margins take
/// the free space, or else `justify-content` spreads it. Sets each item's
/// main offset, from the line's main start.
fn justify(items: &mut [Item], container: &ComputedStyle, axes: Axes, inner_main: f32, gap: f32) {
    let count = items.len();
    if count == 0 {
        return;
    }
    let used: f32 = items
        .iter()
        .map(|item| item.outer_main(item.target))
        .sum::<f32>()
        + gap * (count - 1) as f32;
    let free = inner_main - used;
    let auto_margins = items
        .iter()
        .map(|item| item.margins[..2].iter().filter(|m| m.is_none()).count())
        .sum::<usize>();
    if free > 0.0 && auto_margins > 0 {
        let share = free / auto_margins as f32;
        for item in items.iter_mut() {
            for margin in &mut item.margins[..2] {
                if margin.is_none() {
                    *margin = Some(share);
                }
            }
        }
        let mut position = 0.0;
        for item in items.iter_mut() {
            item.main_offset = position;
            position += item.outer_main(item.target) + gap;
        }
        return;
    }
    for item in items.iter_mut() {
        for margin in &mut item.margins[..2] {
            margin.get_or_insert(0.0);
        }
    }
    let n = count as f32;
    // `start`, `end`, `left` and `right` follow the writing mode, which is
    // left to right, top to bottom, rather than the flex direction.
    let (start, end) = if axes.reversed {
        (free, 0.0)
    } else {
        (0.0, free)
    };
    let (first, between) = match container.justify_content {
        Align::FlexEnd => (free, 0.0),
        Align::Center => (free / 2.0, 0.0),
        Align::Start | Align::Left => (start, 0.0),
        Align::End | Align::Right => (end, 0.0),
        Align::SpaceBetween if count > 1 && free > 0.0 => (0.0, free / (n - 1.0)),
        Align::SpaceAround if free > 0.0 => (free / n / 2.0, free / n),
        Align::SpaceEvenly if free > 0.0 => (free / (n + 1.0), free / (n + 1.0)),
        Align::SpaceAround | Align::SpaceEvenly => (free / 2.0, 0.0),
        _ => (0.0, 0.0),
    };
    let mut position = first;
    for item in items.iter_mut() {
        item.main_offset = position;
        position += item.outer_main(item.target) + gap + between;
    }
}

/// Where `item`'s margin box goes across its line (§ 9.6), from the line's
/// cross start: `auto` margins take the free space, or else `align-self`
/// places it.
fn align_in_line(item: &mut Item, line: &Line, container: &ComputedStyle, axes: Axes) -> f32 {
    let free = line.cross - item.outer_cross();
    match (item.margins[2], item.margins[3]) {
        (None, None) => {
            let share = (free / 2.0).max(0.0);
            item.margins[2] = Some(share);
            item.margins[3] = Some(share);
            return 0.0;
        }
        (None, Some(_)) => {
            item.margins[2] = Some(free.max(0.0));
            return 0.0;
        }
        (Some(_), None) => {
            item.margins[3] = Some(free.max(0.0));
            return 0.0;
        }
        _ => {}
    }
    // Offsets are from the line's flex start, and mirrored for
    // `wrap-reverse`; `start` and `end` are the writing mode's (the top
    // across a row, the left across a column), so they swap instead.
    let (flex_start, flex_end) = (0.0, free);
    let (start, end) = if axes.wrap_reversed {
        (free, 0.0)
    } else {
        (0.0, free)
    };
    match align_self(item, container) {
        Align::FlexEnd => flex_end,
        Align::End | Align::SelfEnd => end,
        Align::Center => free / 2.0,
        Align::Start | Align::SelfStart => start,
        Align::Baseline | Align::LastBaseline => match self_baseline(item, container, axes) {
            Some(baseline) => line.baseline - baseline,
            None => flex_start,
        },
        _ => flex_start,
    }
}
