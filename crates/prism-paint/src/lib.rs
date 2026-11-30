//! Display lists, and painting them into a Vello scene.
//!
//! [`DisplayList::build`] flattens a [`PageLayout`] into backgrounds,
//! borders, glyph runs, text decorations and list markers in paint order;
//! [`DisplayList::paint`] draws them into a [`vello::Scene`] at any
//! offset and scale.

mod background;
mod filter;
mod rounded;
mod shadow;

use fernui_core::vello::kurbo::{Affine, BezPath, Cap, Circle, Line, Point, Stroke};
use fernui_core::vello::peniko::{self, Fill};
use fernui_core::vello::{self, Scene};
use prism_css::{BackgroundImage, BoxShadow, FilterFunction};
use prism_css::{BorderSide, BorderStyle, Color, Edges, TextDecorationStyle};
use prism_dom::Url;
use prism_image::Image;
use prism_layout::parley::{FontData, GlyphRun as ParleyGlyphRun, PositionedLayoutItem};
use prism_layout::{
    BackgroundLayers, BoxFragment, Clip, ControlMark, Decoration, Layout, MarkerFragment,
    MarkerKind, PageLayout, PaintStep, Radii, Rect, TextBrush, TextFragment,
};
use std::collections::HashMap;

/// What to draw for a page, in paint order.
#[derive(Debug, Default)]
pub struct DisplayList {
    pub items: Vec<DisplayItem>,
    /// The canvas background, which the viewer paints across its whole
    /// viewport, over its default white. Transparent if the page sets none.
    pub canvas_background: Color,
}

/// One drawing operation.
#[derive(Debug)]
pub enum DisplayItem {
    FillRect {
        rect: Rect,
        color: Color,
    },
    /// `rect` with rounded corners, filled.
    FillRounded {
        rect: Rect,
        radii: Radii,
        color: Color,
    },
    /// A box's shadow. An outer shadow is drawn outside the box `clip`
    /// gives, its border box; an inset one inside it, its padding box.
    Shadow {
        clip: Clip,
        shadow: BoxShadow,
    },
    /// The borders of a box whose border box is `rect`, with corners of
    /// `radii`. `left` and `right` are false for pieces of an inline
    /// element that continue from or onto another line.
    Border {
        rect: Rect,
        sides: Edges<BorderSide>,
        left: bool,
        right: bool,
        radii: Radii,
    },
    Glyphs(GlyphRun),
    /// A text decoration line, such as an underline, whose solid form
    /// fills `rect`. Other styles draw within it, apart from a double
    /// line's second line and a wavy line's swing, which go beyond.
    TextDecoration {
        rect: Rect,
        color: Color,
        style: TextDecorationStyle,
    },
    /// Clips what follows, until the matching [`DisplayItem::Pop`], to a
    /// rectangle, perhaps with rounded corners.
    PushClip(Clip),
    /// Composites what follows, until the matching [`DisplayItem::Pop`],
    /// with this opacity.
    PushOpacity(f32),
    /// Applies filter functions to what's been drawn since the last
    /// [`DisplayItem::PushOpacity`], before the matching
    /// [`DisplayItem::Pop`] composites it.
    Filter(std::sync::Arc<[FilterFunction]>),
    Pop,
    /// A linear gradient filling `rect`, from `start` to `end`, with
    /// stops at offsets from 0 to 1 along that line.
    Gradient {
        rect: Rect,
        start: (f32, f32),
        end: (f32, f32),
        stops: Vec<(f32, Color)>,
    },
    /// An image drawn across `rect`.
    Image {
        rect: Rect,
        image: peniko::ImageBrush,
    },
    /// Straight lines joining `points`, `width` px wide with round ends.
    Polyline {
        points: Vec<(f32, f32)>,
        width: f32,
        color: Color,
    },
    /// A circle in `rect`, filled, or outlined `stroke` px wide.
    Ellipse {
        rect: Rect,
        color: Color,
        stroke: Option<f32>,
    },
}

/// Glyphs in one font, size and color, positioned on the page.
#[derive(Debug)]
pub struct GlyphRun {
    pub font: FontData,
    pub font_size: f32,
    /// The font's variation coordinates, normalized.
    pub coords: Vec<i16>,
    /// The synthetic oblique angle in degrees, for fonts without an italic.
    pub skew: Option<f32>,
    pub color: Color,
    pub glyphs: Vec<vello::Glyph>,
    /// A rectangle the glyphs' outlines fall within, on the page: the
    /// glyphs' origins, widened by the font size on every side, which
    /// covers ascenders, descenders and an oblique slant.
    pub bounds: Rect,
}

impl DisplayItem {
    /// A rectangle everything the item draws falls within, on the page.
    pub fn bounds(&self) -> Rect {
        match self {
            Self::FillRect { rect, .. }
            | Self::FillRounded { rect, .. }
            | Self::Border { rect, .. }
            | Self::Image { rect, .. }
            | Self::Gradient { rect, .. } => *rect,
            Self::Glyphs(run) => run.bounds,
            Self::Shadow { clip, shadow } if shadow.inset => clip.rect,
            Self::Shadow { clip, shadow } => outset(
                clip.rect.translate(shadow.offset_x, shadow.offset_y),
                shadow.spread.max(0.0) + shadow::blur_extent(shadow.blur),
            ),
            // A double line's second line and a wavy line's swing reach
            // past the rect by a few thicknesses at most.
            Self::TextDecoration { rect, .. } => outset(*rect, rect.height * 3.0),
            Self::Ellipse { rect, stroke, .. } => outset(*rect, stroke.unwrap_or(0.0)),
            Self::Polyline { points, width, .. } => {
                let (mut left, mut top) = (f32::INFINITY, f32::INFINITY);
                let (mut right, mut bottom) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
                for &(x, y) in points {
                    left = left.min(x);
                    right = right.max(x);
                    top = top.min(y);
                    bottom = bottom.max(y);
                }
                outset(Rect::new(left, top, right - left, bottom - top), *width)
            }
            // Layers must always pair up, so they're never left out.
            Self::PushClip(_) | Self::PushOpacity(_) | Self::Filter(_) | Self::Pop => {
                Rect::new(-1e9, -1e9, 2e9, 2e9)
            }
        }
    }
}

/// `rect` grown by `by` on every side.
pub(crate) fn outset(rect: Rect, by: f32) -> Rect {
    Rect::new(
        rect.x - by,
        rect.y - by,
        rect.width + by * 2.0,
        rect.height + by * 2.0,
    )
}

/// Whether `a` and `b` overlap, or touch.
fn overlaps(a: Rect, b: Rect) -> bool {
    a.x <= b.right() && b.x <= a.right() && a.y <= b.bottom() && b.y <= a.bottom()
}

impl DisplayList {
    /// The display list for `layout`, without images.
    pub fn build(layout: &PageLayout) -> Self {
        Self::build_with_images(layout, &|_| None)
    }

    /// The display list for `layout`, drawing the images `images` has
    /// decoded. Images it doesn't have are left out.
    pub fn build_with_images(layout: &PageLayout, images: &dyn Fn(&Url) -> Option<Image>) -> Self {
        let mut list = Self {
            items: Vec::new(),
            canvas_background: layout.canvas_background,
        };
        let mut brushes = Brushes {
            images,
            made: HashMap::new(),
        };
        for step in layout.paint_order() {
            match step {
                PaintStep::Box { fragment, .. } => {
                    list.push_box(fragment, &mut brushes);
                    if let Some((mark, color)) = fragment.control {
                        list.push_control(fragment, mark, color);
                    }
                    if let Some(url) = &fragment.image
                        && fragment.content_rect.width > 0.0
                        && fragment.content_rect.height > 0.0
                        && let Some((image, brush)) = brushes.get(url)
                    {
                        let r = fragment.content_rect;
                        let (x, y, width, height) = image.fit(r.x, r.y, r.width, r.height);
                        // Rounded corners clip the image to the content
                        // box's curve.
                        let radii = fragment.content_radii();
                        let rounded = !radii.is_zero();
                        if rounded {
                            list.items
                                .push(DisplayItem::PushClip(Clip { rect: r, radii }));
                        }
                        list.items.push(DisplayItem::Image {
                            rect: Rect::new(x, y, width, height),
                            image: brush.clone(),
                        });
                        if rounded {
                            list.items.push(DisplayItem::Pop);
                        }
                    }
                }
                PaintStep::Text { fragment, .. } => list.push_text(fragment),
                PaintStep::Marker(marker) => list.push_marker(marker),
                PaintStep::PushClip(clip) => list.items.push(DisplayItem::PushClip(clip)),
                PaintStep::PushOpacity(alpha) => list.items.push(DisplayItem::PushOpacity(alpha)),
                PaintStep::Filter(filter) => list.items.push(DisplayItem::Filter(filter.into())),
                PaintStep::Pop => list.items.push(DisplayItem::Pop),
            }
        }
        list
    }

    /// A box's background and borders; its content comes in later steps.
    fn push_box(&mut self, fragment: &BoxFragment, brushes: &mut Brushes) {
        let radii = fragment.radii();
        // Shadows listed first are on top, so are drawn last.
        let shadows = fragment.shadows.as_deref().unwrap_or_default();
        for shadow in shadows.iter().rev().filter(|shadow| !shadow.inset) {
            self.push_shadow(
                Clip {
                    rect: fragment.border_rect,
                    radii,
                },
                *shadow,
            );
        }
        if !fragment.background.is_transparent() {
            self.items.push(if radii.is_zero() {
                DisplayItem::FillRect {
                    rect: fragment.border_rect,
                    color: fragment.background,
                }
            } else {
                DisplayItem::FillRounded {
                    rect: fragment.border_rect,
                    radii,
                    color: fragment.background,
                }
            });
        }
        if let Some(layers) = &fragment.background_layers {
            self.push_background_layers(fragment, layers, radii, brushes);
        }
        for shadow in shadows.iter().rev().filter(|shadow| shadow.inset) {
            self.push_shadow(
                Clip {
                    rect: fragment.padding_rect,
                    radii: fragment.padding_radii(),
                },
                *shadow,
            );
        }
        if has_border(&fragment.border) {
            self.items.push(DisplayItem::Border {
                rect: fragment.border_rect,
                sides: fragment.border,
                left: true,
                right: true,
                radii,
            });
        }
    }

    fn push_shadow(&mut self, clip: Clip, shadow: BoxShadow) {
        if !shadow.color.is_transparent() {
            self.items.push(DisplayItem::Shadow { clip, shadow });
        }
    }

    /// Draws background image layers, bottom first, positioned in the
    /// padding box and clipped to the border box.
    fn push_background_layers(
        &mut self,
        fragment: &BoxFragment,
        layers: &BackgroundLayers,
        radii: Radii,
        brushes: &mut Brushes,
    ) {
        let area = fragment.padding_rect;
        let clip = fragment.border_rect;
        let start = self.items.len();
        for (image, position, size, repeat) in layers.layers().rev() {
            match image {
                BackgroundImage::None => {}
                BackgroundImage::Url(url) => {
                    let Some((image, brush)) = brushes.get(url) else {
                        continue;
                    };
                    let natural = (image.natural_width, image.natural_height);
                    let tile =
                        background::tile_size(size, Some(natural), (area.width, area.height));
                    for rect in background::tiles(area, clip, tile, position, repeat) {
                        let (x, y, width, height) =
                            image.fit(rect.x, rect.y, rect.width, rect.height);
                        self.items.push(DisplayItem::Image {
                            rect: Rect::new(x, y, width, height),
                            image: brush.clone(),
                        });
                    }
                }
                BackgroundImage::LinearGradient(gradient) => {
                    let tile = background::tile_size(size, None, (area.width, area.height));
                    // An all-transparent gradient (a common trick) draws
                    // nothing.
                    if gradient
                        .stops
                        .iter()
                        .all(|stop| stop.color.is_transparent())
                    {
                        continue;
                    }
                    for rect in background::tiles(area, clip, tile, position, repeat) {
                        let line = background::gradient_line(gradient, rect);
                        self.items.push(DisplayItem::Gradient {
                            rect,
                            start: line.start,
                            end: line.end,
                            stops: line.stops,
                        });
                    }
                }
            }
        }
        // Clip the layers to the border box only if they reach past it, or
        // its corners are rounded.
        let reaches_out = self.items[start..]
            .iter()
            .any(|item| !contains(clip, item.bounds()));
        if self.items.len() > start && (reaches_out || !radii.is_zero()) {
            self.items
                .insert(start, DisplayItem::PushClip(Clip { rect: clip, radii }));
            self.items.push(DisplayItem::Pop);
        }
    }

    /// What a form control draws over its box: a drop-down's arrow, or a
    /// checkbox or radio button's state.
    fn push_control(&mut self, fragment: &BoxFragment, mark: ControlMark, color: Color) {
        const CHECKED: Color = Color::rgb(0x00, 0x75, 0xff);
        let content = fragment.content_rect;
        let inner = fragment.padding_rect;
        match mark {
            ControlMark::SelectArrow => {
                // A small chevron, centred in the space left at the end.
                let cx = content.right() - 7.0;
                let cy = content.y + content.height / 2.0;
                self.items.push(DisplayItem::Polyline {
                    points: vec![
                        (cx - 3.5, cy - 1.75),
                        (cx, cy + 1.75),
                        (cx + 3.5, cy - 1.75),
                    ],
                    width: 1.25,
                    color,
                });
            }
            ControlMark::Checkbox { checked: true } => {
                self.items.push(DisplayItem::FillRect {
                    rect: fragment.border_rect,
                    color: CHECKED,
                });
                let (x, y, w, h) = (inner.x, inner.y, inner.width, inner.height);
                self.items.push(DisplayItem::Polyline {
                    points: vec![
                        (x + w * 0.22, y + h * 0.52),
                        (x + w * 0.42, y + h * 0.72),
                        (x + w * 0.78, y + h * 0.3),
                    ],
                    width: (w / 7.0).max(1.5),
                    color: Color::WHITE,
                });
            }
            ControlMark::Radio { checked: true } => {
                let inset = inner.width.min(inner.height) * 0.25;
                self.items.push(DisplayItem::Ellipse {
                    rect: Rect::new(
                        inner.x + inset,
                        inner.y + inset,
                        inner.width - inset * 2.0,
                        inner.height - inset * 2.0,
                    ),
                    color: CHECKED,
                    stroke: None,
                });
            }
            ControlMark::Checkbox { checked: false } | ControlMark::Radio { checked: false } => {}
        }
    }

    fn push_marker(&mut self, marker: &MarkerFragment) {
        {
            {
                match &marker.kind {
                    MarkerKind::Disc(rect) | MarkerKind::Square(rect) => {
                        self.items
                            .push(if matches!(marker.kind, MarkerKind::Disc(_)) {
                                DisplayItem::Ellipse {
                                    rect: *rect,
                                    color: marker.color,
                                    stroke: None,
                                }
                            } else {
                                DisplayItem::FillRect {
                                    rect: *rect,
                                    color: marker.color,
                                }
                            });
                    }
                    MarkerKind::Circle(rect) => self.items.push(DisplayItem::Ellipse {
                        rect: *rect,
                        color: marker.color,
                        stroke: Some((rect.width / 6.0).max(1.0)),
                    }),
                    MarkerKind::Text { origin, layout } => {
                        self.push_glyphs(layout, *origin, |_| (0.0, 0.0), |_| (0.0, 0.0), |_| None);
                    }
                }
            }
        }
    }

    fn push_text(&mut self, text: &TextFragment) {
        for inline in &text.inlines {
            for piece in &inline.rects {
                if !inline.background.is_transparent() {
                    self.items.push(DisplayItem::FillRect {
                        rect: piece.rect,
                        color: inline.background,
                    });
                }
                if has_border(&inline.border) {
                    self.items.push(DisplayItem::Border {
                        rect: piece.rect,
                        sides: inline.border,
                        left: piece.first,
                        right: piece.last,
                        radii: Radii::default(),
                    });
                }
            }
        }
        // `text-overflow: ellipsis` cuts overflowing lines short, leaving
        // room for the "…" before the content box's end.
        let ellipsis = text.ellipsis.as_deref();
        let cut = |line: usize| {
            let ellipsis = ellipsis.filter(|e| e.lines.contains(&line))?;
            Some(text.origin.0 + text.line_offset(line).0 + ellipsis.end - ellipsis.layout.width())
        };
        let ends = self.push_glyphs(
            &text.layout,
            text.origin,
            |span| text.offset_of(span),
            |line| text.line_offset(line),
            cut,
        );
        if let Some(ellipsis) = ellipsis {
            let lines: Vec<_> = text.layout.lines().collect();
            for (index, end) in ends {
                let (Some(line), Some(own)) = (lines.get(index), ellipsis.layout.lines().next())
                else {
                    continue;
                };
                let baseline = text.origin.1 + text.line_offset(index).1 + line.metrics().baseline;
                let origin = (end, baseline - own.metrics().baseline);
                self.push_glyphs(
                    &ellipsis.layout,
                    origin,
                    |_| (0.0, 0.0),
                    |_| (0.0, 0.0),
                    |_| None,
                );
            }
        }
    }

    /// Pushes the glyphs of `layout`, placed at `(x, y)`, with their
    /// decorations: underlines and overlines below the glyphs, and
    /// line-throughs over them, as CSS paints them.
    ///
    /// Lines `cut` gives an x for lose the glyphs reaching past it; for each
    /// such line, it returns where the glyphs kept end.
    fn push_glyphs(
        &mut self,
        layout: &Layout<TextBrush>,
        origin: (f32, f32),
        offset_of: impl Fn(Option<u32>) -> (f32, f32),
        line_offset: impl Fn(usize) -> (f32, f32),
        cut: impl Fn(usize) -> Option<f32>,
    ) -> Vec<(usize, f32)> {
        let mut ends = Vec::new();
        for (index, line) in layout.lines().enumerate() {
            let (line_x, line_y) = line_offset(index);
            let cut = cut(index);
            let mut end = origin.0 + line_x;
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                    continue;
                };
                let brush = glyph_run.style().brush;
                if brush.hidden {
                    continue;
                }
                let (dx, dy) = offset_of(TextFragment::span_of(&brush));
                let (x, y) = (origin.0 + dx + line_x, origin.1 + dy + line_y);
                // Where this run's kept glyphs end.
                let run_end = glyph_run
                    .positioned_glyphs()
                    .map(|g| x + g.x + g.advance)
                    .filter(|&right| cut.is_none_or(|cut| right <= cut + 0.01))
                    .fold(f32::NEG_INFINITY, f32::max);
                end = end.max(run_end);
                let trim = |rect: Rect| match cut {
                    Some(_) if run_end.is_finite() => {
                        Rect::new(rect.x, rect.y, (run_end - rect.x).max(0.0), rect.height)
                    }
                    Some(_) => Rect::default(),
                    None => rect,
                };
                let lines = DecorationLines::of(&glyph_run, (x, y));
                for (decoration, rect) in [
                    (brush.decorations.underline, lines.underline),
                    (brush.decorations.overline, lines.overline),
                ] {
                    self.push_decoration(decoration, trim(rect));
                }
                let color = brush.color;
                if !color.is_transparent() {
                    self.push_run(&glyph_run, color, (x, y), cut);
                }
                self.push_decoration(brush.decorations.line_through, trim(lines.line_through));
            }
            if cut.is_some() {
                ends.push((index, end));
            }
        }
        ends
    }

    fn push_decoration(&mut self, decoration: Option<Decoration>, rect: Rect) {
        if let Some(decoration) = decoration
            && !decoration.color.is_transparent()
            && rect.width > 0.0
        {
            self.items.push(DisplayItem::TextDecoration {
                rect,
                color: decoration.color,
                style: decoration.style,
            });
        }
    }

    /// Pushes one run's glyphs, in `color`, from a layout placed at `(x, y)`.
    /// Glyphs reaching past `cut`, if given, are left out.
    fn push_run(
        &mut self,
        glyph_run: &ParleyGlyphRun<TextBrush>,
        color: Color,
        (x, y): (f32, f32),
        cut: Option<f32>,
    ) {
        let run = glyph_run.run();
        let glyphs: Vec<vello::Glyph> = glyph_run
            .positioned_glyphs()
            .filter(|g| cut.is_none_or(|cut| x + g.x + g.advance <= cut + 0.01))
            .map(|g| vello::Glyph {
                id: g.id,
                x: g.x + x,
                y: g.y + y,
            })
            .collect();
        let font_size = run.font_size();
        let (mut left, mut top) = (f32::INFINITY, f32::INFINITY);
        let (mut right, mut bottom) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
        for glyph in &glyphs {
            left = left.min(glyph.x);
            right = right.max(glyph.x);
            top = top.min(glyph.y);
            bottom = bottom.max(glyph.y);
        }
        let bounds = if glyphs.is_empty() {
            Rect::default()
        } else {
            outset(Rect::new(left, top, right - left, bottom - top), font_size)
        };
        self.items.push(DisplayItem::Glyphs(GlyphRun {
            font: run.font().clone(),
            font_size,
            coords: run
                .normalized_coords()
                .iter()
                .map(|c| c.to_bits())
                .collect(),
            skew: run.synthesis().skew(),
            color,
            glyphs,
            bounds,
        }));
    }

    /// Paints the list into `scene`; `transform` maps page px to the
    /// scene, e.g. a scroll offset and the display's scale.
    ///
    /// Everything is encoded, however far off screen; a long page can hold
    /// more than Vello's GPU buffers take in one frame, which then draws
    /// nothing at all. Viewers showing part of a page use
    /// [`paint_within`](Self::paint_within).
    pub fn paint(&self, scene: &mut Scene, transform: Affine) {
        self.paint_items(scene, transform, |_| true);
    }

    /// Like [`paint`](Self::paint), but leaves out items that fall wholly
    /// outside `area`, a rectangle in page px such as the part of the page
    /// in view, so a frame's work follows what's visible rather than the
    /// page's length.
    pub fn paint_within(&self, scene: &mut Scene, transform: Affine, area: Rect) {
        self.paint_items(scene, transform, |item| overlaps(item.bounds(), area));
    }

    fn paint_items(
        &self,
        scene: &mut Scene,
        transform: Affine,
        wanted: impl Fn(&DisplayItem) -> bool,
    ) {
        for item in self.items.iter().filter(|item| wanted(item)) {
            match item {
                DisplayItem::FillRect { rect, color } => {
                    scene.fill(
                        Fill::NonZero,
                        transform,
                        to_vello(*color),
                        None,
                        &kurbo_rect(*rect),
                    );
                }
                DisplayItem::FillRounded { rect, radii, color } => {
                    scene.fill(
                        Fill::NonZero,
                        transform,
                        to_vello(*color),
                        None,
                        &rounded::rounded_rect(*rect, *radii),
                    );
                }
                DisplayItem::Shadow { clip, shadow } => {
                    shadow::paint(scene, transform, *clip, shadow);
                }
                DisplayItem::Border {
                    rect,
                    sides,
                    left,
                    right,
                    radii,
                } => paint_border(scene, transform, *rect, sides, (*left, *right), *radii),
                DisplayItem::Glyphs(run) => {
                    let glyph_transform = run
                        .skew
                        .map(|angle| Affine::skew(f64::from(angle).to_radians().tan(), 0.0));
                    scene
                        .draw_glyphs(&run.font)
                        .brush(to_vello(run.color))
                        .transform(transform)
                        .glyph_transform(glyph_transform)
                        .font_size(run.font_size)
                        .normalized_coords(&run.coords)
                        .draw(Fill::NonZero, run.glyphs.iter().copied());
                }
                DisplayItem::Image { rect, image } => {
                    let scale_x = f64::from(rect.width) / f64::from(image.image.width);
                    let scale_y = f64::from(rect.height) / f64::from(image.image.height);
                    let placed = transform
                        * Affine::translate((f64::from(rect.x), f64::from(rect.y)))
                        * Affine::scale_non_uniform(scale_x, scale_y);
                    scene.draw_image(image, placed);
                }
                DisplayItem::Polyline {
                    points,
                    width,
                    color,
                } => {
                    let mut path = BezPath::new();
                    for (i, &(x, y)) in points.iter().enumerate() {
                        let point = Point::new(f64::from(x), f64::from(y));
                        if i == 0 {
                            path.move_to(point);
                        } else {
                            path.line_to(point);
                        }
                    }
                    let stroke = Stroke::new(f64::from(*width))
                        .with_caps(Cap::Round)
                        .with_join(fernui_core::vello::kurbo::Join::Round);
                    scene.stroke(&stroke, transform, to_vello(*color), None, &path);
                }
                DisplayItem::Gradient {
                    rect,
                    start,
                    end,
                    stops,
                } => {
                    let point = |(x, y): (f32, f32)| Point::new(f64::from(x), f64::from(y));
                    let stops: Vec<peniko::ColorStop> = stops
                        .iter()
                        .map(|&(offset, color)| peniko::ColorStop::from((offset, to_vello(color))))
                        .collect();
                    let gradient = peniko::Gradient::new_linear(point(*start), point(*end))
                        .with_stops(stops.as_slice());
                    scene.fill(
                        Fill::NonZero,
                        transform,
                        &gradient,
                        None,
                        &kurbo_rect(*rect),
                    );
                }
                DisplayItem::PushClip(clip) if clip.radii.is_zero() => {
                    scene.push_clip_layer(Fill::NonZero, transform, &kurbo_rect(clip.rect));
                }
                DisplayItem::PushClip(clip) => {
                    scene.push_clip_layer(
                        Fill::NonZero,
                        transform,
                        &rounded::rounded_rect(clip.rect, clip.radii),
                    );
                }
                DisplayItem::PushOpacity(alpha) => scene.push_layer(
                    Fill::NonZero,
                    peniko::Mix::Normal,
                    *alpha,
                    transform,
                    &kurbo_rect(Rect::new(-1e7, -1e7, 2e7, 2e7)),
                ),
                DisplayItem::Filter(functions) => filter::paint(scene, transform, functions),
                DisplayItem::Pop => scene.pop_layer(),
                DisplayItem::TextDecoration { rect, color, style } => {
                    paint_decoration(scene, transform, *rect, *color, *style);
                }
                DisplayItem::Ellipse {
                    rect,
                    color,
                    stroke,
                } => {
                    let center = Point::new(
                        f64::from(rect.x + rect.width / 2.0),
                        f64::from(rect.y + rect.height / 2.0),
                    );
                    let radius = f64::from(rect.width.min(rect.height) / 2.0);
                    match stroke {
                        None => scene.fill(
                            Fill::NonZero,
                            transform,
                            to_vello(*color),
                            None,
                            &Circle::new(center, radius),
                        ),
                        Some(width) => {
                            let width = f64::from(*width);
                            scene.stroke(
                                &Stroke::new(width),
                                transform,
                                to_vello(*color),
                                None,
                                &Circle::new(center, radius - width / 2.0),
                            );
                        }
                    }
                }
            }
        }
    }
}

/// The images a display list draws, each made into one brush, so frames
/// reuse its texture.
struct Brushes<'a> {
    images: &'a dyn Fn(&Url) -> Option<Image>,
    made: HashMap<Url, Option<(Image, peniko::ImageBrush)>>,
}

impl Brushes<'_> {
    fn get(&mut self, url: &Url) -> Option<&(Image, peniko::ImageBrush)> {
        let images = self.images;
        self.made
            .entry(url.clone())
            .or_insert_with(|| {
                images(url).map(|image| {
                    let brush = image_brush(&image);
                    (image, brush)
                })
            })
            .as_ref()
    }
}

/// Whether `outer` contains `inner`.
fn contains(outer: Rect, inner: Rect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.right() <= outer.right()
        && inner.bottom() <= outer.bottom()
}

/// A brush drawing `image`, sharing its pixels.
fn image_brush(image: &Image) -> peniko::ImageBrush {
    let data: std::sync::Arc<dyn AsRef<[u8]> + Send + Sync> = image.pixels.clone();
    peniko::ImageBrush::new(peniko::ImageData {
        data: peniko::Blob::new(data),
        format: peniko::ImageFormat::Rgba8,
        alpha_type: peniko::ImageAlphaType::AlphaPremultiplied,
        width: image.width,
        height: image.height,
    })
}

/// Where a glyph run's solid decoration lines go, on the page.
struct DecorationLines {
    underline: Rect,
    overline: Rect,
    line_through: Rect,
}

impl DecorationLines {
    /// The lines for `run`, from its font's metrics, in a layout placed at
    /// `(x, y)`. Fonts that don't say where lines go get an underline a
    /// tenth of an em below the baseline and a line-through at a third of
    /// an em above it, a fourteenth of an em thick.
    fn of(run: &ParleyGlyphRun<TextBrush>, (x, y): (f32, f32)) -> Self {
        let metrics = run.run().font_metrics();
        let em = run.run().font_size();
        let fallback = em / 14.0;
        let thickness = |size: f32| if size > 0.0 { size } else { fallback }.max(1.0);
        let (underline_offset, underline_size) = if metrics.underline_size > 0.0 {
            (metrics.underline_offset, metrics.underline_size)
        } else {
            (-em * 0.1, fallback)
        };
        let (through_offset, through_size) = if metrics.strikethrough_size > 0.0 {
            (metrics.strikethrough_offset, metrics.strikethrough_size)
        } else {
            (em / 3.0, fallback)
        };
        let baseline = y + run.baseline();
        let left = x + run.offset();
        let width = run.advance();
        // Offsets are to the line's top, upwards from the baseline.
        let line = |top_above_baseline: f32, size: f32| {
            Rect::new(left, baseline - top_above_baseline, width, thickness(size))
        };
        Self {
            underline: line(underline_offset, underline_size),
            overline: line(metrics.ascent, underline_size),
            line_through: line(through_offset, through_size),
        }
    }
}

/// Draws a text decoration line whose solid form fills `rect`.
fn paint_decoration(
    scene: &mut Scene,
    transform: Affine,
    rect: Rect,
    color: Color,
    style: TextDecorationStyle,
) {
    let brush = to_vello(color);
    let thickness = f64::from(rect.height);
    let (left, right) = (f64::from(rect.x), f64::from(rect.right()));
    let middle = f64::from(rect.y) + thickness / 2.0;
    match style {
        TextDecorationStyle::Solid => {
            scene.fill(Fill::NonZero, transform, brush, None, &kurbo_rect(rect));
        }
        TextDecorationStyle::Double => {
            scene.fill(Fill::NonZero, transform, brush, None, &kurbo_rect(rect));
            let second = rect.translate(0.0, rect.height * 2.0);
            scene.fill(Fill::NonZero, transform, brush, None, &kurbo_rect(second));
        }
        TextDecorationStyle::Dotted | TextDecorationStyle::Dashed => {
            let dotted = style == TextDecorationStyle::Dotted;
            let (dash, gap) = if dotted {
                (0.0, 2.0 * thickness)
            } else {
                (3.0 * thickness, 2.0 * thickness)
            };
            let stroke = Stroke::new(thickness)
                .with_caps(if dotted { Cap::Round } else { Cap::Butt })
                .with_dashes(0.0, [dash.max(0.001), gap]);
            let line = Line::new(Point::new(left, middle), Point::new(right, middle));
            scene.stroke(&stroke, transform, brush, None, &line);
        }
        TextDecorationStyle::Wavy => {
            // Half-waves of quadratic curves, swinging a thickness and a
            // half either side of the line.
            let half = (thickness * 3.0).max(2.0);
            let swing = thickness * 1.5;
            let mut path = BezPath::new();
            path.move_to(Point::new(left, middle));
            let mut x = left;
            let mut up = true;
            while x < right {
                let next = (x + half).min(right);
                let peak = if up { middle - swing } else { middle + swing };
                path.quad_to(
                    Point::new((x + next) / 2.0, peak * 2.0 - middle),
                    Point::new(next, middle),
                );
                x = next;
                up = !up;
            }
            scene.stroke(&Stroke::new(thickness), transform, brush, None, &path);
        }
    }
}

fn has_border(border: &Edges<BorderSide>) -> bool {
    prism_css::Side::ALL.iter().any(|&side| {
        let side = border.get(side);
        side.width > 0.0 && !side.style.is_none() && !side.color.is_transparent()
    })
}

/// Converts a CSS color to Vello's.
pub fn to_vello(color: Color) -> peniko::Color {
    peniko::Color::from_rgba8(color.r, color.g, color.b, color.a)
}

pub(crate) fn kurbo_rect(rect: Rect) -> vello::kurbo::Rect {
    vello::kurbo::Rect::new(
        f64::from(rect.x),
        f64::from(rect.y),
        f64::from(rect.right()),
        f64::from(rect.bottom()),
    )
}

/// The color a 3D border style uses on one side: darker on the shadowed
/// sides, as browsers draw `inset`, `outset`, `groove` and `ridge`.
fn shade(color: Color, darker: bool) -> Color {
    let scale = |c: u8| {
        if darker {
            (f32::from(c) * 0.55) as u8
        } else {
            (f32::from(c) + (255.0 - f32::from(c)) * 0.35) as u8
        }
    };
    Color::rgba(scale(color.r), scale(color.g), scale(color.b), color.a)
}

/// Draws each side of a border as a trapezoid that meets its neighbours at
/// mitred corners, or as dashes or dots along its middle. With rounded
/// corners, a border of one solid color is filled as a ring between the
/// two curves; other borders are drawn within that ring.
fn paint_border(
    scene: &mut Scene,
    transform: Affine,
    rect: Rect,
    sides: &Edges<BorderSide>,
    (draw_left, draw_right): (bool, bool),
    radii: Radii,
) {
    let width = |side: &BorderSide, drawn: bool| {
        if drawn && !side.style.is_none() {
            f64::from(side.width)
        } else {
            0.0
        }
    };
    let (top, right, bottom, left) = (
        width(&sides.top, true),
        width(&sides.right, draw_right),
        width(&sides.bottom, true),
        width(&sides.left, draw_left),
    );
    let rounded = !radii.is_zero();
    if rounded {
        let widths = Edges {
            top: top as f32,
            right: right as f32,
            bottom: bottom as f32,
            left: left as f32,
        };
        let ring = rounded::border_ring(rect, radii, widths);
        let drawn = [
            (&sides.top, top),
            (&sides.right, right),
            (&sides.bottom, bottom),
            (&sides.left, left),
        ]
        .into_iter()
        .filter(|(_, w)| *w > 0.0);
        let mut colors = drawn.clone().map(|(side, _)| side.color);
        let first = colors.next();
        let plain = drawn
            .clone()
            .all(|(side, _)| side.style == BorderStyle::Solid)
            && colors.all(|color| Some(color) == first);
        if plain {
            if let Some(color) = first.filter(|color| !color.is_transparent()) {
                scene.fill(Fill::EvenOdd, transform, to_vello(color), None, &ring);
            }
            return;
        }
        scene.push_clip_layer(Fill::EvenOdd, transform, &ring);
    }
    let outer = kurbo_rect(rect);
    let inner = vello::kurbo::Rect::new(
        outer.x0 + left,
        outer.y0 + top,
        outer.x1 - right,
        outer.y1 - bottom,
    );
    // Outer and inner corners, clockwise from the top left.
    let o = [
        Point::new(outer.x0, outer.y0),
        Point::new(outer.x1, outer.y0),
        Point::new(outer.x1, outer.y1),
        Point::new(outer.x0, outer.y1),
    ];
    let i = [
        Point::new(inner.x0, inner.y0),
        Point::new(inner.x1, inner.y0),
        Point::new(inner.x1, inner.y1),
        Point::new(inner.x0, inner.y1),
    ];
    // Side index: 0 top, 1 right, 2 bottom, 3 left; each runs from corner
    // `k` to corner `k + 1`.
    let all = [
        (&sides.top, top),
        (&sides.right, right),
        (&sides.bottom, bottom),
        (&sides.left, left),
    ];
    for (k, (side, w)) in all.into_iter().enumerate() {
        if w <= 0.0 || side.color.is_transparent() {
            continue;
        }
        let (a, b) = (k, (k + 1) % 4);
        // Top and left are the shadowed sides of an inset border.
        let top_left = k == 0 || k == 3;
        let band = |from: f64, to: f64| {
            // The part of the side from `from` to `to` of its width, outer
            // edge first.
            let lerp = |p: Point, q: Point, t: f64| p + (q - p) * t;
            let mut path = BezPath::new();
            path.move_to(lerp(o[a], i[a], from));
            path.line_to(lerp(o[b], i[b], from));
            path.line_to(lerp(o[b], i[b], to));
            path.line_to(lerp(o[a], i[a], to));
            path.close_path();
            path
        };
        // The side's trapezoid, closed through the centre of the box.
        let wedge = || {
            let mut path = BezPath::new();
            path.move_to(o[a]);
            path.line_to(o[b]);
            path.line_to(i[b]);
            path.line_to(outer.center());
            path.line_to(i[a]);
            path.close_path();
            path
        };
        let fill = |scene: &mut Scene, color: Color, path: &BezPath| {
            scene.fill(Fill::NonZero, transform, to_vello(color), None, path);
        };
        match side.style {
            BorderStyle::None | BorderStyle::Hidden => {}
            // With rounded corners the ring's curves reach inside the inner
            // rectangle, so the side reaches to the centre to cover them.
            BorderStyle::Solid if rounded => fill(scene, side.color, &wedge()),
            BorderStyle::Solid => fill(scene, side.color, &band(0.0, 1.0)),
            BorderStyle::Double if w >= 3.0 => {
                fill(scene, side.color, &band(0.0, 1.0 / 3.0));
                fill(scene, side.color, &band(2.0 / 3.0, 1.0));
            }
            BorderStyle::Double => fill(scene, side.color, &band(0.0, 1.0)),
            BorderStyle::Inset | BorderStyle::Outset => {
                let darker = top_left == (side.style == BorderStyle::Inset);
                let shape = if rounded { wedge() } else { band(0.0, 1.0) };
                fill(scene, shade(side.color, darker), &shape);
            }
            BorderStyle::Groove | BorderStyle::Ridge => {
                let darker = top_left == (side.style == BorderStyle::Groove);
                fill(scene, shade(side.color, darker), &band(0.0, 0.5));
                fill(scene, shade(side.color, !darker), &band(0.5, 1.0));
            }
            BorderStyle::Dashed | BorderStyle::Dotted => {
                // Along the middle of the band, between the inner corners'
                // projections so dashes don't overlap the neighbours.
                let mid = |p: Point, q: Point| p + (q - p) * 0.5;
                let (start, end) = (mid(o[a], i[a]), mid(o[b], i[b]));
                let dotted = side.style == BorderStyle::Dotted;
                let (dash, gap) = if dotted { (0.0, 2.0 * w) } else { (2.0 * w, w) };
                let stroke = Stroke::new(w)
                    .with_caps(if dotted { Cap::Round } else { Cap::Butt })
                    .with_dashes(0.0, [dash.max(0.001), gap]);
                scene.stroke(
                    &stroke,
                    transform,
                    to_vello(side.color),
                    None,
                    &Line::new(start, end),
                );
            }
        }
    }
    if rounded {
        scene.pop_layer();
    }
}

#[cfg(test)]
mod tests;
