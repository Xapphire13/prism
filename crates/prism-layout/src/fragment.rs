//! The positioned fragment tree that layout produces, for painting and
//! hit-testing.

use parley::Layout;
use prism_css::{
    BorderSide, Color, ComputedStyle, CornerRadius, Edges, Position, TextDecorationStyle,
};
use prism_dom::NodeId;

/// An axis-aligned rectangle in px, with y growing downwards.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    /// The rectangle moved by `(dx, dy)`.
    pub fn translate(self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            ..self
        }
    }

    /// The rectangle shrunk by `insets` on each side, never below zero size.
    pub fn inset(self, insets: Edges<f32>) -> Self {
        Self {
            x: self.x + insets.left,
            y: self.y + insets.top,
            width: (self.width - insets.left - insets.right).max(0.0),
            height: (self.height - insets.top - insets.bottom).max(0.0),
        }
    }

    /// Whether `(x, y)` is inside the rectangle.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

/// The radii of a box's corners in px, clockwise from the top left (as
/// [`prism_css::Corner::ALL`] lists them): each corner's horizontal and
/// vertical radius. All zero for square corners.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Radii(pub [(f32, f32); 4]);

impl Radii {
    /// The radii `corners` give a box `width` by `height`: percentages
    /// resolved, then all scaled down together if the radii along any side
    /// add up to more than its length, as CSS Backgrounds 3 § 5.5 says.
    pub fn resolve(corners: &[CornerRadius; 4], width: f32, height: f32) -> Self {
        let mut radii = corners.map(|corner| {
            if corner.is_zero() {
                (0.0, 0.0)
            } else {
                (
                    corner.x.resolve(width).max(0.0),
                    corner.y.resolve(height).max(0.0),
                )
            }
        });
        let [tl, tr, br, bl] = radii;
        let mut scale = 1.0f32;
        for (length, sum) in [
            (width, tl.0 + tr.0),
            (width, bl.0 + br.0),
            (height, tl.1 + bl.1),
            (height, tr.1 + br.1),
        ] {
            if sum > length {
                scale = scale.min(length.max(0.0) / sum);
            }
        }
        if scale < 1.0 {
            for radius in &mut radii {
                *radius = (radius.0 * scale, radius.1 * scale);
            }
        }
        Self(radii)
    }

    /// Whether every corner is square.
    pub fn is_zero(&self) -> bool {
        self.0.iter().all(|&(x, y)| x <= 0.0 || y <= 0.0)
    }

    /// The radii of the curve `insets` inside this one, as the padding
    /// box's corners follow the border box's: each radius less the
    /// adjoining side's inset, down to zero.
    pub fn shrink(self, insets: Edges<f32>) -> Self {
        let [tl, tr, br, bl] = self.0;
        let shrink = |(x, y): (f32, f32), dx: f32, dy: f32| ((x - dx).max(0.0), (y - dy).max(0.0));
        Self([
            shrink(tl, insets.left, insets.top),
            shrink(tr, insets.right, insets.top),
            shrink(br, insets.right, insets.bottom),
            shrink(bl, insets.left, insets.bottom),
        ])
    }

    /// Whether `(x, y)` is inside `rect` with these corners.
    pub fn contains(&self, rect: Rect, x: f32, y: f32) -> bool {
        if !rect.contains(x, y) {
            return false;
        }
        let [tl, tr, br, bl] = self.0;
        // Each corner's ellipse centre, and which side of it the corner is.
        let corners = [
            (tl, rect.x + tl.0, rect.y + tl.1, -1.0, -1.0),
            (tr, rect.right() - tr.0, rect.y + tr.1, 1.0, -1.0),
            (br, rect.right() - br.0, rect.bottom() - br.1, 1.0, 1.0),
            (bl, rect.x + bl.0, rect.bottom() - bl.1, -1.0, 1.0),
        ];
        corners.into_iter().all(|((rx, ry), cx, cy, sx, sy)| {
            let (dx, dy) = (x - cx, y - cy);
            // Only points beyond the centre on both axes are in the corner.
            if rx <= 0.0 || ry <= 0.0 || dx * sx <= 0.0 || dy * sy <= 0.0 {
                return true;
            }
            (dx / rx).powi(2) + (dy / ry).powi(2) <= 1.0
        })
    }
}

/// A clip: a rectangle, with rounded corners if `radii` aren't zero.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clip {
    pub rect: Rect,
    pub radii: Radii,
}

impl Clip {
    /// A clip to a plain rectangle.
    pub fn rect(rect: Rect) -> Self {
        Self {
            rect,
            radii: Radii::default(),
        }
    }

    /// Whether `(x, y)` is inside the clip.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.radii.contains(self.rect, x, y)
    }
}

/// The brush text is laid out with: its color, its decorations, and the
/// inline element it belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextBrush {
    pub color: Color,
    /// The lines drawn over this text, from it and the boxes around it.
    pub decorations: TextDecorations,
    /// The innermost inline element around this text, as an index into the
    /// laying out text fragment's spans, if any.
    pub(crate) span: Option<u32>,
    /// Whether the text is `visibility: hidden`, so takes space but isn't
    /// drawn.
    pub hidden: bool,
}

/// The text decoration lines drawn across a run of text. CSS propagates
/// a box's decorations to the text of all its in-flow descendants, drawn
/// in that box's decoration color and style, so these come from every
/// decorating box the text is in. Where two boxes draw the same kind of
/// line, only the innermost one's is kept.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextDecorations {
    pub underline: Option<Decoration>,
    pub overline: Option<Decoration>,
    pub line_through: Option<Decoration>,
}

/// One text decoration line's color and style.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decoration {
    pub color: Color,
    pub style: TextDecorationStyle,
}

impl TextDecorations {
    /// No lines.
    pub const NONE: Self = Self {
        underline: None,
        overline: None,
        line_through: None,
    };

    /// Whether no line is drawn.
    pub fn is_empty(&self) -> bool {
        *self == Self::NONE
    }

    /// These decorations, from the boxes around an element, with the
    /// element's own added.
    pub(crate) fn with(self, style: &ComputedStyle) -> Self {
        let line = style.text_decoration_line;
        let own = Decoration {
            color: style.text_decoration_color,
            style: style.text_decoration_style,
        };
        let pick = |set: bool, outer: Option<Decoration>| if set { Some(own) } else { outer };
        Self {
            underline: pick(line.underline, self.underline),
            overline: pick(line.overline, self.overline),
            line_through: pick(line.line_through, self.line_through),
        }
    }
}

/// A laid-out page.
#[derive(Debug, Default)]
pub struct PageLayout {
    /// The root element's box, or `None` if the document has nothing to show.
    pub root: Option<BoxFragment>,
    /// The width the page was laid out at.
    pub width: f32,
    /// The height of the content, including the root's margins.
    pub height: f32,
    /// The canvas background, from the root element or else the body, as
    /// CSS propagates it. Transparent if neither has one; the viewer paints
    /// its default (white) underneath.
    pub canvas_background: Color,
}

impl PageLayout {
    /// Every fragment in paint order: each box before its children.
    pub fn fragments(&self) -> impl Iterator<Item = &Fragment> {
        let mut stack: Vec<&Fragment> = Vec::new();
        let root = self.root.as_ref();
        let mut started = false;
        std::iter::from_fn(move || {
            if !started {
                started = true;
                if let Some(root) = root {
                    stack.extend(root.children.iter().rev());
                }
            }
            let next = stack.pop()?;
            if let Fragment::Box(fragment) = next {
                stack.extend(fragment.children.iter().rev());
            }
            Some(next)
        })
    }
}

/// A piece of positioned content.
#[derive(Debug)]
pub enum Fragment {
    Box(BoxFragment),
    Text(Box<TextFragment>),
    Marker(MarkerFragment),
}

/// A block box, positioned on the page.
#[derive(Debug)]
pub struct BoxFragment {
    /// The element that generated the box, or `None` for an anonymous box.
    pub node: Option<NodeId>,
    pub border_rect: Rect,
    pub padding_rect: Rect,
    pub content_rect: Rect,
    pub background: Color,
    /// Each side's border; widths match the gap between the border and
    /// padding rects.
    pub border: Edges<BorderSide>,
    /// The box's content, in tree order. Positioned boxes are painted in
    /// their own layers, so use [`PageLayout::paint_order`] for the order
    /// they're painted in.
    pub children: Vec<Fragment>,
    /// How the box is positioned, which decides its layer.
    pub position: Position,
    /// `None` for `z-index: auto`.
    pub z_index: Option<i32>,
    /// From 0 to 1.
    pub opacity: f32,
    /// Whether the box's own background and borders are drawn
    /// (`visibility`); its content may still be.
    pub visible: bool,
    /// The rectangle the box clips its content to (its padding box) if its
    /// overflow is clipped.
    pub clip: Option<Rect>,
    /// For an image: the image drawn across its content box.
    pub image: Option<Box<prism_dom::Url>>,
    /// The background images, if it has any, drawn over its background
    /// color.
    pub background_layers: Option<Box<BackgroundLayers>>,
    /// For a form control that draws itself: what to draw, in what color.
    pub control: Option<(ControlMark, Color)>,
    /// The corners' radii as the style gives them, if any is rounded.
    /// They're resolved against the border box by [`Self::radii`].
    pub corners: Option<Box<[CornerRadius; 4]>>,
    /// The box's shadows, top first, if it has any.
    pub shadows: Option<std::sync::Arc<[prism_css::BoxShadow]>>,
    /// The filter functions applied to the box and its content, if any.
    pub filter: Option<std::sync::Arc<[prism_css::FilterFunction]>>,
}

/// What a form control draws over its box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlMark {
    /// A drop-down list's arrow, at the end of its content box.
    SelectArrow,
    Checkbox {
        checked: bool,
    },
    Radio {
        checked: bool,
    },
}

/// A box's background image layers, as its style gives them.
#[derive(Clone, Debug)]
pub struct BackgroundLayers {
    pub images: std::sync::Arc<[prism_css::BackgroundImage]>,
    pub positions: std::sync::Arc<[prism_css::BackgroundPosition]>,
    pub sizes: std::sync::Arc<[prism_css::BackgroundSize]>,
    pub repeats: std::sync::Arc<[prism_css::BackgroundRepeat]>,
}

impl BackgroundLayers {
    /// The layers of `style`, or `None` if it has no background images.
    pub fn of(style: &ComputedStyle) -> Option<Box<Self>> {
        style
            .background_image
            .iter()
            .any(|image| *image != prism_css::BackgroundImage::None)
            .then(|| {
                Box::new(Self {
                    images: style.background_image.clone(),
                    positions: style.background_position.clone(),
                    sizes: style.background_size.clone(),
                    repeats: style.background_repeat.clone(),
                })
            })
    }

    /// Each layer, top first: its image, position, size and repeat.
    pub fn layers(
        &self,
    ) -> impl DoubleEndedIterator<
        Item = (
            &prism_css::BackgroundImage,
            prism_css::BackgroundPosition,
            prism_css::BackgroundSize,
            prism_css::BackgroundRepeat,
        ),
    > {
        self.images.iter().enumerate().map(move |(i, image)| {
            (
                image,
                self.positions[i % self.positions.len()],
                self.sizes[i % self.sizes.len()],
                self.repeats[i % self.repeats.len()],
            )
        })
    }
}

/// How far `inner` is inside `outer` on each side.
fn insets_between(outer: Rect, inner: Rect) -> Edges<f32> {
    Edges {
        top: inner.y - outer.y,
        right: outer.right() - inner.right(),
        bottom: outer.bottom() - inner.bottom(),
        left: inner.x - outer.x,
    }
}

impl BoxFragment {
    /// Moves the box and everything in it by `(dx, dy)`.
    pub(crate) fn translate(&mut self, dx: f32, dy: f32) {
        self.border_rect = self.border_rect.translate(dx, dy);
        self.padding_rect = self.padding_rect.translate(dx, dy);
        self.content_rect = self.content_rect.translate(dx, dy);
        self.clip = self.clip.map(|clip| clip.translate(dx, dy));
        for child in &mut self.children {
            child.translate(dx, dy);
        }
    }

    /// The radii of the border box's corners.
    pub fn radii(&self) -> Radii {
        self.corners
            .as_deref()
            .map_or_else(Radii::default, |corners| {
                Radii::resolve(corners, self.border_rect.width, self.border_rect.height)
            })
    }

    /// The radii of the padding box's corners, which follow the border
    /// box's inside the borders.
    pub fn padding_radii(&self) -> Radii {
        self.radii()
            .shrink(insets_between(self.border_rect, self.padding_rect))
    }

    /// The radii of the content box's corners.
    pub fn content_radii(&self) -> Radii {
        self.radii()
            .shrink(insets_between(self.border_rect, self.content_rect))
    }

    /// What the box clips its content to, if it clips: its padding box,
    /// with its rounded corners.
    pub fn content_clip(&self) -> Option<Clip> {
        self.clip.map(|rect| Clip {
            rect,
            radii: self.padding_radii(),
        })
    }

    /// Whether `(x, y)` is inside the border box, outside rounded corners.
    pub fn border_box_contains(&self, x: f32, y: f32) -> bool {
        match &self.corners {
            None => self.border_rect.contains(x, y),
            Some(_) => self.radii().contains(self.border_rect, x, y),
        }
    }

    /// Whether the box is painted in a layer of its own, after the in-flow
    /// content around it: it's positioned, or makes a stacking context.
    pub fn is_layered(&self) -> bool {
        self.position.is_positioned() || self.makes_stacking_context()
    }

    /// Whether the box makes a stacking context, which its descendants are
    /// painted within, whatever their `z-index`.
    pub fn makes_stacking_context(&self) -> bool {
        (self.position.is_positioned() && self.z_index.is_some())
            || self.opacity < 1.0
            || self.filter.is_some()
    }

    /// The baseline of the last line of text in the box, if it has any:
    /// an inline-block's baseline.
    pub fn last_baseline(&self) -> Option<f32> {
        self.children.iter().rev().find_map(|child| match child {
            Fragment::Box(fragment) if !fragment.position.is_out_of_flow() => {
                fragment.last_baseline()
            }
            Fragment::Text(text) => text
                .layout
                .lines()
                .last()
                .map(|line| text.origin.1 + line.metrics().baseline),
            _ => None,
        })
    }

    /// The baseline of the first line of text in the box, if it has any.
    pub fn first_baseline(&self) -> Option<f32> {
        self.children.iter().find_map(|child| match child {
            Fragment::Box(fragment) => fragment.first_baseline(),
            Fragment::Text(text) => text
                .layout
                .lines()
                .next()
                .map(|line| text.origin.1 + line.metrics().baseline),
            Fragment::Marker(_) => None,
        })
    }
}

impl Fragment {
    pub(crate) fn translate(&mut self, dx: f32, dy: f32) {
        match self {
            Self::Box(fragment) => fragment.translate(dx, dy),
            Self::Text(text) => {
                text.origin = (text.origin.0 + dx, text.origin.1 + dy);
                for inline in &mut text.inlines {
                    for rect in &mut inline.rects {
                        rect.rect = rect.rect.translate(dx, dy);
                    }
                }
            }
            Self::Marker(marker) => marker.translate(dx, dy),
        }
    }
}

/// The lines of one inline formatting context: a block's run of text and
/// inline elements.
#[derive(Debug)]
pub struct TextFragment {
    /// Where the layout's top-left corner is on the page.
    pub origin: (f32, f32),
    /// The text, broken into lines and aligned; glyph runs carry a
    /// [`TextBrush`].
    pub layout: Layout<TextBrush>,
    /// Inline elements that draw a background or border, outermost first.
    pub inlines: Vec<InlineFragment>,
    /// The inline elements in the text, indexed by [`TextBrush`]'s span.
    pub(crate) spans: Vec<NodeId>,
    /// How far each span's content is moved from where it's laid out, by
    /// `position: relative` on it or the spans around it.
    pub(crate) span_offsets: Vec<(f32, f32)>,
    /// Lines moved from where the layout puts them, by being split into
    /// columns: from each listed line index on, until the next, the lines
    /// are moved by `(dx, dy)`.
    pub(crate) line_shifts: Vec<(usize, f32, f32)>,
    /// For `text-overflow: ellipsis`: the lines that overflow, cut short
    /// with "…".
    pub ellipsis: Option<Box<Ellipsis>>,
}

/// Where `text-overflow: ellipsis` cuts lines short.
#[derive(Debug)]
pub struct Ellipsis {
    /// The indexes of the lines that overflow.
    pub lines: Vec<usize>,
    /// How far along a line, in the layout's coordinates, the ellipsis
    /// must end: the content box's end.
    pub end: f32,
    /// The "…", laid out in the block's font.
    pub layout: Layout<TextBrush>,
}

impl TextFragment {
    /// How far the text of span `span` (`None` for the block's own text)
    /// is drawn from where the layout puts it, for relatively positioned
    /// inline elements.
    pub fn offset_of(&self, span: Option<u32>) -> (f32, f32) {
        span.and_then(|span| self.span_offsets.get(span as usize).copied())
            .unwrap_or((0.0, 0.0))
    }

    /// How far line `index` is drawn from where the layout puts it, when
    /// the text is split into columns.
    pub fn line_offset(&self, index: usize) -> (f32, f32) {
        self.line_shifts
            .iter()
            .rev()
            .find(|(first, ..)| *first <= index)
            .map_or((0.0, 0.0), |&(_, dx, dy)| (dx, dy))
    }

    /// The span index of a [`TextBrush`].
    pub fn span_of(brush: &TextBrush) -> Option<u32> {
        brush.span
    }
}

/// The boxes an inline element (such as a `<span>` with a background)
/// draws, one per line it spans.
#[derive(Debug)]
pub struct InlineFragment {
    pub node: NodeId,
    pub background: Color,
    pub border: Edges<BorderSide>,
    pub rects: Vec<InlineRect>,
}

/// One line's piece of an [`InlineFragment`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InlineRect {
    /// The border box of this piece.
    pub rect: Rect,
    /// Whether the element starts on this line, so the piece has its left
    /// border.
    pub first: bool,
    /// Whether the element ends on this line, so the piece has its right
    /// border.
    pub last: bool,
}

/// A list item's marker.
#[derive(Debug)]
pub struct MarkerFragment {
    pub color: Color,
    pub kind: MarkerKind,
}

impl MarkerFragment {
    fn translate(&mut self, dx: f32, dy: f32) {
        match &mut self.kind {
            MarkerKind::Disc(rect) | MarkerKind::Circle(rect) | MarkerKind::Square(rect) => {
                *rect = rect.translate(dx, dy);
            }
            MarkerKind::Text { origin, .. } => *origin = (origin.0 + dx, origin.1 + dy),
        }
    }
}

/// What a marker draws.
#[derive(Debug)]
pub enum MarkerKind {
    /// A filled circle in this rect.
    Disc(Rect),
    /// A circle outline in this rect.
    Circle(Rect),
    /// A filled square.
    Square(Rect),
    /// Text such as `3.` or `iv.`, with its layout's top-left at `origin`.
    Text {
        origin: (f32, f32),
        layout: Box<Layout<TextBrush>>,
    },
}
