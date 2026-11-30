//! The computed style of an element.

use std::sync::{Arc, LazyLock};

use crate::Color;
use crate::background::{BackgroundImage, BackgroundPosition, BackgroundRepeat, BackgroundSize};
use crate::custom::CustomProperties;
use crate::effects::{BoxShadow, CornerRadius, FilterFunction};
use crate::flex::{Align, FlexBasis, FlexDirection, FlexWrap};
use crate::values::{Appearance, BoxSizing, Clear, Float, TextOverflow};
use crate::values::{
    BorderSide, Cursor, Display, Edges, FontFamily, FontStyle, FontWeight, GenericFontFamily,
    LengthPercentage, LengthPercentageAuto, LineHeight, ListStyleType, Overflow, Position,
    TextAlign, TextDecorationLine, TextDecorationStyle, VerticalAlign, Visibility, WhiteSpace,
};

/// The computed values of every supported property for one element: what
/// layout and paint consume.
///
/// Lengths are in px, with em, rem and keywords already resolved;
/// percentages are kept for layout to resolve against the containing block.
#[derive(Clone, Debug, PartialEq)]
pub struct ComputedStyle {
    pub display: Display,
    pub color: Color,
    pub background_color: Color,
    pub margin: Edges<LengthPercentageAuto>,
    pub padding: Edges<LengthPercentage>,
    pub border: Edges<BorderSide>,
    pub width: LengthPercentageAuto,
    pub height: LengthPercentageAuto,
    /// In px.
    pub font_size: f32,
    pub font_weight: FontWeight,
    pub font_style: FontStyle,
    /// Families in order of preference.
    pub font_family: Arc<[FontFamily]>,
    pub line_height: LineHeight,
    pub text_align: TextAlign,
    pub white_space: WhiteSpace,
    pub list_style_type: ListStyleType,
    /// The lines this element itself decorates its text with. Not
    /// inherited: as CSS says, they propagate to the text of inline
    /// descendants (and of in-flow block descendants) at layout, drawn in
    /// this element's decoration color and style.
    pub text_decoration_line: TextDecorationLine,
    pub text_decoration_style: TextDecorationStyle,
    /// `currentcolor` is already resolved to this element's color.
    pub text_decoration_color: Color,
    /// The pointer over this element. Inherited.
    pub cursor: Cursor,
    pub position: Position,
    /// `top`, `right`, `bottom` and `left`.
    pub inset: Edges<LengthPercentageAuto>,
    /// `None` for `auto`.
    pub z_index: Option<i32>,
    /// Inherited.
    pub visibility: Visibility,
    pub overflow_x: Overflow,
    pub overflow_y: Overflow,
    /// From 0 to 1.
    pub opacity: f32,
    pub vertical_align: VerticalAlign,
    /// The first line's indent. Inherited.
    pub text_indent: LengthPercentage,
    /// Extra space between words, in px. Inherited.
    pub word_spacing: f32,
    /// Extra space between letters, in px. Inherited.
    pub letter_spacing: f32,
    /// Which box `width`, `height` and their limits size.
    pub box_sizing: BoxSizing,
    /// `Auto` for no minimum.
    pub min_width: LengthPercentageAuto,
    /// `Auto` for no maximum (`none`).
    pub max_width: LengthPercentageAuto,
    /// `Auto` for no minimum.
    pub min_height: LengthPercentageAuto,
    /// `Auto` for no maximum (`none`).
    pub max_height: LengthPercentageAuto,
    /// Each background layer's image, top layer first; the other
    /// background lists repeat to match it.
    pub background_image: Arc<[BackgroundImage]>,
    pub background_position: Arc<[BackgroundPosition]>,
    pub background_size: Arc<[BackgroundSize]>,
    pub background_repeat: Arc<[BackgroundRepeat]>,
    /// For form controls: whether they draw as the platform's controls.
    pub appearance: Appearance,
    /// `none` for absolutely positioned boxes, whatever was specified.
    pub float: Float,
    pub clear: Clear,
    /// For `::before` and `::after`: the text they generate, or `None` for
    /// none.
    pub content: Option<Arc<str>>,
    /// `column-width`: `Auto` for none.
    pub column_width: LengthPercentageAuto,
    /// `column-count`: `None` for `auto`.
    pub column_count: Option<u32>,
    /// `column-gap`: `Auto` for `normal`, which is 1em.
    pub column_gap: LengthPercentageAuto,
    /// The corners' radii, clockwise from the top left (see
    /// [`Corner::ALL`](crate::Corner::ALL)).
    pub border_radius: [CornerRadius; 4],
    /// The box's shadows, top first.
    pub box_shadow: Arc<[BoxShadow]>,
    /// The filter functions applied to the element and its content, in
    /// order; empty for `none`.
    pub filter: Arc<[FilterFunction]>,
    pub flex_direction: FlexDirection,
    pub flex_wrap: FlexWrap,
    pub justify_content: Align,
    pub align_items: Align,
    /// `Auto` for the parent's `align-items`.
    pub align_self: Align,
    pub align_content: Align,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: FlexBasis,
    /// Where a flex item goes among its siblings, lowest first.
    pub order: i32,
    /// `row-gap`: `Auto` for `normal`, which is 0 in flex layout.
    pub row_gap: LengthPercentageAuto,
    pub text_overflow: TextOverflow,
    /// Custom properties (`--name`), all inherited.
    pub custom_properties: Arc<CustomProperties>,
}

static INITIAL: LazyLock<ComputedStyle> = LazyLock::new(|| ComputedStyle {
    display: Display::Inline,
    color: Color::BLACK,
    background_color: Color::TRANSPARENT,
    margin: Edges::all(LengthPercentageAuto::Px(0.0)),
    padding: Edges::default(),
    border: Edges::all(BorderSide {
        width: 0.0,
        style: Default::default(),
        color: Color::BLACK,
    }),
    width: LengthPercentageAuto::Auto,
    height: LengthPercentageAuto::Auto,
    font_size: crate::values::MEDIUM_FONT_SIZE,
    font_weight: FontWeight::NORMAL,
    font_style: FontStyle::Normal,
    font_family: Arc::new([FontFamily::Generic(GenericFontFamily::Serif)]),
    line_height: LineHeight::Normal,
    text_align: TextAlign::Left,
    white_space: WhiteSpace::Normal,
    list_style_type: ListStyleType::Disc,
    text_decoration_line: TextDecorationLine::NONE,
    text_decoration_style: TextDecorationStyle::Solid,
    text_decoration_color: Color::BLACK,
    cursor: Cursor::Auto,
    position: Position::Static,
    inset: Edges::all(LengthPercentageAuto::Auto),
    z_index: None,
    visibility: Visibility::Visible,
    overflow_x: Overflow::Visible,
    overflow_y: Overflow::Visible,
    opacity: 1.0,
    vertical_align: VerticalAlign::Baseline,
    text_indent: LengthPercentage::Px(0.0),
    word_spacing: 0.0,
    letter_spacing: 0.0,
    box_sizing: BoxSizing::ContentBox,
    min_width: LengthPercentageAuto::Auto,
    max_width: LengthPercentageAuto::Auto,
    min_height: LengthPercentageAuto::Auto,
    max_height: LengthPercentageAuto::Auto,
    background_image: Arc::new([BackgroundImage::None]),
    background_position: Arc::new([BackgroundPosition::default()]),
    background_size: Arc::new([BackgroundSize::default()]),
    background_repeat: Arc::new([BackgroundRepeat::default()]),
    appearance: Appearance::Auto,
    float: Float::None,
    clear: Clear::None,
    content: None,
    column_width: LengthPercentageAuto::Auto,
    column_count: None,
    column_gap: LengthPercentageAuto::Auto,
    border_radius: [CornerRadius {
        x: LengthPercentage::Px(0.0),
        y: LengthPercentage::Px(0.0),
    }; 4],
    box_shadow: Arc::new([]),
    filter: Arc::new([]),
    flex_direction: FlexDirection::Row,
    flex_wrap: FlexWrap::NoWrap,
    justify_content: Align::Normal,
    align_items: Align::Normal,
    align_self: Align::Auto,
    align_content: Align::Normal,
    flex_grow: 0.0,
    flex_shrink: 1.0,
    flex_basis: FlexBasis::Size(LengthPercentageAuto::Auto),
    order: 0,
    row_gap: LengthPercentageAuto::Auto,
    text_overflow: TextOverflow::Clip,
    custom_properties: CustomProperties::empty(),
});

impl ComputedStyle {
    /// Every property at its initial value, which is also what the root
    /// element inherits from.
    pub fn initial() -> &'static Self {
        &INITIAL
    }
}

impl ComputedStyle {
    /// The style of an anonymous box inside `parent`: its inherited
    /// properties, and every other property initial.
    pub fn inherited_from(parent: &Self) -> Self {
        let mut style = Self::initial().clone();
        for id in crate::properties::LonghandId::COMPUTE_ORDER {
            if id.inherited() {
                crate::cascade::copy_property(&mut style, parent, id);
            }
        }
        style.custom_properties = parent.custom_properties.clone();
        style
    }

    /// Whether the box lays its children out as flex items.
    pub fn is_flex_container(&self) -> bool {
        matches!(self.display, Display::Flex | Display::InlineFlex)
    }

    /// Whether the box lays its content out in columns.
    pub fn is_multicol(&self) -> bool {
        self.column_width != LengthPercentageAuto::Auto || self.column_count.is_some()
    }

    /// Whether the box clips its content to its padding box.
    pub fn clips_overflow(&self) -> bool {
        self.overflow_x.clips() || self.overflow_y.clips()
    }

    /// Whether the element makes a stacking context: a positioned element
    /// with a `z-index`, or one that's translucent.
    pub fn is_stacking_context(&self) -> bool {
        (self.position.is_positioned() && self.z_index.is_some()) || self.opacity < 1.0
    }
}

impl ComputedStyle {
    /// The background layers, top first: each image with the position,
    /// size and repeat that go with it.
    pub fn background_layers(
        &self,
    ) -> impl Iterator<
        Item = (
            &BackgroundImage,
            BackgroundPosition,
            BackgroundSize,
            BackgroundRepeat,
        ),
    > {
        self.background_image
            .iter()
            .enumerate()
            .map(move |(i, image)| {
                (
                    image,
                    nth(&self.background_position, i),
                    nth(&self.background_size, i),
                    nth(&self.background_repeat, i),
                )
            })
    }
}

/// The `i`th entry of a layer list, which repeats to cover every layer.
fn nth<T: Copy>(list: &[T], i: usize) -> T {
    list[i % list.len()]
}

impl Default for ComputedStyle {
    fn default() -> Self {
        INITIAL.clone()
    }
}
