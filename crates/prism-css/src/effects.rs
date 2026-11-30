//! Values for how a box is drawn beyond its background and borders:
//! rounded corners and shadows (CSS Backgrounds 3 §§ 5 and 6), and
//! filters (Filter Effects 1).

use cssparser::{Parser, Token};

use crate::Color;
use crate::color::{SpecifiedColor, parse_color};
use crate::values::{Length, LengthPercentage, LengthRules, SpecifiedLength, parse_length};

/// One corner of a box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
}

impl Corner {
    /// All corners, clockwise from the top left, as `border-radius` lists
    /// them.
    pub const ALL: [Self; 4] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomRight,
        Self::BottomLeft,
    ];

    /// The corner named in a longhand such as `border-top-left-radius`.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "top-left" => Self::TopLeft,
            "top-right" => Self::TopRight,
            "bottom-right" => Self::BottomRight,
            "bottom-left" => Self::BottomLeft,
            _ => return None,
        })
    }
}

/// A corner's radii: `x` along the horizontal sides, with percentages of
/// the border box's width, and `y` along the vertical ones, with
/// percentages of its height. Zero for a square corner.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CornerRadius {
    pub x: LengthPercentage,
    pub y: LengthPercentage,
}

impl CornerRadius {
    /// Whether the corner is square whatever the box's size.
    pub fn is_zero(&self) -> bool {
        let zero = |v: LengthPercentage| match v {
            LengthPercentage::Px(px) => px <= 0.0,
            LengthPercentage::Percent(fraction) => fraction <= 0.0,
            LengthPercentage::Calc { px, percent } => px <= 0.0 && percent <= 0.0,
        };
        zero(self.x) || zero(self.y)
    }
}

/// A corner's radii as written.
pub(crate) type SpecifiedRadius = (SpecifiedLength, SpecifiedLength);

const RADIUS: LengthRules = LengthRules {
    percent: true,
    auto: false,
    negative: false,
};

/// A longhand such as `border-top-left-radius`: one radius for both
/// directions, or the horizontal then the vertical.
pub(crate) fn parse_corner(input: &mut Parser) -> Result<SpecifiedRadius, ()> {
    let x = parse_length(input, RADIUS)?;
    let y = input
        .try_parse(|i| parse_length(i, RADIUS).map_err(|()| i.new_error_for_next_token::<()>()))
        .unwrap_or(x);
    Ok((x, y))
}

/// The `border-radius` shorthand: one to four horizontal radii, then
/// optionally `/` and one to four vertical ones, each list filling in
/// corners as `margin` fills in sides. Returns the corners clockwise from
/// the top left.
pub(crate) fn parse_border_radius(input: &mut Parser) -> Result<[SpecifiedRadius; 4], ()> {
    fn list(input: &mut Parser) -> Result<[SpecifiedLength; 4], ()> {
        let mut values = vec![parse_length(input, RADIUS)?];
        while values.len() < 4 {
            match input.try_parse(|i| {
                parse_length(i, RADIUS).map_err(|()| i.new_error_for_next_token::<()>())
            }) {
                Ok(value) => values.push(value),
                Err(_) => break,
            }
        }
        let at = |i: usize| values[i];
        Ok(match values.len() {
            1 => [at(0); 4],
            2 => [at(0), at(1), at(0), at(1)],
            3 => [at(0), at(1), at(2), at(1)],
            _ => [at(0), at(1), at(2), at(3)],
        })
    }
    let x = list(input)?;
    let y = if input.try_parse(|i| i.expect_delim('/')).is_ok() {
        list(input)?
    } else {
        x
    };
    Ok([(x[0], y[0]), (x[1], y[1]), (x[2], y[2]), (x[3], y[3])])
}

/// One of a box's shadows, with lengths in px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxShadow {
    /// Cast inside the padding box rather than outside the border box.
    pub inset: bool,
    pub offset_x: f32,
    pub offset_y: f32,
    /// The blur radius: twice the standard deviation of the Gaussian blur.
    pub blur: f32,
    /// How far the shadow's shape grows (or, negative, shrinks) from the
    /// box's.
    pub spread: f32,
    /// `currentcolor` is resolved to the element's color.
    pub color: Color,
}

/// A shadow as written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SpecifiedShadow {
    pub inset: bool,
    pub offset_x: Length,
    pub offset_y: Length,
    pub blur: Length,
    pub spread: Length,
    pub color: SpecifiedColor,
}

impl SpecifiedShadow {
    /// The shadow computed for an element whose color is `current`, with
    /// lengths converted to px by `px`.
    pub(crate) fn compute(&self, current: Color, px: impl Fn(Length) -> f32) -> BoxShadow {
        BoxShadow {
            inset: self.inset,
            offset_x: px(self.offset_x),
            offset_y: px(self.offset_y),
            blur: px(self.blur).max(0.0),
            spread: px(self.spread),
            color: self.color.resolve(current),
        }
    }
}

/// `box-shadow`: `none`, or a comma-separated list of shadows, each two to
/// four lengths (offsets, blur and spread) with an optional `inset` and
/// color in any order around them. The first shadow is on top.
pub(crate) fn parse_box_shadow(input: &mut Parser) -> Result<Vec<SpecifiedShadow>, ()> {
    if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
        return Ok(Vec::new());
    }
    input
        .parse_comma_separated(|i| parse_shadow(i).map_err(|()| i.new_error_for_next_token::<()>()))
        .map_err(|_| ())
}

fn parse_shadow(input: &mut Parser) -> Result<SpecifiedShadow, ()> {
    const LENGTH: LengthRules = LengthRules {
        percent: false,
        auto: false,
        negative: true,
    };
    let (mut inset, mut color, mut lengths) = (false, None, None);
    while !input.is_exhausted() {
        if !inset
            && input
                .try_parse(|i| i.expect_ident_matching("inset"))
                .is_ok()
        {
            inset = true;
        } else if color.is_none()
            && let Ok(parsed) =
                input.try_parse(|i| parse_color(i).map_err(|()| i.new_error_for_next_token::<()>()))
        {
            color = Some(parsed);
        } else if lengths.is_none() {
            let mut values = Vec::new();
            while values.len() < 4 {
                match input.try_parse(|i| {
                    parse_length(i, LENGTH).map_err(|()| i.new_error_for_next_token::<()>())
                }) {
                    Ok(SpecifiedLength::Length(length)) => values.push(length),
                    _ => break,
                }
            }
            if values.len() < 2 {
                return Err(());
            }
            lengths = Some(values);
        } else {
            return Err(());
        }
    }
    let lengths = lengths.ok_or(())?;
    let zero = Length::Px(0.0);
    let blur = lengths.get(2).copied().unwrap_or(zero);
    if blur.is_negative() {
        return Err(());
    }
    Ok(SpecifiedShadow {
        inset,
        offset_x: lengths[0],
        offset_y: lengths[1],
        blur,
        spread: lengths.get(3).copied().unwrap_or(zero),
        color: color.unwrap_or(SpecifiedColor::CurrentColor),
    })
}

/// One function in a `filter` list, with its amount.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FilterFunction {
    /// From 0 (unchanged) to 1 (inverted).
    Invert(f32),
    /// From 0 to 1 (gray).
    Grayscale(f32),
    /// From 0 to 1.
    Sepia(f32),
    /// From 0 (transparent) to 1.
    Opacity(f32),
    /// 0 is black, 1 unchanged, more is brighter.
    Brightness(f32),
    /// 1 is unchanged.
    Contrast(f32),
    /// 0 is gray, 1 unchanged.
    Saturate(f32),
    /// In degrees.
    HueRotate(f32),
    /// `blur()`, `drop-shadow()` or a `url()` reference: valid, but not
    /// drawn.
    Unsupported,
}

/// `filter`: `none` (an empty list), or functions applied in order.
pub(crate) fn parse_filter(input: &mut Parser) -> Result<Vec<FilterFunction>, ()> {
    if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
        return Ok(Vec::new());
    }
    let mut functions = Vec::new();
    while !input.is_exhausted() {
        let token = input.next().map_err(|_| ())?.clone();
        let name = match token {
            Token::UnquotedUrl(_) => {
                functions.push(FilterFunction::Unsupported);
                continue;
            }
            Token::Function(name) => name,
            _ => return Err(()),
        };
        let function = input
            .parse_nested_block(|i| {
                parse_filter_function(&name, i).map_err(|()| i.new_error_for_next_token::<()>())
            })
            .map_err(|_| ())?;
        functions.push(function);
    }
    if functions.is_empty() {
        return Err(());
    }
    Ok(functions)
}

fn parse_filter_function(name: &str, input: &mut Parser) -> Result<FilterFunction, ()> {
    use FilterFunction as F;
    // An amount: a non-negative number or percentage, 1 if left out.
    let amount = |input: &mut Parser| -> Result<f32, ()> {
        if input.is_exhausted() {
            return Ok(1.0);
        }
        let value = match *input.next().map_err(|_| ())? {
            Token::Number { value, .. } => value,
            Token::Percentage { unit_value, .. } => unit_value,
            _ => return Err(()),
        };
        if value < 0.0 {
            return Err(());
        }
        Ok(value)
    };
    let function = match name.to_ascii_lowercase().as_str() {
        "invert" => F::Invert(amount(input)?.min(1.0)),
        "grayscale" => F::Grayscale(amount(input)?.min(1.0)),
        "sepia" => F::Sepia(amount(input)?.min(1.0)),
        "opacity" => F::Opacity(amount(input)?.min(1.0)),
        "brightness" => F::Brightness(amount(input)?),
        "contrast" => F::Contrast(amount(input)?),
        "saturate" => F::Saturate(amount(input)?),
        "hue-rotate" => {
            let degrees = if input.is_exhausted() {
                0.0
            } else {
                match *input.next().map_err(|_| ())? {
                    Token::Number { value: 0.0, .. } => 0.0,
                    Token::Dimension {
                        value, ref unit, ..
                    } => match unit.to_ascii_lowercase().as_str() {
                        "deg" => value,
                        "rad" => value.to_degrees(),
                        "grad" => value * 0.9,
                        "turn" => value * 360.0,
                        _ => return Err(()),
                    },
                    _ => return Err(()),
                }
            };
            F::HueRotate(degrees)
        }
        "url" | "blur" | "drop-shadow" => {
            // Not drawn, so their arguments are only skipped.
            while input.next().is_ok() {}
            F::Unsupported
        }
        _ => return Err(()),
    };
    Ok(function)
}
