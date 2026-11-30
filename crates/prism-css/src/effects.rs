//! Values for how a box is drawn beyond its background and borders:
//! rounded corners (CSS Backgrounds 3 § 5).

use cssparser::Parser;

use crate::values::{LengthPercentage, LengthRules, SpecifiedLength, parse_length};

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
