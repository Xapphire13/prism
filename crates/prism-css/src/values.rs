//! Computed value types, and the specified values they're computed from.

use cssparser::{Parser, Token, match_ignore_ascii_case};

/// One side of a box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    /// All sides, in the order CSS shorthands list them.
    pub const ALL: [Self; 4] = [Self::Top, Self::Right, Self::Bottom, Self::Left];
}

/// A value for each side of a box.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges<T> {
    pub top: T,
    pub right: T,
    pub bottom: T,
    pub left: T,
}

impl<T> Edges<T> {
    /// The same value on every side.
    pub const fn all(value: T) -> Self
    where
        T: Copy,
    {
        Self {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }

    pub fn get(&self, side: Side) -> &T {
        match side {
            Side::Top => &self.top,
            Side::Right => &self.right,
            Side::Bottom => &self.bottom,
            Side::Left => &self.left,
        }
    }

    pub fn get_mut(&mut self, side: Side) -> &mut T {
        match side {
            Side::Top => &mut self.top,
            Side::Right => &mut self.right,
            Side::Bottom => &mut self.bottom,
            Side::Left => &mut self.left,
        }
    }
}

/// A length in px, or a percentage that layout resolves against a basis
/// (usually the containing block's width).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LengthPercentage {
    Px(f32),
    /// A fraction of the basis: `50%` is `Percent(0.5)`.
    Percent(f32),
    /// A `calc()` mixing the two: `px` plus `percent` of the basis.
    Calc {
        px: f32,
        percent: f32,
    },
}

impl Default for LengthPercentage {
    fn default() -> Self {
        Self::Px(0.0)
    }
}

impl LengthPercentage {
    /// The length in px, given what a percentage is of.
    pub fn resolve(self, basis: f32) -> f32 {
        match self {
            Self::Px(px) => px,
            Self::Percent(fraction) => fraction * basis,
            Self::Calc { px, percent } => px + percent * basis,
        }
    }

    /// Whether resolving needs a basis.
    pub fn has_percent(self) -> bool {
        !matches!(self, Self::Px(_))
    }
}

/// A [`LengthPercentage`] that may also be `auto`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LengthPercentageAuto {
    #[default]
    Auto,
    Px(f32),
    /// A fraction of the basis: `50%` is `Percent(0.5)`.
    Percent(f32),
    /// A `calc()` mixing the two: `px` plus `percent` of the basis.
    Calc {
        px: f32,
        percent: f32,
    },
}

impl LengthPercentageAuto {
    /// The length in px given what a percentage is of, or `None` for `auto`.
    pub fn resolve(self, basis: f32) -> Option<f32> {
        match self {
            Self::Auto => None,
            Self::Px(px) => Some(px),
            Self::Percent(fraction) => Some(fraction * basis),
            Self::Calc { px, percent } => Some(px + percent * basis),
        }
    }

    /// The length in px if it needs no basis, else (for `auto` or a
    /// percentage) `None`.
    pub fn fixed(self) -> Option<f32> {
        match self {
            Self::Px(px) => Some(px),
            _ => None,
        }
    }

    /// The length in px, with percentages resolved against `basis` if it's
    /// known, and `None` for `auto` or a percentage of an unknown basis.
    pub fn resolve_definite(self, basis: Option<f32>) -> Option<f32> {
        match (self, basis) {
            (Self::Px(px), _) => Some(px),
            (Self::Auto, _) | (_, None) => None,
            (other, Some(basis)) => other.resolve(basis),
        }
    }

    pub fn is_auto(self) -> bool {
        self == Self::Auto
    }
}

/// How an element generates boxes. Values the engine doesn't support yet map
/// to the nearest of these: `inline-grid` and `inline-table` to
/// [`Display::InlineBlock`], everything else to [`Display::Block`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Display {
    #[default]
    Inline,
    Block,
    /// A block with a list marker.
    ListItem,
    /// A block laid out as one unit in a line of inline content.
    InlineBlock,
    /// A block-level box laying its children out as flex items.
    Flex,
    /// A flex container laid out as one unit in a line, as an inline-block
    /// is.
    InlineFlex,
    /// No box, for the element or its descendants.
    None,
}

/// The computed `vertical-align`: where an inline box sits in its line.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum VerticalAlign {
    #[default]
    Baseline,
    Sub,
    Super,
    TextTop,
    TextBottom,
    Middle,
    Top,
    Bottom,
    /// Raised by this many px (lowered if negative). Percentages are
    /// already resolved against the element's line height.
    Length(f32),
}

/// `text-overflow`: what shows where a line overflows a box that clips it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextOverflow {
    /// The text is cut off at the edge.
    #[default]
    Clip,
    /// The text ends early, with "…".
    Ellipsis,
}

pub(crate) fn text_overflow_keyword(name: &str) -> Option<TextOverflow> {
    Some(match name {
        "clip" => TextOverflow::Clip,
        "ellipsis" => TextOverflow::Ellipsis,
        _ => return None,
    })
}

/// Which side a box floats to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Float {
    #[default]
    None,
    Left,
    Right,
}

/// Which floats a box moves below.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Clear {
    #[default]
    None,
    Left,
    Right,
    Both,
}

impl Clear {
    /// Whether the box moves below floats on `side`.
    pub fn clears(self, side: Float) -> bool {
        matches!(
            (self, side),
            (Self::Both, Float::Left | Float::Right)
                | (Self::Left, Float::Left)
                | (Self::Right, Float::Right)
        )
    }
}

pub(crate) fn float_keyword(name: &str) -> Option<Float> {
    // Only left-to-right text is supported, so the logical sides map to
    // the physical ones.
    Some(match name {
        "none" => Float::None,
        "left" | "inline-start" => Float::Left,
        "right" | "inline-end" => Float::Right,
        _ => return None,
    })
}

pub(crate) fn clear_keyword(name: &str) -> Option<Clear> {
    Some(match name {
        "none" => Clear::None,
        "left" | "inline-start" => Clear::Left,
        "right" | "inline-end" => Clear::Right,
        "both" => Clear::Both,
        _ => return None,
    })
}

/// Whether a form control draws itself as the platform's control (`auto`)
/// or as a plain box the page styles (`none`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Appearance {
    #[default]
    Auto,
    None,
}

pub(crate) fn appearance_keyword(name: &str) -> Option<Appearance> {
    Some(match name {
        "none" => Appearance::None,
        // Every widget keyword (`button`, `textfield`, `menulist`…) means
        // the control's own look.
        "auto" | "button" | "textfield" | "menulist" | "menulist-button" | "searchfield"
        | "textarea" | "checkbox" | "radio" | "push-button" | "square-button" | "listbox"
        | "meter" | "progress-bar" | "slider-horizontal" | "window" => Appearance::Auto,
        _ => return None,
    })
}

/// Which box `width` and `height` size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BoxSizing {
    /// The content box.
    #[default]
    ContentBox,
    /// The border box: padding and borders come out of the size.
    BorderBox,
}

pub(crate) fn box_sizing_keyword(name: &str) -> Option<BoxSizing> {
    Some(match name {
        "content-box" => BoxSizing::ContentBox,
        "border-box" => BoxSizing::BorderBox,
        _ => return None,
    })
}

/// How an element is positioned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Position {
    #[default]
    Static,
    /// In flow, then offset by its insets.
    Relative,
    /// Out of flow, placed against its nearest positioned ancestor.
    Absolute,
    /// Out of flow, placed against the viewport.
    Fixed,
    /// Laid out as `relative` without offsets: sticking while scrolling
    /// isn't supported.
    Sticky,
}

impl Position {
    /// Whether the element is positioned: anything but `static`. Positioned
    /// elements are the containing blocks of absolutely positioned
    /// descendants, and are painted in their own layer.
    pub fn is_positioned(self) -> bool {
        self != Self::Static
    }

    /// Whether the element is taken out of normal flow.
    pub fn is_out_of_flow(self) -> bool {
        matches!(self, Self::Absolute | Self::Fixed)
    }
}

/// Whether an element's box is drawn. Inherited, and a descendant can be
/// visible inside a hidden ancestor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Visibility {
    #[default]
    Visible,
    Hidden,
    /// Like `hidden`, outside tables.
    Collapse,
}

impl Visibility {
    pub fn is_visible(self) -> bool {
        self == Self::Visible
    }
}

/// What happens to content that overflows a box on one axis. Scrolling
/// boxes aren't supported: `scroll` and `auto` clip like `hidden`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Overflow {
    #[default]
    Visible,
    Hidden,
    Clip,
    Scroll,
    Auto,
}

impl Overflow {
    /// Whether content beyond the box's padding box is clipped.
    pub fn clips(self) -> bool {
        self != Self::Visible
    }
}

/// A border's line style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BorderStyle {
    #[default]
    None,
    Hidden,
    Solid,
    Dashed,
    Dotted,
    Double,
    Groove,
    Ridge,
    Inset,
    Outset,
}

impl BorderStyle {
    /// Whether the border draws nothing and takes no space.
    pub fn is_none(self) -> bool {
        matches!(self, Self::None | Self::Hidden)
    }
}

/// One side's border.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BorderSide {
    /// The width in px; always 0 when the style is `none` or `hidden`.
    pub width: f32,
    pub style: BorderStyle,
    pub color: crate::Color,
}

/// A font weight from 1 to 1000.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FontWeight(pub u16);

impl FontWeight {
    pub const NORMAL: Self = Self(400);
    pub const BOLD: Self = Self(700);

    /// The weight `bolder` gives relative to this one.
    pub fn bolder(self) -> Self {
        Self(match self.0 {
            0..100 => 400,
            100..350 => 400,
            350..550 => 700,
            _ => 900.max(self.0),
        })
    }

    /// The weight `lighter` gives relative to this one.
    pub fn lighter(self) -> Self {
        Self(match self.0 {
            0..100 => self.0,
            100..550 => 100,
            550..750 => 400,
            _ => 700,
        })
    }
}

impl Default for FontWeight {
    fn default() -> Self {
        Self::NORMAL
    }
}

/// Whether text is upright or slanted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FontStyle {
    #[default]
    Normal,
    Italic,
    Oblique,
}

/// A generic font family keyword.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GenericFontFamily {
    Serif,
    SansSerif,
    Monospace,
    Cursive,
    Fantasy,
    SystemUi,
    Emoji,
    Math,
}

/// One entry of a `font-family` list.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FontFamily {
    /// A family name, such as `Helvetica Neue`.
    Named(String),
    Generic(GenericFontFamily),
}

/// The computed `line-height`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LineHeight {
    /// The font's own line spacing.
    #[default]
    Normal,
    /// A multiple of the element's own font size. Inherited as the number,
    /// so children scale it to their own size.
    Number(f32),
    Px(f32),
}

impl LineHeight {
    /// The line height in px for text of `font_size`, or `None` for `normal`,
    /// which depends on the font's metrics.
    pub fn resolve(self, font_size: f32) -> Option<f32> {
        match self {
            Self::Normal => None,
            Self::Number(factor) => Some(factor * font_size),
            Self::Px(px) => Some(px),
        }
    }
}

/// Horizontal alignment of inline content. `start` and `end` compute to
/// left and right, since only left-to-right text is supported.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextAlign {
    #[default]
    Left,
    Right,
    Center,
    Justify,
}

/// How white space and line breaks in text are handled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WhiteSpace {
    #[default]
    Normal,
    Pre,
    Nowrap,
    PreWrap,
    PreLine,
}

impl WhiteSpace {
    /// Whether runs of spaces and tabs collapse to one space.
    pub fn collapses_spaces(self) -> bool {
        matches!(self, Self::Normal | Self::Nowrap | Self::PreLine)
    }

    /// Whether line breaks in the source are kept.
    pub fn preserves_newlines(self) -> bool {
        matches!(self, Self::Pre | Self::PreWrap | Self::PreLine)
    }

    /// Whether lines wrap at the container's edge.
    pub fn wraps(self) -> bool {
        matches!(self, Self::Normal | Self::PreWrap | Self::PreLine)
    }
}

/// The marker a list item shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ListStyleType {
    None,
    #[default]
    Disc,
    Circle,
    Square,
    Decimal,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
}

// Specified values: what a declaration says, before it's computed against
// the element's font size and its parent's style.

/// A length with its unit, absolute units already converted to px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Length {
    Px(f32),
    Em(f32),
    Rem(f32),
    /// A `calc()` of lengths: a sum of px, ems and rems.
    Calc {
        px: f32,
        em: f32,
        rem: f32,
    },
}

impl Length {
    pub(crate) fn to_px(self, em: f32, rem: f32) -> f32 {
        match self {
            Self::Px(px) => px,
            Self::Em(n) => n * em,
            Self::Rem(n) => n * rem,
            Self::Calc {
                px,
                em: ems,
                rem: rems,
            } => px + ems * em + rems * rem,
        }
    }
}

/// A length, percentage or `auto`, as written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SpecifiedLength {
    Length(Length),
    /// A fraction: `50%` is `Percent(0.5)`.
    Percent(f32),
    /// A `calc()` of a length and a percentage.
    Calc(Length, f32),
    Auto,
}

/// Which forms a length-like value accepts.
#[derive(Clone, Copy, Default)]
pub(crate) struct LengthRules {
    pub percent: bool,
    pub auto: bool,
    pub negative: bool,
}

/// Parses a dimension or unitless zero as a [`Length`].
pub(crate) fn length_from_token(token: &Token) -> Option<Length> {
    match *token {
        Token::Number { value: 0.0, .. } => Some(Length::Px(0.0)),
        Token::Dimension {
            value, ref unit, ..
        } => Some(match_ignore_ascii_case! { unit,
            "px" => Length::Px(value),
            "em" => Length::Em(value),
            "rem" => Length::Rem(value),
            // Without font metrics, ex and ch are approximated as half an em.
            "ex" | "ch" => Length::Em(value * 0.5),
            "pt" => Length::Px(value * 96.0 / 72.0),
            "pc" => Length::Px(value * 16.0),
            "in" => Length::Px(value * 96.0),
            "cm" => Length::Px(value * 96.0 / 2.54),
            "mm" => Length::Px(value * 96.0 / 25.4),
            "q" => Length::Px(value * 96.0 / 101.6),
            _ => return None,
        }),
        _ => None,
    }
}

impl Length {
    pub(crate) fn is_negative(self) -> bool {
        match self {
            Self::Px(n) | Self::Em(n) | Self::Rem(n) => n < 0.0,
            // A calculation's sign isn't known until it's computed, when it's
            // clamped to the range the property allows.
            Self::Calc { .. } => false,
        }
    }
}

pub(crate) fn parse_length(input: &mut Parser, rules: LengthRules) -> Result<SpecifiedLength, ()> {
    let token = input.next().map_err(|_| ())?.clone();
    if let Token::Function(ref name) = token
        && crate::calc::is_math_function(name)
    {
        let sum = crate::calc::parse_math_function(name, input)?;
        return if sum.percent == 0.0 {
            Ok(SpecifiedLength::Length(sum.length()))
        } else if rules.percent {
            Ok(SpecifiedLength::Calc(sum.length(), sum.percent))
        } else {
            Err(())
        };
    }
    let value = match token {
        Token::Percentage { unit_value, .. } if rules.percent => {
            SpecifiedLength::Percent(unit_value)
        }
        Token::Ident(ref name) if rules.auto && name.eq_ignore_ascii_case("auto") => {
            return Ok(SpecifiedLength::Auto);
        }
        ref token => SpecifiedLength::Length(length_from_token(token).ok_or(())?),
    };
    let negative = match value {
        SpecifiedLength::Length(length) => length.is_negative(),
        SpecifiedLength::Percent(fraction) => fraction < 0.0,
        SpecifiedLength::Calc(..) | SpecifiedLength::Auto => false,
    };
    if negative && !rules.negative {
        return Err(());
    }
    Ok(value)
}

/// `font-size` as written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SpecifiedFontSize {
    /// Em here is relative to the parent's font size.
    Length(Length),
    /// A fraction of the parent's font size.
    Percent(f32),
    /// An absolute keyword such as `small`, already in px.
    Keyword(f32),
    Larger,
    Smaller,
}

/// The px size of the `medium` keyword and the initial font size.
pub(crate) const MEDIUM_FONT_SIZE: f32 = 16.0;

pub(crate) fn parse_font_size(input: &mut Parser) -> Result<SpecifiedFontSize, ()> {
    if let Ok(name) = input.try_parse(|i| i.expect_ident_cloned()) {
        return Ok(match_ignore_ascii_case! { &name,
            "xx-small" => SpecifiedFontSize::Keyword(9.0),
            "x-small" => SpecifiedFontSize::Keyword(10.0),
            "small" => SpecifiedFontSize::Keyword(13.0),
            "medium" => SpecifiedFontSize::Keyword(MEDIUM_FONT_SIZE),
            "large" => SpecifiedFontSize::Keyword(18.0),
            "x-large" => SpecifiedFontSize::Keyword(24.0),
            "xx-large" => SpecifiedFontSize::Keyword(32.0),
            "xxx-large" => SpecifiedFontSize::Keyword(48.0),
            "larger" => SpecifiedFontSize::Larger,
            "smaller" => SpecifiedFontSize::Smaller,
            _ => return Err(()),
        });
    }
    let rules = LengthRules {
        percent: true,
        ..Default::default()
    };
    match parse_length(input, rules)? {
        SpecifiedLength::Length(length) => Ok(SpecifiedFontSize::Length(length)),
        SpecifiedLength::Percent(fraction) => Ok(SpecifiedFontSize::Percent(fraction)),
        // Mixed calc() percentages of the parent size aren't supported.
        SpecifiedLength::Calc(..) | SpecifiedLength::Auto => Err(()),
    }
}

/// `font-weight` as written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SpecifiedFontWeight {
    Absolute(FontWeight),
    Bolder,
    Lighter,
}

pub(crate) fn parse_font_weight(input: &mut Parser) -> Result<SpecifiedFontWeight, ()> {
    match *input.next().map_err(|_| ())? {
        Token::Ident(ref name) => Ok(match_ignore_ascii_case! { name,
            "normal" => SpecifiedFontWeight::Absolute(FontWeight::NORMAL),
            "bold" => SpecifiedFontWeight::Absolute(FontWeight::BOLD),
            "bolder" => SpecifiedFontWeight::Bolder,
            "lighter" => SpecifiedFontWeight::Lighter,
            _ => return Err(()),
        }),
        Token::Number { value, .. } if (1.0..=1000.0).contains(&value) => Ok(
            SpecifiedFontWeight::Absolute(FontWeight(value.round() as u16)),
        ),
        _ => Err(()),
    }
}

/// `line-height` as written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SpecifiedLineHeight {
    Normal,
    Number(f32),
    Length(Length),
    /// A fraction of the element's own font size.
    Percent(f32),
}

pub(crate) fn parse_line_height(input: &mut Parser) -> Result<SpecifiedLineHeight, ()> {
    if input
        .try_parse(|i| i.expect_ident_matching("normal"))
        .is_ok()
    {
        return Ok(SpecifiedLineHeight::Normal);
    }
    if let Ok(number) = input.try_parse(|i| i.expect_number()) {
        return if number >= 0.0 {
            Ok(SpecifiedLineHeight::Number(number))
        } else {
            Err(())
        };
    }
    let rules = LengthRules {
        percent: true,
        ..Default::default()
    };
    match parse_length(input, rules)? {
        SpecifiedLength::Length(length) => Ok(SpecifiedLineHeight::Length(length)),
        SpecifiedLength::Percent(fraction) => Ok(SpecifiedLineHeight::Percent(fraction)),
        SpecifiedLength::Calc(..) | SpecifiedLength::Auto => Err(()),
    }
}

/// A `font-family` list. Unquoted names are runs of identifiers joined by
/// single spaces.
pub(crate) fn parse_font_family(input: &mut Parser) -> Result<Vec<FontFamily>, ()> {
    input
        .parse_comma_separated(|input| {
            if let Ok(name) = input.try_parse(|i| i.expect_string_cloned()) {
                return Ok(FontFamily::Named(name.to_string()));
            }
            let first = input.expect_ident_cloned()?;
            let mut words = vec![first.to_string()];
            while let Ok(word) = input.try_parse(|i| i.expect_ident_cloned()) {
                words.push(word.to_string());
            }
            if words.len() == 1 {
                let generic = match_ignore_ascii_case! { &words[0],
                    "serif" => Some(GenericFontFamily::Serif),
                    "sans-serif" => Some(GenericFontFamily::SansSerif),
                    "monospace" => Some(GenericFontFamily::Monospace),
                    "cursive" => Some(GenericFontFamily::Cursive),
                    "fantasy" => Some(GenericFontFamily::Fantasy),
                    // The system font's older, vendor-specific names.
                    "system-ui" | "-apple-system" | "blinkmacsystemfont" => {
                        Some(GenericFontFamily::SystemUi)
                    },
                    "emoji" => Some(GenericFontFamily::Emoji),
                    "math" => Some(GenericFontFamily::Math),
                    _ => None,
                };
                if let Some(generic) = generic {
                    return Ok(FontFamily::Generic(generic));
                }
            }
            Ok(FontFamily::Named(words.join(" ")))
        })
        .map_err(|_: cssparser::ParseError<()>| ())
}

/// Parses one identifier and maps it with `f`.
pub(crate) fn parse_keyword<T>(
    input: &mut Parser,
    f: impl FnOnce(&str) -> Option<T>,
) -> Result<T, ()> {
    let name = input.expect_ident().map_err(|_| ())?;
    f(&name.to_ascii_lowercase()).ok_or(())
}

pub(crate) fn position_keyword(name: &str) -> Option<Position> {
    Some(match name {
        "static" => Position::Static,
        "relative" => Position::Relative,
        "absolute" => Position::Absolute,
        "fixed" => Position::Fixed,
        "sticky" | "-webkit-sticky" => Position::Sticky,
        _ => return None,
    })
}

pub(crate) fn visibility_keyword(name: &str) -> Option<Visibility> {
    Some(match name {
        "visible" => Visibility::Visible,
        "hidden" => Visibility::Hidden,
        "collapse" => Visibility::Collapse,
        _ => return None,
    })
}

pub(crate) fn overflow_keyword(name: &str) -> Option<Overflow> {
    Some(match name {
        "visible" => Overflow::Visible,
        "hidden" => Overflow::Hidden,
        "clip" => Overflow::Clip,
        "scroll" => Overflow::Scroll,
        "auto" | "overlay" => Overflow::Auto,
        _ => return None,
    })
}

/// `z-index`: `auto` or an integer.
pub(crate) fn parse_z_index(input: &mut Parser) -> Result<Option<i32>, ()> {
    if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
        return Ok(None);
    }
    input.expect_integer().map(Some).map_err(|_| ())
}

/// `opacity`: a number or percentage, clamped to 0 to 1.
pub(crate) fn parse_opacity(input: &mut Parser) -> Result<f32, ()> {
    let value = match *input.next().map_err(|_| ())? {
        Token::Number { value, .. } => value,
        Token::Percentage { unit_value, .. } => unit_value,
        _ => return Err(()),
    };
    Ok(value.clamp(0.0, 1.0))
}

/// `vertical-align` as written: a keyword, a length or a percentage of
/// the line height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SpecifiedVerticalAlign {
    Keyword(VerticalAlign),
    Length(Length),
    Percent(f32),
}

pub(crate) fn parse_vertical_align(input: &mut Parser) -> Result<SpecifiedVerticalAlign, ()> {
    if let Ok(name) = input.try_parse(|i| i.expect_ident_cloned()) {
        return Ok(SpecifiedVerticalAlign::Keyword(
            match_ignore_ascii_case! { &name,
                "baseline" => VerticalAlign::Baseline,
                "sub" => VerticalAlign::Sub,
                "super" => VerticalAlign::Super,
                "text-top" => VerticalAlign::TextTop,
                "text-bottom" => VerticalAlign::TextBottom,
                "middle" => VerticalAlign::Middle,
                "top" => VerticalAlign::Top,
                "bottom" => VerticalAlign::Bottom,
                _ => return Err(()),
            },
        ));
    }
    Ok(
        match parse_length(
            input,
            LengthRules {
                percent: true,
                auto: false,
                negative: true,
            },
        )? {
            SpecifiedLength::Length(length) => SpecifiedVerticalAlign::Length(length),
            SpecifiedLength::Percent(fraction) => SpecifiedVerticalAlign::Percent(fraction),
            SpecifiedLength::Calc(..) | SpecifiedLength::Auto => return Err(()),
        },
    )
}

/// `word-spacing` and `letter-spacing`: `normal` (no extra space) or a
/// length.
pub(crate) fn parse_spacing(input: &mut Parser) -> Result<Length, ()> {
    if input
        .try_parse(|i| i.expect_ident_matching("normal"))
        .is_ok()
    {
        return Ok(Length::Px(0.0));
    }
    match parse_length(
        input,
        LengthRules {
            percent: false,
            auto: false,
            negative: true,
        },
    )? {
        SpecifiedLength::Length(length) => Ok(length),
        _ => Err(()),
    }
}

pub(crate) fn display_keyword(name: &str) -> Option<Display> {
    Some(match name {
        "none" => Display::None,
        "flex" | "-webkit-flex" => Display::Flex,
        "inline-flex" | "-webkit-inline-flex" => Display::InlineFlex,
        "block" | "flow-root" | "grid" | "table" | "table-row-group" | "table-header-group"
        | "table-footer-group" | "table-row" | "table-cell" | "table-column-group"
        | "table-column" | "table-caption" | "ruby" | "contents" => Display::Block,
        "list-item" => Display::ListItem,
        "inline" | "ruby-text" => Display::Inline,
        "inline-block" | "inline-grid" | "inline-table" => Display::InlineBlock,
        _ => return None,
    })
}

pub(crate) fn border_style_keyword(name: &str) -> Option<BorderStyle> {
    Some(match name {
        "none" => BorderStyle::None,
        "hidden" => BorderStyle::Hidden,
        "solid" => BorderStyle::Solid,
        "dashed" => BorderStyle::Dashed,
        "dotted" => BorderStyle::Dotted,
        "double" => BorderStyle::Double,
        "groove" => BorderStyle::Groove,
        "ridge" => BorderStyle::Ridge,
        "inset" => BorderStyle::Inset,
        "outset" => BorderStyle::Outset,
        _ => return None,
    })
}

/// `thin`, `medium`, `thick` or a non-negative length.
pub(crate) fn parse_border_width(input: &mut Parser) -> Result<Length, ()> {
    if let Ok(width) = input.try_parse(|i| {
        parse_keyword(i, |name| match name {
            "thin" => Some(1.0),
            "medium" => Some(MEDIUM_BORDER_WIDTH),
            "thick" => Some(5.0),
            _ => None,
        })
    }) {
        return Ok(Length::Px(width));
    }
    match parse_length(input, LengthRules::default())? {
        SpecifiedLength::Length(length) => Ok(length),
        _ => Err(()),
    }
}

/// The initial border width, which only shows once a style is set.
pub(crate) const MEDIUM_BORDER_WIDTH: f32 = 3.0;

pub(crate) fn font_style_keyword(name: &str) -> Option<FontStyle> {
    Some(match name {
        "normal" => FontStyle::Normal,
        "italic" => FontStyle::Italic,
        "oblique" => FontStyle::Oblique,
        _ => return None,
    })
}

pub(crate) fn text_align_keyword(name: &str) -> Option<TextAlign> {
    Some(match name {
        "left" | "start" => TextAlign::Left,
        "right" | "end" => TextAlign::Right,
        "center" => TextAlign::Center,
        "justify" => TextAlign::Justify,
        _ => return None,
    })
}

pub(crate) fn white_space_keyword(name: &str) -> Option<WhiteSpace> {
    Some(match name {
        "normal" => WhiteSpace::Normal,
        "pre" => WhiteSpace::Pre,
        "nowrap" => WhiteSpace::Nowrap,
        "pre-wrap" | "break-spaces" => WhiteSpace::PreWrap,
        "pre-line" => WhiteSpace::PreLine,
        _ => return None,
    })
}

pub(crate) fn list_style_type_keyword(name: &str) -> Option<ListStyleType> {
    Some(match name {
        "none" => ListStyleType::None,
        "disc" => ListStyleType::Disc,
        "circle" => ListStyleType::Circle,
        "square" => ListStyleType::Square,
        "decimal" => ListStyleType::Decimal,
        "lower-alpha" | "lower-latin" => ListStyleType::LowerAlpha,
        "upper-alpha" | "upper-latin" => ListStyleType::UpperAlpha,
        "lower-roman" => ListStyleType::LowerRoman,
        "upper-roman" => ListStyleType::UpperRoman,
        _ => return None,
    })
}

/// The lines `text-decoration-line` draws. Each is drawn across the text of
/// the element and its inline descendants; see [`ComputedStyle`] for how
/// they propagate.
///
/// [`ComputedStyle`]: crate::ComputedStyle
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TextDecorationLine {
    pub underline: bool,
    pub overline: bool,
    pub line_through: bool,
}

impl TextDecorationLine {
    /// `none`.
    pub const NONE: Self = Self {
        underline: false,
        overline: false,
        line_through: false,
    };

    /// Whether no line is drawn.
    pub fn is_none(self) -> bool {
        self == Self::NONE
    }
}

/// How text decoration lines are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextDecorationStyle {
    #[default]
    Solid,
    Double,
    Dotted,
    Dashed,
    Wavy,
}

/// The pointer's appearance over an element, from `cursor`. Images given
/// with `url()` aren't supported, so their fallback keyword is used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Cursor {
    /// The platform's choice: a text cursor over text, the arrow elsewhere.
    #[default]
    Auto,
    Default,
    None,
    ContextMenu,
    Help,
    Pointer,
    Progress,
    Wait,
    Cell,
    Crosshair,
    Text,
    VerticalText,
    Alias,
    Copy,
    Move,
    NoDrop,
    NotAllowed,
    Grab,
    Grabbing,
    EResize,
    NResize,
    NeResize,
    NwResize,
    SResize,
    SeResize,
    SwResize,
    WResize,
    EwResize,
    NsResize,
    NeswResize,
    NwseResize,
    ColResize,
    RowResize,
    AllScroll,
    ZoomIn,
    ZoomOut,
}

pub(crate) fn text_decoration_style_keyword(name: &str) -> Option<TextDecorationStyle> {
    Some(match name {
        "solid" => TextDecorationStyle::Solid,
        "double" => TextDecorationStyle::Double,
        "dotted" => TextDecorationStyle::Dotted,
        "dashed" => TextDecorationStyle::Dashed,
        "wavy" => TextDecorationStyle::Wavy,
        _ => return None,
    })
}

/// `none`, or any of `underline`, `overline`, `line-through` and `blink`
/// once each. Blinking isn't drawn.
pub(crate) fn parse_text_decoration_line(input: &mut Parser) -> Result<TextDecorationLine, ()> {
    if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
        return Ok(TextDecorationLine::NONE);
    }
    let mut line = TextDecorationLine::NONE;
    let mut blink = false;
    let mut any = false;
    while let Ok(()) = input.try_parse(|i| {
        let name = i.expect_ident().map_err(|_| ())?.to_ascii_lowercase();
        let flag = match name.as_str() {
            "underline" => &mut line.underline,
            "overline" => &mut line.overline,
            "line-through" => &mut line.line_through,
            "blink" => &mut blink,
            _ => return Err(()),
        };
        if std::mem::replace(flag, true) {
            return Err(());
        }
        Ok(())
    }) {
        any = true;
    }
    if any { Ok(line) } else { Err(()) }
}

pub(crate) fn cursor_keyword(name: &str) -> Option<Cursor> {
    use Cursor as C;
    Some(match name {
        "auto" => C::Auto,
        "default" => C::Default,
        "none" => C::None,
        "context-menu" => C::ContextMenu,
        "help" => C::Help,
        "pointer" => C::Pointer,
        "progress" => C::Progress,
        "wait" => C::Wait,
        "cell" => C::Cell,
        "crosshair" => C::Crosshair,
        "text" => C::Text,
        "vertical-text" => C::VerticalText,
        "alias" => C::Alias,
        "copy" => C::Copy,
        "move" => C::Move,
        "no-drop" => C::NoDrop,
        "not-allowed" => C::NotAllowed,
        "grab" => C::Grab,
        "grabbing" => C::Grabbing,
        "e-resize" => C::EResize,
        "n-resize" => C::NResize,
        "ne-resize" => C::NeResize,
        "nw-resize" => C::NwResize,
        "s-resize" => C::SResize,
        "se-resize" => C::SeResize,
        "sw-resize" => C::SwResize,
        "w-resize" => C::WResize,
        "ew-resize" => C::EwResize,
        "ns-resize" => C::NsResize,
        "nesw-resize" => C::NeswResize,
        "nwse-resize" => C::NwseResize,
        "col-resize" => C::ColResize,
        "row-resize" => C::RowResize,
        "all-scroll" => C::AllScroll,
        "zoom-in" => C::ZoomIn,
        "zoom-out" => C::ZoomOut,
        _ => return None,
    })
}

/// `[<url> [<x> <y>]?,]* <keyword>`. Images aren't loaded, so only the
/// keyword is kept.
pub(crate) fn parse_cursor(input: &mut Parser) -> Result<Cursor, ()> {
    loop {
        let image = input.try_parse(|i| -> Result<(), cssparser::ParseError<()>> {
            match i.next()?.clone() {
                cssparser::Token::UnquotedUrl(_) => {}
                cssparser::Token::Function(name)
                    if name.eq_ignore_ascii_case("url")
                        || name.eq_ignore_ascii_case("image-set") =>
                {
                    i.parse_nested_block(|block| {
                        while block.next().is_ok() {}
                        Ok::<_, cssparser::ParseError<()>>(())
                    })?;
                }
                _ => return Err(cssparser::ParseError::custom(())),
            }
            // An optional hotspot.
            let _ = i.try_parse(|i| -> Result<(), cssparser::ParseError<()>> {
                i.expect_number()?;
                i.expect_number()?;
                Ok(())
            });
            i.expect_comma()?;
            Ok(())
        });
        if image.is_err() {
            break;
        }
    }
    parse_keyword(input, cursor_keyword)
}
