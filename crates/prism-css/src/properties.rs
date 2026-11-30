//! Supported properties, and parsing declarations (including shorthands)
//! into longhand values.

use std::sync::Arc;

use cssparser::{Parser, match_ignore_ascii_case};

use crate::background::{
    BackgroundRepeat, SpecifiedImage, SpecifiedPosition, SpecifiedSize, parse_image,
    parse_position, parse_repeat, parse_shorthand, parse_size,
};
use crate::color::{SpecifiedColor, parse_color};
use crate::custom::UnparsedValue;
use crate::effects::{
    Corner, FilterFunction, SpecifiedRadius, SpecifiedShadow, parse_border_radius,
    parse_box_shadow, parse_corner, parse_filter,
};
use crate::flex::{
    Align, AlignProperty, FlexDirection, FlexWrap, flex_direction_keyword, flex_wrap_keyword,
    parse_align, parse_flex_factor,
};
use crate::values::{Appearance, BoxSizing, appearance_keyword, box_sizing_keyword};
use crate::values::{
    BorderStyle, Cursor, Display, FontFamily, FontStyle, Length, LengthRules, ListStyleType,
    Overflow, Position, Side, SpecifiedFontSize, SpecifiedFontWeight, SpecifiedLength,
    SpecifiedLineHeight, SpecifiedVerticalAlign, TextAlign, TextDecorationLine,
    TextDecorationStyle, Visibility, WhiteSpace, border_style_keyword, display_keyword,
    font_style_keyword, list_style_type_keyword, overflow_keyword, parse_border_width,
    parse_cursor, parse_font_family, parse_font_size, parse_font_weight, parse_keyword,
    parse_length, parse_line_height, parse_opacity, parse_spacing, parse_text_decoration_line,
    parse_vertical_align, parse_z_index, position_keyword, text_align_keyword,
    text_decoration_style_keyword, visibility_keyword, white_space_keyword,
};
use crate::values::{Clear, Float, clear_keyword, float_keyword};
use crate::values::{TextOverflow, text_overflow_keyword};

/// A supported longhand property.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum LonghandId {
    Display,
    Color,
    BackgroundColor,
    Margin(Side),
    Padding(Side),
    BorderWidth(Side),
    BorderStyle(Side),
    BorderColor(Side),
    Width,
    Height,
    FontSize,
    FontWeight,
    FontStyle,
    FontFamily,
    LineHeight,
    TextAlign,
    WhiteSpace,
    ListStyleType,
    TextDecorationLine,
    TextDecorationStyle,
    TextDecorationColor,
    Cursor,
    Position,
    Inset(Side),
    ZIndex,
    Visibility,
    OverflowX,
    OverflowY,
    Opacity,
    VerticalAlign,
    TextIndent,
    WordSpacing,
    LetterSpacing,
    BoxSizing,
    MinWidth,
    MaxWidth,
    MinHeight,
    MaxHeight,
    BackgroundImage,
    BackgroundPosition,
    BackgroundSize,
    BackgroundRepeat,
    Appearance,
    Float,
    Clear,
    Content,
    ColumnWidth,
    ColumnCount,
    ColumnGap,
    BorderRadius(Corner),
    BoxShadow,
    Filter,
    FlexDirection,
    FlexWrap,
    JustifyContent,
    AlignItems,
    AlignSelf,
    AlignContent,
    FlexGrow,
    FlexShrink,
    FlexBasis,
    Order,
    RowGap,
    TextOverflow,
}

fn sides(f: fn(Side) -> LonghandId) -> [LonghandId; 4] {
    [f(Side::Top), f(Side::Right), f(Side::Bottom), f(Side::Left)]
}

impl LonghandId {
    pub(crate) const COUNT: usize = 85;

    /// Every longhand, in the order they're computed: font-size first since
    /// em lengths depend on it, then color for `currentcolor`, then border
    /// styles, which decide whether border widths count.
    pub(crate) const COMPUTE_ORDER: [Self; Self::COUNT] = {
        use Side::{Bottom, Left, Right, Top};
        [
            Self::FontSize,
            Self::Color,
            Self::BorderStyle(Top),
            Self::BorderStyle(Right),
            Self::BorderStyle(Bottom),
            Self::BorderStyle(Left),
            Self::Display,
            Self::BackgroundColor,
            Self::Width,
            Self::Height,
            Self::FontWeight,
            Self::FontStyle,
            Self::FontFamily,
            Self::LineHeight,
            Self::TextAlign,
            Self::WhiteSpace,
            Self::ListStyleType,
            Self::TextDecorationLine,
            Self::TextDecorationStyle,
            Self::TextDecorationColor,
            Self::Cursor,
            Self::Margin(Top),
            Self::Margin(Right),
            Self::Margin(Bottom),
            Self::Margin(Left),
            Self::Padding(Top),
            Self::Padding(Right),
            Self::Padding(Bottom),
            Self::Padding(Left),
            Self::BorderWidth(Top),
            Self::BorderWidth(Right),
            Self::BorderWidth(Bottom),
            Self::BorderWidth(Left),
            Self::BorderColor(Top),
            Self::BorderColor(Right),
            Self::BorderColor(Bottom),
            Self::BorderColor(Left),
            Self::Position,
            Self::Inset(Top),
            Self::Inset(Right),
            Self::Inset(Bottom),
            Self::Inset(Left),
            Self::ZIndex,
            Self::Visibility,
            Self::OverflowX,
            Self::OverflowY,
            Self::Opacity,
            Self::VerticalAlign,
            Self::TextIndent,
            Self::WordSpacing,
            Self::LetterSpacing,
            Self::BoxSizing,
            Self::MinWidth,
            Self::MaxWidth,
            Self::MinHeight,
            Self::MaxHeight,
            Self::BackgroundImage,
            Self::BackgroundPosition,
            Self::BackgroundSize,
            Self::BackgroundRepeat,
            Self::Appearance,
            Self::Float,
            Self::Clear,
            Self::Content,
            Self::ColumnWidth,
            Self::ColumnCount,
            Self::ColumnGap,
            Self::BorderRadius(Corner::TopLeft),
            Self::BorderRadius(Corner::TopRight),
            Self::BorderRadius(Corner::BottomRight),
            Self::BorderRadius(Corner::BottomLeft),
            Self::BoxShadow,
            Self::Filter,
            Self::FlexDirection,
            Self::FlexWrap,
            Self::JustifyContent,
            Self::AlignItems,
            Self::AlignSelf,
            Self::AlignContent,
            Self::FlexGrow,
            Self::FlexShrink,
            Self::FlexBasis,
            Self::Order,
            Self::RowGap,
            Self::TextOverflow,
        ]
    };

    /// A dense index from 0 to [`Self::COUNT`].
    pub(crate) fn index(self) -> usize {
        let side = |side: Side| side as usize;
        match self {
            Self::Display => 0,
            Self::Color => 1,
            Self::BackgroundColor => 2,
            Self::Width => 3,
            Self::Height => 4,
            Self::FontSize => 5,
            Self::FontWeight => 6,
            Self::FontStyle => 7,
            Self::FontFamily => 8,
            Self::LineHeight => 9,
            Self::TextAlign => 10,
            Self::WhiteSpace => 11,
            Self::ListStyleType => 12,
            Self::Margin(s) => 13 + side(s),
            Self::Padding(s) => 17 + side(s),
            Self::BorderWidth(s) => 21 + side(s),
            Self::BorderStyle(s) => 25 + side(s),
            Self::BorderColor(s) => 29 + side(s),
            Self::TextDecorationLine => 33,
            Self::TextDecorationStyle => 34,
            Self::TextDecorationColor => 35,
            Self::Cursor => 36,
            Self::Position => 37,
            Self::Inset(s) => 38 + side(s),
            Self::ZIndex => 42,
            Self::Visibility => 43,
            Self::OverflowX => 44,
            Self::OverflowY => 45,
            Self::Opacity => 46,
            Self::VerticalAlign => 47,
            Self::TextIndent => 48,
            Self::WordSpacing => 49,
            Self::LetterSpacing => 50,
            Self::BoxSizing => 51,
            Self::MinWidth => 52,
            Self::MaxWidth => 53,
            Self::MinHeight => 54,
            Self::MaxHeight => 55,
            Self::BackgroundImage => 56,
            Self::BackgroundPosition => 57,
            Self::BackgroundSize => 58,
            Self::BackgroundRepeat => 59,
            Self::Appearance => 60,
            Self::Float => 61,
            Self::Clear => 62,
            Self::Content => 63,
            Self::ColumnWidth => 64,
            Self::ColumnCount => 65,
            Self::ColumnGap => 66,
            Self::BorderRadius(corner) => 67 + corner as usize,
            Self::BoxShadow => 71,
            Self::Filter => 72,
            Self::FlexDirection => 73,
            Self::FlexWrap => 74,
            Self::JustifyContent => 75,
            Self::AlignItems => 76,
            Self::AlignSelf => 77,
            Self::AlignContent => 78,
            Self::FlexGrow => 79,
            Self::FlexShrink => 80,
            Self::FlexBasis => 81,
            Self::Order => 82,
            Self::RowGap => 83,
            Self::TextOverflow => 84,
        }
    }

    /// Whether the property inherits by default.
    pub(crate) fn inherited(self) -> bool {
        matches!(
            self,
            Self::Color
                | Self::FontSize
                | Self::FontWeight
                | Self::FontStyle
                | Self::FontFamily
                | Self::LineHeight
                | Self::TextAlign
                | Self::WhiteSpace
                | Self::ListStyleType
                | Self::Cursor
                | Self::Visibility
                | Self::TextIndent
                | Self::WordSpacing
                | Self::LetterSpacing
        )
    }
}

/// `inherit`, `initial` and friends, which every property accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CssWideKeyword {
    Inherit,
    Initial,
    /// Also used for `revert` and `revert-layer`, since there are no user
    /// styles or layers to revert to.
    Unset,
}

/// A longhand's value as written.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SpecifiedValue {
    CssWide(CssWideKeyword),
    Display(Display),
    Color(SpecifiedColor),
    Length(SpecifiedLength),
    BorderWidth(Length),
    BorderStyle(BorderStyle),
    FontSize(SpecifiedFontSize),
    FontWeight(SpecifiedFontWeight),
    FontStyle(FontStyle),
    FontFamily(Arc<[FontFamily]>),
    LineHeight(SpecifiedLineHeight),
    TextAlign(TextAlign),
    WhiteSpace(WhiteSpace),
    ListStyleType(ListStyleType),
    TextDecorationLine(TextDecorationLine),
    TextDecorationStyle(TextDecorationStyle),
    Cursor(Cursor),
    Position(Position),
    ZIndex(Option<i32>),
    Visibility(Visibility),
    Overflow(Overflow),
    Opacity(f32),
    VerticalAlign(SpecifiedVerticalAlign),
    /// `word-spacing` or `letter-spacing`.
    Spacing(Length),
    BoxSizing(BoxSizing),
    BackgroundImages(Arc<[SpecifiedImage]>),
    BackgroundPositions(Arc<[SpecifiedPosition]>),
    BackgroundSizes(Arc<[SpecifiedSize]>),
    BackgroundRepeats(Arc<[BackgroundRepeat]>),
    Appearance(Appearance),
    Float(Float),
    Clear(Clear),
    /// `content`: the text generated, or `None` for `normal` and `none`.
    Content(Option<Arc<str>>),
    /// `column-count`: `None` for `auto`.
    ColumnCount(Option<u32>),
    /// A corner's horizontal and vertical radii.
    Radius(SpecifiedRadius),
    /// `box-shadow`: empty for `none`.
    BoxShadow(Arc<[SpecifiedShadow]>),
    /// `filter`: empty for `none`.
    Filter(Arc<[FilterFunction]>),
    FlexDirection(FlexDirection),
    FlexWrap(FlexWrap),
    Align(Align),
    /// `flex-grow` or `flex-shrink`.
    FlexFactor(f32),
    /// `flex-basis`: `None` for `content`.
    FlexBasis(Option<SpecifiedLength>),
    Order(i32),
    TextOverflow(TextOverflow),
    /// A value with `var()` in it, parsed once its element's custom
    /// properties are known.
    Unparsed(Arc<UnparsedValue>),
}

/// One longhand declaration, after shorthand expansion.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Declaration {
    pub id: LonghandId,
    pub value: SpecifiedValue,
    pub important: bool,
}

type Longhands = Vec<(LonghandId, SpecifiedValue)>;

/// The longhands a property name sets, or `None` if it isn't supported.
pub(crate) fn longhands_of(name: &str) -> Option<Vec<LonghandId>> {
    use LonghandId as L;
    let side = |name: &str| match name {
        "top" => Some(Side::Top),
        "right" => Some(Side::Right),
        "bottom" => Some(Side::Bottom),
        "left" => Some(Side::Left),
        _ => None,
    };
    let one = |id| Some(vec![id]);
    match name {
        "display" => one(L::Display),
        "color" => one(L::Color),
        "background-color" => one(L::BackgroundColor),
        "background" => Some(vec![
            L::BackgroundColor,
            L::BackgroundImage,
            L::BackgroundPosition,
            L::BackgroundSize,
            L::BackgroundRepeat,
        ]),
        "background-image" => one(L::BackgroundImage),
        "background-position" => one(L::BackgroundPosition),
        "background-size" | "-webkit-background-size" => one(L::BackgroundSize),
        "background-repeat" => one(L::BackgroundRepeat),
        "appearance" | "-webkit-appearance" | "-moz-appearance" => one(L::Appearance),
        "float" => one(L::Float),
        "clear" => one(L::Clear),
        "content" => one(L::Content),
        "column-width" | "-webkit-column-width" | "-moz-column-width" => one(L::ColumnWidth),
        "column-count" | "-webkit-column-count" | "-moz-column-count" => one(L::ColumnCount),
        "columns" | "-webkit-columns" | "-moz-columns" => {
            Some(vec![L::ColumnWidth, L::ColumnCount])
        }
        "column-gap" | "-webkit-column-gap" | "-moz-column-gap" | "grid-column-gap" => {
            one(L::ColumnGap)
        }
        "border-radius" | "-webkit-border-radius" | "-moz-border-radius" => {
            Some(Corner::ALL.map(L::BorderRadius).to_vec())
        }
        "box-shadow" | "-webkit-box-shadow" | "-moz-box-shadow" => one(L::BoxShadow),
        "filter" | "-webkit-filter" => one(L::Filter),
        "flex-direction" | "-webkit-flex-direction" => one(L::FlexDirection),
        "flex-wrap" | "-webkit-flex-wrap" => one(L::FlexWrap),
        "flex-flow" | "-webkit-flex-flow" => Some(vec![L::FlexDirection, L::FlexWrap]),
        "justify-content" | "-webkit-justify-content" => one(L::JustifyContent),
        "align-items" | "-webkit-align-items" => one(L::AlignItems),
        "align-self" | "-webkit-align-self" => one(L::AlignSelf),
        "align-content" | "-webkit-align-content" => one(L::AlignContent),
        "flex-grow" | "-webkit-flex-grow" => one(L::FlexGrow),
        "flex-shrink" | "-webkit-flex-shrink" => one(L::FlexShrink),
        "flex-basis" | "-webkit-flex-basis" => one(L::FlexBasis),
        "flex" | "-webkit-flex" => Some(vec![L::FlexGrow, L::FlexShrink, L::FlexBasis]),
        "order" | "-webkit-order" => one(L::Order),
        "row-gap" | "grid-row-gap" => one(L::RowGap),
        "text-overflow" => one(L::TextOverflow),
        "gap" | "grid-gap" => Some(vec![L::RowGap, L::ColumnGap]),
        "width" => one(L::Width),
        "height" => one(L::Height),
        "font-size" => one(L::FontSize),
        "font-weight" => one(L::FontWeight),
        "font-style" => one(L::FontStyle),
        "font-family" => one(L::FontFamily),
        "line-height" => one(L::LineHeight),
        "text-align" => one(L::TextAlign),
        "white-space" => one(L::WhiteSpace),
        "list-style-type" | "list-style" => one(L::ListStyleType),
        "text-decoration-line" => one(L::TextDecorationLine),
        "text-decoration-style" => one(L::TextDecorationStyle),
        "text-decoration-color" => one(L::TextDecorationColor),
        "text-decoration" => Some(vec![
            L::TextDecorationLine,
            L::TextDecorationStyle,
            L::TextDecorationColor,
        ]),
        "cursor" => one(L::Cursor),
        "position" => one(L::Position),
        "top" => one(L::Inset(Side::Top)),
        "right" => one(L::Inset(Side::Right)),
        "bottom" => one(L::Inset(Side::Bottom)),
        "left" => one(L::Inset(Side::Left)),
        "inset" => Some(sides(L::Inset).to_vec()),
        "z-index" => one(L::ZIndex),
        "visibility" => one(L::Visibility),
        "overflow" => Some(vec![L::OverflowX, L::OverflowY]),
        "overflow-x" => one(L::OverflowX),
        "overflow-y" => one(L::OverflowY),
        "opacity" => one(L::Opacity),
        "vertical-align" => one(L::VerticalAlign),
        "text-indent" => one(L::TextIndent),
        "word-spacing" => one(L::WordSpacing),
        "letter-spacing" => one(L::LetterSpacing),
        "box-sizing" | "-webkit-box-sizing" | "-moz-box-sizing" => one(L::BoxSizing),
        "min-width" => one(L::MinWidth),
        "max-width" => one(L::MaxWidth),
        "min-height" => one(L::MinHeight),
        "max-height" => one(L::MaxHeight),
        "font" => Some(vec![
            L::FontStyle,
            L::FontWeight,
            L::FontSize,
            L::LineHeight,
            L::FontFamily,
        ]),
        "margin" => Some(sides(L::Margin).to_vec()),
        "padding" => Some(sides(L::Padding).to_vec()),
        "border-width" => Some(sides(L::BorderWidth).to_vec()),
        "border-style" => Some(sides(L::BorderStyle).to_vec()),
        "border-color" => Some(sides(L::BorderColor).to_vec()),
        "border" => Some(
            [
                sides(L::BorderWidth),
                sides(L::BorderStyle),
                sides(L::BorderColor),
            ]
            .concat(),
        ),
        _ => {
            if let Some(s) = name.strip_prefix("margin-").and_then(side) {
                return one(L::Margin(s));
            }
            if let Some(s) = name.strip_prefix("padding-").and_then(side) {
                return one(L::Padding(s));
            }
            let rest = name.strip_prefix("border-")?;
            if let Some(corner) = rest.strip_suffix("-radius").and_then(Corner::from_name) {
                return one(L::BorderRadius(corner));
            }
            if let Some(s) = side(rest) {
                return Some(vec![
                    L::BorderWidth(s),
                    L::BorderStyle(s),
                    L::BorderColor(s),
                ]);
            }
            let (s, part) = rest.split_once('-')?;
            let s = side(s)?;
            match part {
                "width" => one(L::BorderWidth(s)),
                "style" => one(L::BorderStyle(s)),
                "color" => one(L::BorderColor(s)),
                _ => None,
            }
        }
    }
}

/// Parses the value of the property `name` (already lowercase) into
/// longhands. The value must use all of `input`, which excludes any
/// `!important`.
pub(crate) fn parse_property(name: &str, input: &mut Parser) -> Result<Longhands, ()> {
    use LonghandId as L;
    let ids = longhands_of(name).ok_or(())?;
    if let Ok(keyword) = input.try_parse(parse_css_wide_keyword) {
        return Ok(ids
            .into_iter()
            .map(|id| (id, SpecifiedValue::CssWide(keyword)))
            .collect());
    }
    let longhands = match name {
        "background" => parse_background(input)?,
        "list-style" => vec![(L::ListStyleType, parse_list_style(input)?)],
        "font" => parse_font(input)?,
        "text-decoration" => parse_text_decoration(input)?,
        "columns" | "-webkit-columns" | "-moz-columns" => {
            // `<column-width> || <column-count>`, either `auto`.
            let (mut width, mut count) = (None, None);
            let mut autos = 0;
            while !input.is_exhausted() {
                if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
                    autos += 1;
                } else if count.is_none()
                    && let Ok(n) = input.try_parse(|i| i.expect_integer())
                {
                    count = Some(n.max(1) as u32);
                } else if width.is_none() {
                    width = Some(length(
                        input,
                        LengthRules {
                            percent: false,
                            auto: false,
                            negative: false,
                        },
                    )?);
                } else {
                    return Err(());
                }
            }
            if autos + usize::from(width.is_some()) + usize::from(count.is_some()) == 0 {
                return Err(());
            }
            vec![
                (
                    L::ColumnWidth,
                    width.unwrap_or(SpecifiedValue::Length(SpecifiedLength::Auto)),
                ),
                (L::ColumnCount, SpecifiedValue::ColumnCount(count)),
            ]
        }
        "border-radius" | "-webkit-border-radius" | "-moz-border-radius" => ids
            .into_iter()
            .zip(parse_border_radius(input)?.map(SpecifiedValue::Radius))
            .collect(),
        "flex" | "-webkit-flex" => parse_flex(input)?,
        "flex-flow" | "-webkit-flex-flow" => {
            let (mut direction, mut wrap) = (None, None);
            while !input.is_exhausted() {
                let name = input.expect_ident_cloned().map_err(|_| ())?;
                let name = name.to_ascii_lowercase();
                if direction.is_none()
                    && let Some(value) = flex_direction_keyword(&name)
                {
                    direction = Some(value);
                } else if wrap.is_none()
                    && let Some(value) = flex_wrap_keyword(&name)
                {
                    wrap = Some(value);
                } else {
                    return Err(());
                }
            }
            if direction.is_none() && wrap.is_none() {
                return Err(());
            }
            vec![
                (
                    L::FlexDirection,
                    SpecifiedValue::FlexDirection(direction.unwrap_or_default()),
                ),
                (
                    L::FlexWrap,
                    SpecifiedValue::FlexWrap(wrap.unwrap_or_default()),
                ),
            ]
        }
        "gap" | "grid-gap" => {
            let row = parse_longhand(L::RowGap, input)?;
            let column = if input.is_exhausted() {
                row.clone()
            } else {
                parse_longhand(L::ColumnGap, input)?
            };
            vec![(L::RowGap, row), (L::ColumnGap, column)]
        }
        "overflow" => {
            let x = parse_keyword(input, overflow_keyword)?;
            let y = input
                .try_parse(|i| {
                    parse_keyword(i, overflow_keyword)
                        .map_err(|()| i.new_error_for_next_token::<()>())
                })
                .unwrap_or(x);
            vec![
                (L::OverflowX, SpecifiedValue::Overflow(x)),
                (L::OverflowY, SpecifiedValue::Overflow(y)),
            ]
        }
        "margin" | "padding" | "border-width" | "border-style" | "border-color" | "inset" => {
            let longhand = ids[0];
            let values = parse_four_sides(input, |i| parse_longhand(longhand, i))?;
            ids.into_iter().zip(values).collect()
        }
        "border" => {
            let side = parse_border_side(input)?;
            ids.into_iter()
                .zip(
                    side.into_iter()
                        .flat_map(|value| std::iter::repeat_n(value, 4)),
                )
                .collect()
        }
        _ if ids.len() == 3 => ids.into_iter().zip(parse_border_side(input)?).collect(),
        _ => vec![(ids[0], parse_longhand(ids[0], input)?)],
    };
    input.expect_exhausted().map_err(|_| ())?;
    Ok(longhands)
}

fn parse_css_wide_keyword<'i>(
    input: &mut Parser<'i>,
) -> Result<CssWideKeyword, cssparser::ParseError<()>> {
    let keyword = {
        let name = input.expect_ident()?;
        match_ignore_ascii_case! { name,
            "inherit" => CssWideKeyword::Inherit,
            "initial" => CssWideKeyword::Initial,
            "unset" | "revert" | "revert-layer" => CssWideKeyword::Unset,
            _ => return Err(cssparser::ParseError::custom(())),
        }
    };
    input.expect_exhausted()?;
    Ok(keyword)
}

/// Parses one value of `id`.
fn parse_longhand(id: LonghandId, input: &mut Parser) -> Result<SpecifiedValue, ()> {
    use LonghandId as L;
    Ok(match id {
        L::Display => SpecifiedValue::Display(parse_keyword(input, display_keyword)?),
        L::Color | L::BackgroundColor | L::BorderColor(_) | L::TextDecorationColor => {
            SpecifiedValue::Color(parse_color(input)?)
        }
        L::Margin(_) => length(
            input,
            LengthRules {
                percent: true,
                auto: true,
                negative: true,
            },
        )?,
        L::Padding(_) => length(
            input,
            LengthRules {
                percent: true,
                ..Default::default()
            },
        )?,
        L::Width | L::Height => length(
            input,
            LengthRules {
                percent: true,
                auto: true,
                negative: false,
            },
        )?,
        L::BorderWidth(_) => SpecifiedValue::BorderWidth(parse_border_width(input)?),
        L::BorderStyle(_) => {
            SpecifiedValue::BorderStyle(parse_keyword(input, border_style_keyword)?)
        }
        L::FontSize => SpecifiedValue::FontSize(parse_font_size(input)?),
        L::FontWeight => SpecifiedValue::FontWeight(parse_font_weight(input)?),
        L::FontStyle => SpecifiedValue::FontStyle(parse_keyword(input, font_style_keyword)?),
        L::FontFamily => SpecifiedValue::FontFamily(parse_font_family(input)?.into()),
        L::LineHeight => SpecifiedValue::LineHeight(parse_line_height(input)?),
        L::TextAlign => SpecifiedValue::TextAlign(parse_keyword(input, text_align_keyword)?),
        L::WhiteSpace => SpecifiedValue::WhiteSpace(parse_keyword(input, white_space_keyword)?),
        L::ListStyleType => {
            SpecifiedValue::ListStyleType(parse_keyword(input, list_style_type_keyword)?)
        }
        L::TextDecorationLine => {
            SpecifiedValue::TextDecorationLine(parse_text_decoration_line(input)?)
        }
        L::TextDecorationStyle => SpecifiedValue::TextDecorationStyle(parse_keyword(
            input,
            text_decoration_style_keyword,
        )?),
        L::Cursor => SpecifiedValue::Cursor(parse_cursor(input)?),
        L::Position => SpecifiedValue::Position(parse_keyword(input, position_keyword)?),
        L::Inset(_) => length(
            input,
            LengthRules {
                percent: true,
                auto: true,
                negative: true,
            },
        )?,
        L::ZIndex => SpecifiedValue::ZIndex(parse_z_index(input)?),
        L::Visibility => SpecifiedValue::Visibility(parse_keyword(input, visibility_keyword)?),
        L::OverflowX | L::OverflowY => {
            SpecifiedValue::Overflow(parse_keyword(input, overflow_keyword)?)
        }
        L::Opacity => SpecifiedValue::Opacity(parse_opacity(input)?),
        L::VerticalAlign => SpecifiedValue::VerticalAlign(parse_vertical_align(input)?),
        L::TextIndent => length(
            input,
            LengthRules {
                percent: true,
                auto: false,
                negative: true,
            },
        )?,
        L::WordSpacing | L::LetterSpacing => SpecifiedValue::Spacing(parse_spacing(input)?),
        L::BoxSizing => SpecifiedValue::BoxSizing(parse_keyword(input, box_sizing_keyword)?),
        L::BackgroundImage => SpecifiedValue::BackgroundImages(list(input, parse_image)?),
        L::BackgroundPosition => SpecifiedValue::BackgroundPositions(list(input, parse_position)?),
        L::BackgroundSize => SpecifiedValue::BackgroundSizes(list(input, parse_size)?),
        L::BackgroundRepeat => SpecifiedValue::BackgroundRepeats(list(input, parse_repeat)?),
        L::Appearance => SpecifiedValue::Appearance(parse_keyword(input, appearance_keyword)?),
        L::Float => SpecifiedValue::Float(parse_keyword(input, float_keyword)?),
        L::BorderRadius(_) => SpecifiedValue::Radius(parse_corner(input)?),
        L::BoxShadow => SpecifiedValue::BoxShadow(parse_box_shadow(input)?.into()),
        L::Filter => SpecifiedValue::Filter(parse_filter(input)?.into()),
        L::Clear => SpecifiedValue::Clear(parse_keyword(input, clear_keyword)?),
        L::Content => SpecifiedValue::Content(parse_content(input)?),
        L::ColumnWidth => length(
            input,
            LengthRules {
                percent: false,
                auto: true,
                negative: false,
            },
        )?,
        L::ColumnCount => {
            if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
                SpecifiedValue::ColumnCount(None)
            } else {
                let n = input.expect_integer().map_err(|_| ())?;
                if n < 1 {
                    return Err(());
                }
                SpecifiedValue::ColumnCount(Some(n as u32))
            }
        }
        L::FlexDirection => {
            SpecifiedValue::FlexDirection(parse_keyword(input, flex_direction_keyword)?)
        }
        L::FlexWrap => SpecifiedValue::FlexWrap(parse_keyword(input, flex_wrap_keyword)?),
        L::JustifyContent => {
            SpecifiedValue::Align(parse_align(input, AlignProperty::JustifyContent)?)
        }
        L::AlignItems => SpecifiedValue::Align(parse_align(input, AlignProperty::AlignItems)?),
        L::AlignSelf => SpecifiedValue::Align(parse_align(input, AlignProperty::AlignSelf)?),
        L::AlignContent => SpecifiedValue::Align(parse_align(input, AlignProperty::AlignContent)?),
        L::FlexGrow | L::FlexShrink => SpecifiedValue::FlexFactor(parse_flex_factor(input)?),
        L::FlexBasis => SpecifiedValue::FlexBasis(parse_flex_basis(input)?),
        L::Order => SpecifiedValue::Order(input.expect_integer().map_err(|_| ())?),
        L::TextOverflow => {
            // One value is for the line's end; with two, the second is,
            // and lines only overflow at the end in left-to-right text.
            let first = parse_keyword(input, text_overflow_keyword)?;
            let end = input
                .try_parse(|i| {
                    parse_keyword(i, text_overflow_keyword)
                        .map_err(|()| i.new_error_for_next_token::<()>())
                })
                .unwrap_or(first);
            SpecifiedValue::TextOverflow(end)
        }
        L::ColumnGap | L::RowGap => {
            if input
                .try_parse(|i| i.expect_ident_matching("normal"))
                .is_ok()
            {
                SpecifiedValue::Length(SpecifiedLength::Auto)
            } else {
                length(
                    input,
                    LengthRules {
                        percent: true,
                        auto: false,
                        negative: false,
                    },
                )?
            }
        }
        L::MinWidth | L::MinHeight | L::MaxWidth | L::MaxHeight => {
            // `auto` for minimums and `none` for maximums both mean no
            // limit; content-based keywords count as no limit too.
            let is_max = matches!(id, L::MaxWidth | L::MaxHeight);
            let none = input.try_parse(|i| {
                let name = i.expect_ident_cloned()?;
                match_ignore_ascii_case! { &name,
                    "auto" if !is_max => Ok(()),
                    "none" if is_max => Ok(()),
                    "min-content" | "max-content" | "fit-content" | "-webkit-fit-content"
                        | "-moz-fit-content" => Ok(()),
                    _ => Err(cssparser::ParseError::<()>::custom(())),
                }
            });
            if none.is_ok() {
                SpecifiedValue::Length(SpecifiedLength::Auto)
            } else {
                length(
                    input,
                    LengthRules {
                        percent: true,
                        auto: false,
                        negative: false,
                    },
                )?
            }
        }
    })
}

/// One to four values, expanded to top, right, bottom, left.
fn parse_four_sides(
    input: &mut Parser,
    mut parse: impl FnMut(&mut Parser) -> Result<SpecifiedValue, ()>,
) -> Result<[SpecifiedValue; 4], ()> {
    let mut values = vec![parse(input)?];
    while values.len() < 4 {
        match input.try_parse(|i| parse(i).map_err(|()| cssparser::ParseError::<()>::custom(()))) {
            Ok(value) => values.push(value),
            Err(_) => break,
        }
    }
    let at = |i: usize| values[i].clone();
    Ok(match values.len() {
        1 => [at(0), at(0), at(0), at(0)],
        2 => [at(0), at(1), at(0), at(1)],
        3 => [at(0), at(1), at(2), at(1)],
        _ => [at(0), at(1), at(2), at(3)],
    })
}

/// `<width> || <style> || <color>` for `border` and `border-<side>`; parts
/// left out reset to their initial values.
fn parse_border_side(input: &mut Parser) -> Result<[SpecifiedValue; 3], ()> {
    let (mut width, mut style, mut color) = (None, None, None);
    while !input.is_exhausted() {
        if width.is_none()
            && let Ok(w) = input.try_parse(|i| {
                parse_border_width(i).map_err(|()| i.new_error_for_next_token::<()>())
            })
        {
            width = Some(w);
        } else if style.is_none()
            && let Ok(s) = input.try_parse(|i| {
                parse_keyword(i, border_style_keyword)
                    .map_err(|()| i.new_error_for_next_token::<()>())
            })
        {
            style = Some(s);
        } else if color.is_none()
            && let Ok(c) =
                input.try_parse(|i| parse_color(i).map_err(|()| i.new_error_for_next_token::<()>()))
        {
            color = Some(c);
        } else {
            return Err(());
        }
    }
    if width.is_none() && style.is_none() && color.is_none() {
        return Err(());
    }
    Ok([
        SpecifiedValue::BorderWidth(
            width.unwrap_or(Length::Px(crate::values::MEDIUM_BORDER_WIDTH)),
        ),
        SpecifiedValue::BorderStyle(style.unwrap_or(BorderStyle::None)),
        SpecifiedValue::Color(color.unwrap_or(SpecifiedColor::CurrentColor)),
    ])
}

/// `content`: `normal`, `none`, or the text of strings and quotes run
/// together. Counters and `attr()` aren't supported, so they generate
/// nothing; an alternative text after `/` is skipped.
fn parse_content(input: &mut Parser) -> Result<Option<Arc<str>>, ()> {
    if input
        .try_parse(|i| {
            let name = i.expect_ident_cloned()?;
            match_ignore_ascii_case! { &name,
                "normal" | "none" => Ok(()),
                _ => Err(cssparser::ParseError::<()>::custom(())),
            }
        })
        .is_ok()
    {
        input.expect_exhausted().map_err(|_| ())?;
        return Ok(None);
    }
    let mut text = String::new();
    let mut any = false;
    while !input.is_exhausted() {
        let token = input.next().map_err(|_| ())?.clone();
        match token {
            cssparser::Token::QuotedString(s) => text.push_str(&s),
            cssparser::Token::Ident(ref name) => match_ignore_ascii_case! { name,
                "open-quote" => text.push('\u{201c}'),
                "close-quote" => text.push('\u{201d}'),
                "no-open-quote" | "no-close-quote" => {},
                _ => return Err(()),
            },
            cssparser::Token::Function(ref name) => {
                match_ignore_ascii_case! { name,
                    "counter" | "counters" | "attr" | "url" => {},
                    _ => return Err(()),
                }
                input
                    .parse_nested_block(|i| {
                        while i.next().is_ok() {}
                        Ok::<_, cssparser::ParseError<()>>(())
                    })
                    .map_err(|_| ())?;
            }
            cssparser::Token::UnquotedUrl(_) => {}
            cssparser::Token::Delim('/') => {
                // The alternative text for speech.
                while input.next().is_ok() {}
                break;
            }
            _ => return Err(()),
        }
        any = true;
    }
    if !any {
        return Err(());
    }
    Ok(Some(text.into()))
}

/// A comma-separated list of `parse`'s values, one per layer.
fn list<T>(input: &mut Parser, parse: fn(&mut Parser) -> Result<T, ()>) -> Result<Arc<[T]>, ()> {
    input
        .parse_comma_separated(|i| parse(i).map_err(|()| cssparser::ParseError::<()>::custom(())))
        .map(Into::into)
        .map_err(|_| ())
}

/// The `background` shorthand: the color, and each layer's image,
/// position, size and repeat. Parts left out reset to their initial values.
fn parse_background(input: &mut Parser) -> Result<Longhands, ()> {
    use LonghandId as L;
    let (layers, color) = parse_shorthand(input)?;
    Ok(vec![
        (L::BackgroundColor, SpecifiedValue::Color(color)),
        (
            L::BackgroundImage,
            SpecifiedValue::BackgroundImages(layers.iter().map(|l| l.image.clone()).collect()),
        ),
        (
            L::BackgroundPosition,
            SpecifiedValue::BackgroundPositions(layers.iter().map(|l| l.position).collect()),
        ),
        (
            L::BackgroundSize,
            SpecifiedValue::BackgroundSizes(layers.iter().map(|l| l.size).collect()),
        ),
        (
            L::BackgroundRepeat,
            SpecifiedValue::BackgroundRepeats(layers.iter().map(|l| l.repeat).collect()),
        ),
    ])
}

/// The `text-decoration` shorthand: `<line> || <style> || <color>`, plus a
/// thickness, which is accepted and ignored. Parts left out reset to their
/// initial values.
fn parse_text_decoration(input: &mut Parser) -> Result<Longhands, ()> {
    use LonghandId as L;
    let (mut line, mut style, mut color, mut thickness) = (None, None, None, false);
    while !input.is_exhausted() {
        if line.is_none()
            && let Ok(l) = input.try_parse(|i| {
                parse_text_decoration_line(i).map_err(|()| i.new_error_for_next_token::<()>())
            })
        {
            line = Some(l);
        } else if style.is_none()
            && let Ok(s) = input.try_parse(|i| {
                parse_keyword(i, text_decoration_style_keyword)
                    .map_err(|()| i.new_error_for_next_token::<()>())
            })
        {
            style = Some(s);
        } else if color.is_none()
            && let Ok(c) =
                input.try_parse(|i| parse_color(i).map_err(|()| i.new_error_for_next_token::<()>()))
        {
            color = Some(c);
        } else if !thickness
            && input
                .try_parse(|i| {
                    if i.try_parse(|i| i.expect_ident_matching("auto")).is_ok()
                        || i.try_parse(|i| i.expect_ident_matching("from-font"))
                            .is_ok()
                    {
                        return Ok(());
                    }
                    parse_length(
                        i,
                        LengthRules {
                            percent: true,
                            ..Default::default()
                        },
                    )
                    .map(drop)
                    .map_err(|()| i.new_error_for_next_token::<()>())
                })
                .is_ok()
        {
            thickness = true;
        } else {
            return Err(());
        }
    }
    if line.is_none() && style.is_none() && color.is_none() && !thickness {
        return Err(());
    }
    Ok(vec![
        (
            L::TextDecorationLine,
            SpecifiedValue::TextDecorationLine(line.unwrap_or_default()),
        ),
        (
            L::TextDecorationStyle,
            SpecifiedValue::TextDecorationStyle(style.unwrap_or_default()),
        ),
        (
            L::TextDecorationColor,
            SpecifiedValue::Color(color.unwrap_or(SpecifiedColor::CurrentColor)),
        ),
    ])
}

/// The `list-style` shorthand, of which only the marker type is supported.
fn parse_list_style(input: &mut Parser) -> Result<SpecifiedValue, ()> {
    let mut kind = None;
    while !input.is_exhausted() {
        let name = input.expect_ident_cloned().map_err(|_| ())?;
        let name = name.to_ascii_lowercase();
        match name.as_str() {
            "inside" | "outside" => {}
            _ => {
                let parsed = list_style_type_keyword(&name).ok_or(())?;
                if kind.replace(parsed).is_some() {
                    return Err(());
                }
            }
        }
    }
    Ok(SpecifiedValue::ListStyleType(kind.unwrap_or_default()))
}

/// The `font` shorthand: `[<style> || <weight> || small-caps]? <size>
/// [/ <line-height>]? <family>`.
fn parse_font(input: &mut Parser) -> Result<Longhands, ()> {
    use LonghandId as L;
    let (mut style, mut weight) = (None, None);
    for _ in 0..3 {
        if input
            .try_parse(|i| i.expect_ident_matching("normal"))
            .is_ok()
            || input
                .try_parse(|i| i.expect_ident_matching("small-caps"))
                .is_ok()
        {
            continue;
        }
        if style.is_none()
            && let Ok(s) = input.try_parse(|i| {
                parse_keyword(i, font_style_keyword)
                    .map_err(|()| i.new_error_for_next_token::<()>())
            })
        {
            style = Some(s);
            continue;
        }
        if weight.is_none()
            && let Ok(w) = input.try_parse(|i| {
                parse_font_weight(i).map_err(|()| i.new_error_for_next_token::<()>())
            })
        {
            weight = Some(w);
            continue;
        }
        break;
    }
    let size = parse_font_size(input)?;
    let line_height = if input.try_parse(|i| i.expect_delim('/')).is_ok() {
        parse_line_height(input)?
    } else {
        SpecifiedLineHeight::Normal
    };
    let family = parse_font_family(input)?;
    Ok(vec![
        (
            L::FontStyle,
            SpecifiedValue::FontStyle(style.unwrap_or_default()),
        ),
        (
            L::FontWeight,
            SpecifiedValue::FontWeight(
                weight.unwrap_or(SpecifiedFontWeight::Absolute(Default::default())),
            ),
        ),
        (L::FontSize, SpecifiedValue::FontSize(size)),
        (L::LineHeight, SpecifiedValue::LineHeight(line_height)),
        (L::FontFamily, SpecifiedValue::FontFamily(family.into())),
    ])
}

fn length(input: &mut Parser, rules: LengthRules) -> Result<SpecifiedValue, ()> {
    parse_length(input, rules).map(SpecifiedValue::Length)
}

/// `flex-basis`: `content`, or a non-negative length, percentage or
/// `auto`. `None` for `content`.
fn parse_flex_basis(input: &mut Parser) -> Result<Option<SpecifiedLength>, ()> {
    if input
        .try_parse(|i| i.expect_ident_matching("content"))
        .is_ok()
    {
        return Ok(None);
    }
    parse_length(
        input,
        LengthRules {
            percent: true,
            auto: true,
            negative: false,
        },
    )
    .map(Some)
}

/// The `flex` shorthand: `none`, or a grow factor with an optional shrink
/// factor, and a basis, either or both, in either order. Left out, the
/// factors are 1 and the basis 0, so `flex: 1` shares space out evenly.
fn parse_flex(input: &mut Parser) -> Result<Longhands, ()> {
    use LonghandId as L;
    let longhands = |grow: f32, shrink: f32, basis: Option<SpecifiedLength>| {
        vec![
            (L::FlexGrow, SpecifiedValue::FlexFactor(grow)),
            (L::FlexShrink, SpecifiedValue::FlexFactor(shrink)),
            (L::FlexBasis, SpecifiedValue::FlexBasis(basis)),
        ]
    };
    if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
        return Ok(longhands(0.0, 0.0, Some(SpecifiedLength::Auto)));
    }
    let (mut factors, mut basis) = (None, None);
    while !input.is_exhausted() {
        if factors.is_none()
            && let Ok(grow) = input.try_parse(|i| {
                parse_flex_factor(i).map_err(|()| i.new_error_for_next_token::<()>())
            })
        {
            let shrink = input
                .try_parse(|i| {
                    parse_flex_factor(i).map_err(|()| i.new_error_for_next_token::<()>())
                })
                .ok();
            factors = Some((grow, shrink.unwrap_or(1.0)));
        } else if basis.is_none() {
            basis = Some(parse_flex_basis(input)?);
        } else {
            return Err(());
        }
    }
    let (grow, shrink) = factors.unwrap_or((1.0, 1.0));
    let basis = basis.unwrap_or(Some(SpecifiedLength::Percent(0.0)));
    if factors.is_none() && basis == Some(SpecifiedLength::Percent(0.0)) {
        return Err(());
    }
    Ok(longhands(grow, shrink, basis))
}
