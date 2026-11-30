//! Background images: `background-image` (URLs and linear gradients),
//! `background-position`, `background-size` and `background-repeat`, and
//! the `background` shorthand that sets them with the color, layer by
//! layer.
//!
//! Each longhand is a comma-separated list, one entry per layer, the first
//! layer on top. `background-image` decides how many layers there are;
//! the other lists repeat to match it.

use std::sync::Arc;

use cssparser::{ParseError, Parser, Token, match_ignore_ascii_case};
use prism_dom::Url;

use crate::Color;
use crate::color::{SpecifiedColor, parse_color};
use crate::values::{
    Length, LengthPercentage, LengthPercentageAuto, LengthRules, SpecifiedLength, parse_length,
};

/// One layer's image.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum BackgroundImage {
    #[default]
    None,
    Url(Url),
    LinearGradient(Arc<LinearGradient>),
}

impl BackgroundImage {
    /// The image's URL, if it's one to load.
    pub fn url(&self) -> Option<&Url> {
        match self {
            Self::Url(url) => Some(url),
            _ => None,
        }
    }
}

/// A `linear-gradient()`.
#[derive(Clone, Debug, PartialEq)]
pub struct LinearGradient {
    pub direction: GradientDirection,
    /// At least two stops.
    pub stops: Vec<ColorStop>,
}

/// Which way a linear gradient runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GradientDirection {
    /// An angle in degrees, clockwise from pointing up: 180 runs top to
    /// bottom.
    Angle(f32),
    /// Towards a corner, whose angle depends on the box's shape.
    Corner { right: bool, bottom: bool },
}

/// A gradient color stop. Stops without a position are spread evenly
/// between their neighbours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorStop {
    pub color: Color,
    /// Along the gradient line; percentages are of its length.
    pub position: Option<LengthPercentage>,
}

/// One layer's `background-position`: where its image's top-left corner
/// goes, from the positioning area's top-left. Percentages place that
/// fraction of the image at that fraction of the area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackgroundPosition {
    pub x: LengthPercentage,
    pub y: LengthPercentage,
}

impl Default for BackgroundPosition {
    fn default() -> Self {
        Self {
            x: LengthPercentage::Percent(0.0),
            y: LengthPercentage::Percent(0.0),
        }
    }
}

/// One layer's `background-size`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BackgroundSize {
    /// A width and height, either of which may be `auto`.
    Explicit {
        width: LengthPercentageAuto,
        height: LengthPercentageAuto,
    },
    /// Scaled to cover the whole area.
    Cover,
    /// Scaled to fit inside the area.
    Contain,
}

impl Default for BackgroundSize {
    fn default() -> Self {
        Self::Explicit {
            width: LengthPercentageAuto::Auto,
            height: LengthPercentageAuto::Auto,
        }
    }
}

/// How a layer's image repeats along one axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Repeat {
    #[default]
    Repeat,
    NoRepeat,
    /// Repeated whole times, with the space left between them.
    Space,
    /// Repeated whole times, scaled to fill the area.
    Round,
}

/// One layer's `background-repeat`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct BackgroundRepeat {
    pub x: Repeat,
    pub y: Repeat,
}

// Specified values.

/// A layer's image as written.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SpecifiedImage {
    None,
    /// Not yet resolved against the document's URL.
    Url(Arc<str>),
    LinearGradient {
        direction: GradientDirection,
        stops: Vec<(SpecifiedColor, Option<SpecifiedLength>)>,
    },
}

/// One axis of a position as written: an offset from the start (left or
/// top) or the end (right or bottom) edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SpecifiedOffset {
    pub from_end: bool,
    pub offset: SpecifiedLength,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SpecifiedPosition {
    pub x: SpecifiedOffset,
    pub y: SpecifiedOffset,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SpecifiedSize {
    Explicit(SpecifiedLength, SpecifiedLength),
    Cover,
    Contain,
}

/// Parses `url(...)`: its text, unresolved.
pub(crate) fn parse_url(input: &mut Parser) -> Result<Arc<str>, ()> {
    let token = input.next().map_err(|_| ())?.clone();
    match token {
        Token::UnquotedUrl(url) => Ok(url.as_ref().into()),
        Token::Function(ref name) if name.eq_ignore_ascii_case("url") => input
            .parse_nested_block(|i| {
                let url = i.expect_string_cloned()?;
                Ok::<_, ParseError<()>>(url.as_ref().into())
            })
            .map_err(|_| ()),
        _ => Err(()),
    }
}

/// One layer's image: `none`, `url()` or `linear-gradient()`.
pub(crate) fn parse_image(input: &mut Parser) -> Result<SpecifiedImage, ()> {
    if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
        return Ok(SpecifiedImage::None);
    }
    if let Ok(url) = input.try_parse(|i| parse_url(i).map_err(|()| ParseError::<()>::custom(()))) {
        return Ok(SpecifiedImage::Url(url));
    }
    let name = input.expect_function().map_err(|_| ())?.clone();
    let lower = name.to_ascii_lowercase();
    let prefixed = lower
        .strip_prefix("-webkit-")
        .or_else(|| lower.strip_prefix("-moz-"))
        .unwrap_or(&lower);
    if prefixed != "linear-gradient" {
        // Radial and conic gradients, image-set() and the like: unsupported,
        // so the declaration is dropped.
        return Err(());
    }
    input
        .parse_nested_block(|i| parse_linear_gradient(i).map_err(|()| ParseError::<()>::custom(())))
        .map_err(|_| ())
}

fn parse_linear_gradient(input: &mut Parser) -> Result<SpecifiedImage, ()> {
    let direction = input
        .try_parse(|i| {
            let direction = parse_direction(i).map_err(|()| ParseError::<()>::custom(()))?;
            i.expect_comma()?;
            Ok::<_, ParseError<()>>(direction)
        })
        .unwrap_or(GradientDirection::Angle(180.0));
    let stops = input
        .parse_comma_separated(|i| {
            let color = parse_color(i).map_err(|()| ParseError::<()>::custom(()))?;
            let position = i
                .try_parse(|i| {
                    parse_length(
                        i,
                        LengthRules {
                            percent: true,
                            auto: false,
                            negative: true,
                        },
                    )
                    .map_err(|()| ParseError::<()>::custom(()))
                })
                .ok();
            Ok::<_, ParseError<()>>((color, position))
        })
        .map_err(|_| ())?;
    if stops.len() < 2 {
        return Err(());
    }
    Ok(SpecifiedImage::LinearGradient { direction, stops })
}

/// A gradient's direction: an angle, or `to` a side or corner.
fn parse_direction(input: &mut Parser) -> Result<GradientDirection, ()> {
    if input.try_parse(|i| i.expect_ident_matching("to")).is_ok() {
        let (mut horizontal, mut vertical) = (None, None);
        for _ in 0..2 {
            let Ok(side) = input.try_parse(|i| {
                let ident = i.expect_ident_cloned()?;
                Ok::<_, ParseError<()>>(ident.to_ascii_lowercase())
            }) else {
                break;
            };
            match side.as_str() {
                "left" | "right" if horizontal.is_none() => horizontal = Some(side == "right"),
                "top" | "bottom" if vertical.is_none() => vertical = Some(side == "bottom"),
                _ => return Err(()),
            }
        }
        return Ok(match (horizontal, vertical) {
            (Some(right), Some(bottom)) => GradientDirection::Corner { right, bottom },
            (Some(right), None) => GradientDirection::Angle(if right { 90.0 } else { 270.0 }),
            (None, Some(bottom)) => GradientDirection::Angle(if bottom { 180.0 } else { 0.0 }),
            (None, None) => return Err(()),
        });
    }
    let token = input.next().map_err(|_| ())?.clone();
    match token {
        Token::Dimension {
            value, ref unit, ..
        } => Ok(GradientDirection::Angle(match_ignore_ascii_case! { unit,
            "deg" => value,
            "grad" => value * 0.9,
            "rad" => value.to_degrees(),
            "turn" => value * 360.0,
            _ => return Err(()),
        })),
        Token::Number { value: 0.0, .. } => Ok(GradientDirection::Angle(0.0)),
        _ => Err(()),
    }
}

fn offset(from_end: bool, offset: SpecifiedLength) -> SpecifiedOffset {
    SpecifiedOffset { from_end, offset }
}

fn percent(fraction: f32) -> SpecifiedLength {
    SpecifiedLength::Percent(fraction)
}

/// A position keyword, and the axis it's on: `Some(true)` for horizontal,
/// `Some(false)` for vertical, `None` for `center`.
fn position_keyword(name: &str) -> Option<(Option<bool>, SpecifiedOffset)> {
    Some(match_ignore_ascii_case! { name,
        "left" => (Some(true), offset(false, percent(0.0))),
        "right" => (Some(true), offset(false, percent(1.0))),
        "top" => (Some(false), offset(false, percent(0.0))),
        "bottom" => (Some(false), offset(false, percent(1.0))),
        "center" => (None, offset(false, percent(0.5))),
        _ => return None,
    })
}

/// One position component: a keyword or a length-percentage.
enum Component {
    Keyword(String),
    Length(SpecifiedLength),
}

fn parse_component(input: &mut Parser) -> Result<Component, ()> {
    if let Ok(ident) = input.try_parse(|i| i.expect_ident_cloned()) {
        let name = ident.to_ascii_lowercase();
        return position_keyword(&name)
            .map(|_| Component::Keyword(name))
            .ok_or(());
    }
    parse_length(
        input,
        LengthRules {
            percent: true,
            auto: false,
            negative: true,
        },
    )
    .map(Component::Length)
}

/// `<bg-position>`: one to four components.
pub(crate) fn parse_position(input: &mut Parser) -> Result<SpecifiedPosition, ()> {
    let mut parts = Vec::new();
    while parts.len() < 4 {
        match input.try_parse(|i| parse_component(i).map_err(|()| ParseError::<()>::custom(()))) {
            Ok(part) => parts.push(part),
            Err(_) => break,
        }
    }
    let keyword = |name: &str| position_keyword(name).expect("checked when parsed");
    let center = offset(false, percent(0.5));
    match parts.as_slice() {
        [Component::Length(x)] => Ok(SpecifiedPosition {
            x: offset(false, *x),
            y: center,
        }),
        [Component::Keyword(k)] => {
            let (axis, value) = keyword(k);
            Ok(match axis {
                Some(false) => SpecifiedPosition {
                    x: center,
                    y: value,
                },
                _ => SpecifiedPosition {
                    x: value,
                    y: center,
                },
            })
        }
        [a, b] => {
            // Two values: horizontal then vertical, unless keywords say
            // otherwise (`top left`).
            let resolve = |c: &Component| match c {
                Component::Length(l) => (None, offset(false, *l), true),
                Component::Keyword(k) => {
                    let (axis, value) = keyword(k);
                    (axis, value, false)
                }
            };
            let (axis_a, value_a, length_a) = resolve(a);
            let (axis_b, value_b, length_b) = resolve(b);
            let swapped = axis_a == Some(false) || axis_b == Some(true);
            if swapped && (length_a || length_b) {
                return Err(());
            }
            if axis_a.is_some() && axis_a == axis_b {
                return Err(());
            }
            Ok(if swapped {
                SpecifiedPosition {
                    x: value_b,
                    y: value_a,
                }
            } else {
                SpecifiedPosition {
                    x: value_a,
                    y: value_b,
                }
            })
        }
        [_, _, _] | [_, _, _, _] => parse_edge_offsets(&parts),
        _ => Err(()),
    }
}

/// Three or four components: keywords, each but `center` maybe followed by
/// an offset from that edge.
fn parse_edge_offsets(parts: &[Component]) -> Result<SpecifiedPosition, ()> {
    let mut x = None;
    let mut y = None;
    let mut i = 0;
    while i < parts.len() {
        let Component::Keyword(name) = &parts[i] else {
            return Err(());
        };
        let by = match parts.get(i + 1) {
            Some(Component::Length(length)) if name != "center" => {
                i += 1;
                Some(*length)
            }
            _ => None,
        };
        i += 1;
        let from_end = matches!(name.as_str(), "right" | "bottom");
        let value = match by {
            Some(length) => offset(from_end, length),
            None => position_keyword(name).ok_or(())?.1,
        };
        let horizontal = match name.as_str() {
            "left" | "right" => Some(true),
            "top" | "bottom" => Some(false),
            _ => None,
        };
        match horizontal {
            Some(true) if x.is_none() => x = Some(value),
            Some(false) if y.is_none() => y = Some(value),
            None if x.is_none() && horizontal.is_none() && y.is_some() => x = Some(value),
            None if y.is_none() => y = Some(value),
            None if x.is_none() => x = Some(value),
            _ => return Err(()),
        }
    }
    Ok(SpecifiedPosition {
        x: x.unwrap_or(offset(false, percent(0.5))),
        y: y.unwrap_or(offset(false, percent(0.5))),
    })
}

/// `<bg-size>`.
pub(crate) fn parse_size(input: &mut Parser) -> Result<SpecifiedSize, ()> {
    if input
        .try_parse(|i| i.expect_ident_matching("cover"))
        .is_ok()
    {
        return Ok(SpecifiedSize::Cover);
    }
    if input
        .try_parse(|i| i.expect_ident_matching("contain"))
        .is_ok()
    {
        return Ok(SpecifiedSize::Contain);
    }
    let rules = LengthRules {
        percent: true,
        auto: true,
        negative: false,
    };
    let width = parse_length(input, rules)?;
    let height = input
        .try_parse(|i| parse_length(i, rules).map_err(|()| ParseError::<()>::custom(())))
        .unwrap_or(SpecifiedLength::Auto);
    Ok(SpecifiedSize::Explicit(width, height))
}

fn repeat_keyword(name: &str) -> Option<Repeat> {
    Some(match_ignore_ascii_case! { name,
        "repeat" => Repeat::Repeat,
        "no-repeat" => Repeat::NoRepeat,
        "space" => Repeat::Space,
        "round" => Repeat::Round,
        _ => return None,
    })
}

/// `<repeat-style>`.
pub(crate) fn parse_repeat(input: &mut Parser) -> Result<BackgroundRepeat, ()> {
    let first = input.expect_ident_cloned().map_err(|_| ())?;
    match_ignore_ascii_case! { &first,
        "repeat-x" => return Ok(BackgroundRepeat { x: Repeat::Repeat, y: Repeat::NoRepeat }),
        "repeat-y" => return Ok(BackgroundRepeat { x: Repeat::NoRepeat, y: Repeat::Repeat }),
        _ => {}
    }
    let x = repeat_keyword(&first).ok_or(())?;
    let y = input
        .try_parse(|i| {
            let name = i.expect_ident_cloned()?;
            repeat_keyword(&name).ok_or_else(|| ParseError::<()>::custom(()))
        })
        .unwrap_or(x);
    Ok(BackgroundRepeat { x, y })
}

/// One layer of the `background` shorthand.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ShorthandLayer {
    pub image: SpecifiedImage,
    pub position: SpecifiedPosition,
    pub size: SpecifiedSize,
    pub repeat: BackgroundRepeat,
}

/// The `background` shorthand: its layers, and the color, which only the
/// last layer may give. Parts left out reset to their initial values.
pub(crate) fn parse_shorthand(
    input: &mut Parser,
) -> Result<(Vec<ShorthandLayer>, SpecifiedColor), ()> {
    let mut layers = Vec::new();
    let mut color = None;
    loop {
        let (mut image, mut position, mut size, mut repeat) = (None, None, None, None);
        let mut box_keywords = 0;
        let mut attachment = false;
        loop {
            if image.is_none()
                && let Ok(i) =
                    input.try_parse(|i| parse_image(i).map_err(|()| ParseError::<()>::custom(())))
            {
                image = Some(i);
                continue;
            }
            if position.is_none()
                && let Ok(p) = input
                    .try_parse(|i| parse_position(i).map_err(|()| ParseError::<()>::custom(())))
            {
                position = Some(p);
                if input.try_parse(|i| i.expect_delim('/')).is_ok() {
                    size = Some(parse_size(input)?);
                }
                continue;
            }
            if repeat.is_none()
                && let Ok(r) =
                    input.try_parse(|i| parse_repeat(i).map_err(|()| ParseError::<()>::custom(())))
            {
                repeat = Some(r);
                continue;
            }
            if color.is_none()
                && let Ok(c) =
                    input.try_parse(|i| parse_color(i).map_err(|()| ParseError::<()>::custom(())))
            {
                color = Some(c);
                continue;
            }
            let keyword = input.try_parse(|i| {
                let name = i.expect_ident_cloned()?;
                Ok::<_, ParseError<()>>(name.to_ascii_lowercase())
            });
            match keyword.as_deref() {
                // Origin and clip boxes, and attachment, are accepted and
                // left at their defaults.
                Ok("border-box" | "padding-box" | "content-box" | "text") if box_keywords < 2 => {
                    box_keywords += 1;
                }
                Ok("scroll" | "fixed" | "local") if !attachment => attachment = true,
                Ok(_) => return Err(()),
                Err(_) => break,
            }
        }
        layers.push(ShorthandLayer {
            image: image.unwrap_or(SpecifiedImage::None),
            position: position.unwrap_or(SpecifiedPosition {
                x: offset(false, percent(0.0)),
                y: offset(false, percent(0.0)),
            }),
            size: size.unwrap_or(SpecifiedSize::Explicit(
                SpecifiedLength::Auto,
                SpecifiedLength::Auto,
            )),
            repeat: repeat.unwrap_or_default(),
        });
        if input.is_exhausted() {
            break;
        }
        // A color may only be in the last layer.
        if color.is_some() {
            return Err(());
        }
        input.expect_comma().map_err(|_| ())?;
    }
    Ok((
        layers,
        color.unwrap_or(SpecifiedColor::Rgba(Color::TRANSPARENT)),
    ))
}

/// Computes a length-percentage with `length` turning lengths into px.
pub(crate) fn compute_length(
    value: SpecifiedLength,
    length: &dyn Fn(Length) -> f32,
) -> LengthPercentageAuto {
    match value {
        SpecifiedLength::Length(l) => LengthPercentageAuto::Px(length(l)),
        SpecifiedLength::Percent(f) => LengthPercentageAuto::Percent(f),
        SpecifiedLength::Calc(l, percent) => LengthPercentageAuto::Calc {
            px: length(l),
            percent,
        },
        SpecifiedLength::Auto => LengthPercentageAuto::Auto,
    }
}

fn to_length_percentage(value: LengthPercentageAuto) -> LengthPercentage {
    match value {
        LengthPercentageAuto::Px(px) => LengthPercentage::Px(px),
        LengthPercentageAuto::Percent(f) => LengthPercentage::Percent(f),
        LengthPercentageAuto::Calc { px, percent } => LengthPercentage::Calc { px, percent },
        LengthPercentageAuto::Auto => LengthPercentage::Px(0.0),
    }
}

/// Computes one axis of a position: an offset from the end edge becomes
/// `100% - offset`.
pub(crate) fn compute_offset(
    value: SpecifiedOffset,
    length: &dyn Fn(Length) -> f32,
) -> LengthPercentage {
    let offset = to_length_percentage(compute_length(value.offset, length));
    if !value.from_end {
        return offset;
    }
    match offset {
        LengthPercentage::Px(px) => LengthPercentage::Calc {
            px: -px,
            percent: 1.0,
        },
        LengthPercentage::Percent(f) => LengthPercentage::Percent(1.0 - f),
        LengthPercentage::Calc { px, percent } => LengthPercentage::Calc {
            px: -px,
            percent: 1.0 - percent,
        },
    }
}

/// Computes a layer's image, resolving URLs against `base` and colors
/// against `current_color`.
pub(crate) fn compute_image(
    image: &SpecifiedImage,
    base: Option<&Url>,
    current_color: Color,
    length: &dyn Fn(Length) -> f32,
) -> BackgroundImage {
    match image {
        SpecifiedImage::None => BackgroundImage::None,
        SpecifiedImage::Url(url) => {
            let resolved = match base {
                Some(base) => base.join(url).ok(),
                None => Url::parse(url).ok(),
            };
            resolved.map_or(BackgroundImage::None, BackgroundImage::Url)
        }
        SpecifiedImage::LinearGradient { direction, stops } => {
            BackgroundImage::LinearGradient(Arc::new(LinearGradient {
                direction: *direction,
                stops: stops
                    .iter()
                    .map(|(color, position)| ColorStop {
                        color: color.resolve(current_color),
                        position: position.map(|p| to_length_percentage(compute_length(p, length))),
                    })
                    .collect(),
            }))
        }
    }
}

pub(crate) fn compute_size(size: SpecifiedSize, length: &dyn Fn(Length) -> f32) -> BackgroundSize {
    match size {
        SpecifiedSize::Cover => BackgroundSize::Cover,
        SpecifiedSize::Contain => BackgroundSize::Contain,
        SpecifiedSize::Explicit(width, height) => BackgroundSize::Explicit {
            width: compute_length(width, length),
            height: compute_length(height, length),
        },
    }
}
