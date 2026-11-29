//! Colors and their parsing.

use cssparser::{Parser, Token, match_ignore_ascii_case};

/// A color in sRGB, with straight (not premultiplied) alpha.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const TRANSPARENT: Self = Self::rgba(0, 0, 0, 0);
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    pub const WHITE: Self = Self::rgb(255, 255, 255);

    /// An opaque color.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Alpha as a fraction from 0 to 1.
    pub fn alpha(self) -> f32 {
        f32::from(self.a) / 255.0
    }

    /// Whether the color is fully transparent, so painting it draws nothing.
    pub fn is_transparent(self) -> bool {
        self.a == 0
    }
}

/// A color as written, before `currentcolor` is resolved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SpecifiedColor {
    Rgba(Color),
    CurrentColor,
}

impl SpecifiedColor {
    pub(crate) fn resolve(self, current: Color) -> Color {
        match self {
            Self::Rgba(color) => color,
            Self::CurrentColor => current,
        }
    }
}

/// Parses a `<color>`: a name, a hex color, `rgb[a]()`, `hsl[a]()`,
/// `transparent` or `currentcolor`.
pub(crate) fn parse_color(input: &mut Parser) -> Result<SpecifiedColor, ()> {
    let token = input.next().map_err(|_| ())?.clone();
    match token {
        Token::Ident(name) => match_ignore_ascii_case! { &name,
            "transparent" => Ok(SpecifiedColor::Rgba(Color::TRANSPARENT)),
            "currentcolor" => Ok(SpecifiedColor::CurrentColor),
            _ => {
                let (r, g, b) = cssparser::color::parse_named_color(&name.to_ascii_lowercase())?;
                Ok(SpecifiedColor::Rgba(Color::rgb(r, g, b)))
            },
        },
        Token::Hash(hex) | Token::IDHash(hex) => {
            let (r, g, b, a) = cssparser::color::parse_hash_color(hex.as_bytes())?;
            Ok(SpecifiedColor::Rgba(Color::rgba(r, g, b, unit_to_byte(a))))
        }
        Token::Function(name) => {
            let name = name.to_ascii_lowercase();
            input
                .parse_nested_block(|input| {
                    let color = match name.as_str() {
                        "rgb" | "rgba" => parse_rgb_args(input),
                        "hsl" | "hsla" => parse_hsl_args(input),
                        _ => Err(()),
                    };
                    color.map_err(|()| cssparser::ParseError::custom(()))
                })
                .map(SpecifiedColor::Rgba)
                .map_err(|_: cssparser::ParseError<()>| ())
        }
        _ => Err(()),
    }
}

/// The separator style of a color function: legacy commas, or modern spaces
/// with an optional `/ alpha`.
fn parse_components(
    input: &mut Parser,
) -> Result<([Token<'static>; 3], Option<Token<'static>>), ()> {
    let first = owned(input.next().map_err(|_| ())?)?;
    let legacy = input.try_parse(|i| i.expect_comma()).is_ok();
    let next = |input: &mut Parser| -> Result<Token<'static>, ()> {
        if legacy {
            input.expect_comma().map_err(|_| ())?;
        }
        owned(input.next().map_err(|_| ())?)
    };
    // The comma after the first component was consumed above.
    let second = owned(input.next().map_err(|_| ())?)?;
    let third = next(input)?;
    let alpha = if legacy {
        input
            .try_parse(|i| i.expect_comma())
            .ok()
            .map(|()| owned(input.next().map_err(|_| ())?))
            .transpose()?
    } else {
        input
            .try_parse(|i| i.expect_delim('/'))
            .ok()
            .map(|()| owned(input.next().map_err(|_| ())?))
            .transpose()?
    };
    input.expect_exhausted().map_err(|_| ())?;
    Ok(([first, second, third], alpha))
}

/// Copies the numeric tokens a color function takes, rejecting others.
fn owned(token: &Token) -> Result<Token<'static>, ()> {
    match *token {
        Token::Number {
            value, int_value, ..
        } => Ok(Token::Number {
            has_sign: false,
            value,
            int_value,
        }),
        Token::Percentage { unit_value, .. } => Ok(Token::Percentage {
            has_sign: false,
            unit_value,
            int_value: None,
        }),
        Token::Dimension {
            value, ref unit, ..
        } => {
            let degrees = match_ignore_ascii_case! { unit,
                "deg" => value,
                "grad" => value * 0.9,
                "rad" => value.to_degrees(),
                "turn" => value * 360.0,
                _ => return Err(()),
            };
            Ok(Token::Number {
                has_sign: false,
                value: degrees,
                int_value: None,
            })
        }
        _ => Err(()),
    }
}

fn parse_rgb_args(input: &mut Parser) -> Result<Color, ()> {
    let (channels, alpha) = parse_components(input)?;
    let channel = |token: &Token| match *token {
        Token::Number { value, .. } => Ok(clamp_byte(value)),
        Token::Percentage { unit_value, .. } => Ok(unit_to_byte(unit_value)),
        _ => Err(()),
    };
    Ok(Color::rgba(
        channel(&channels[0])?,
        channel(&channels[1])?,
        channel(&channels[2])?,
        parse_alpha(alpha)?,
    ))
}

fn parse_hsl_args(input: &mut Parser) -> Result<Color, ()> {
    let (channels, alpha) = parse_components(input)?;
    let Token::Number { value: hue, .. } = channels[0] else {
        return Err(());
    };
    let fraction = |token: &Token| match *token {
        Token::Percentage { unit_value, .. } => Ok(unit_value.clamp(0.0, 1.0)),
        Token::Number { value, .. } => Ok((value / 100.0).clamp(0.0, 1.0)),
        _ => Err(()),
    };
    let (s, l) = (fraction(&channels[1])?, fraction(&channels[2])?);
    let (r, g, b) = hsl_to_rgb(hue.rem_euclid(360.0) / 360.0, s, l);
    Ok(Color::rgba(
        unit_to_byte(r),
        unit_to_byte(g),
        unit_to_byte(b),
        parse_alpha(alpha)?,
    ))
}

fn parse_alpha(token: Option<Token>) -> Result<u8, ()> {
    match token {
        None => Ok(255),
        Some(Token::Number { value, .. }) => Ok(unit_to_byte(value)),
        Some(Token::Percentage { unit_value, .. }) => Ok(unit_to_byte(unit_value)),
        Some(_) => Err(()),
    }
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let channel = |t: f32| {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (channel(h + 1.0 / 3.0), channel(h), channel(h - 1.0 / 3.0))
}

fn clamp_byte(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

fn unit_to_byte(value: f32) -> u8 {
    clamp_byte(value * 255.0)
}
