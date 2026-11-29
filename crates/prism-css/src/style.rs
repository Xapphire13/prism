//! The computed style of an element.

use std::sync::{Arc, LazyLock};

use crate::Color;
use crate::values::{
    BorderSide, Display, Edges, FontFamily, FontStyle, FontWeight, GenericFontFamily,
    LengthPercentage, LengthPercentageAuto, LineHeight, ListStyleType, TextAlign, WhiteSpace,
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
});

impl ComputedStyle {
    /// Every property at its initial value, which is also what the root
    /// element inherits from.
    pub fn initial() -> &'static Self {
        &INITIAL
    }
}

impl Default for ComputedStyle {
    fn default() -> Self {
        INITIAL.clone()
    }
}
