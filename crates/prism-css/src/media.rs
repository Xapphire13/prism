//! Media queries (`@media`) and the environment they're evaluated in, and
//! `@supports` conditions.
//!
//! Supports Media Queries level 4's syntax: media types with `only` and
//! `not`, `and`/`or`/`not` conditions, `min-`/`max-` prefixes and range
//! syntax (`400px <= width < 700px`). Unknown features and media types match
//! nothing, as the spec says.

use cssparser::{ParseError, Parser, Token, match_ignore_ascii_case};

use crate::properties::{longhands_of, parse_property};
use crate::values::{Length, length_from_token};

/// What a page is shown on, which `@media` rules are matched against.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Media {
    /// The viewport's width in px.
    pub width: f32,
    /// The viewport's height in px.
    pub height: f32,
    /// The colour scheme the user prefers.
    pub color_scheme: ColorScheme,
    /// Device pixels per CSS px.
    pub resolution: f32,
}

impl Default for Media {
    /// A 1024×768 screen at 1x, preferring light.
    fn default() -> Self {
        Self {
            width: 1024.0,
            height: 768.0,
            color_scheme: ColorScheme::Light,
            resolution: 1.0,
        }
    }
}

/// `prefers-color-scheme`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorScheme {
    #[default]
    Light,
    Dark,
}

/// A comma-separated list of media queries, which matches if any does.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MediaQueryList(Vec<MediaQuery>);

#[derive(Clone, Debug, PartialEq)]
struct MediaQuery {
    negated: bool,
    media_type: MediaType,
    condition: Option<Condition>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum MediaType {
    All,
    Screen,
    /// `print`, `speech`, and types Prism doesn't know: never matched.
    Other,
}

/// A media condition.
#[derive(Clone, Debug, PartialEq)]
enum Condition {
    Feature(Feature),
    Not(Box<Condition>),
    And(Vec<Condition>),
    Or(Vec<Condition>),
    /// Something unknown in parentheses, which is false.
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
struct Feature {
    name: FeatureName,
    /// Comparisons the feature's value must pass, all of them; none for a
    /// boolean test such as `(color)`.
    tests: Vec<(Comparison, Value)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum FeatureName {
    Width,
    Height,
    AspectRatio,
    Orientation,
    Resolution,
    /// `-webkit-device-pixel-ratio` and friends: a resolution as a number.
    DevicePixelRatio,
    Color,
    ColorIndex,
    Monochrome,
    Grid,
    PrefersColorScheme,
    PrefersReducedMotion,
    PrefersContrast,
    ForcedColors,
    Hover,
    AnyHover,
    Pointer,
    AnyPointer,
    Scan,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Comparison {
    Less,
    LessOrEqual,
    Equal,
    GreaterOrEqual,
    Greater,
}

impl Comparison {
    fn flipped(self) -> Self {
        match self {
            Self::Less => Self::Greater,
            Self::LessOrEqual => Self::GreaterOrEqual,
            Self::Equal => Self::Equal,
            Self::GreaterOrEqual => Self::LessOrEqual,
            Self::Greater => Self::Less,
        }
    }

    fn holds(self, a: f32, b: f32) -> bool {
        // Lengths go through f32 arithmetic, so allow for rounding.
        const EPSILON: f32 = 1e-4;
        match self {
            Self::Less => a < b - EPSILON,
            Self::LessOrEqual => a <= b + EPSILON,
            Self::Equal => (a - b).abs() <= EPSILON,
            Self::GreaterOrEqual => a >= b - EPSILON,
            Self::Greater => a > b + EPSILON,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Length(Length),
    Number(f32),
    /// A resolution, in dppx.
    Resolution(f32),
    Ident(String),
}

/// The em size in media queries: the initial font size.
const MEDIA_EM: f32 = 16.0;

impl MediaQueryList {
    /// Parses a media query list. A query that doesn't parse becomes
    /// `not all`, leaving the others.
    pub(crate) fn parse(input: &mut Parser) -> Self {
        let mut queries = Vec::new();
        loop {
            let query = input
                .parse_until_before(cssparser::Delimiter::Comma, |input| {
                    MediaQuery::parse(input).map_err(|()| ParseError::<()>::custom(()))
                })
                .unwrap_or(MediaQuery {
                    negated: true,
                    media_type: MediaType::All,
                    condition: None,
                });
            queries.push(query);
            match input.next() {
                Ok(Token::Comma) => {}
                _ => break,
            }
        }
        Self(queries)
    }

    /// Whether the list matches `media`. An empty list matches everything.
    pub(crate) fn matches(&self, media: &Media) -> bool {
        self.0.is_empty() || self.0.iter().any(|query| query.matches(media))
    }
}

impl MediaQuery {
    fn parse(input: &mut Parser) -> Result<Self, ()> {
        if let Ok(condition) = input.try_parse(parse_condition) {
            input.expect_exhausted().map_err(|_| ())?;
            return Ok(Self {
                negated: false,
                media_type: MediaType::All,
                condition: Some(condition),
            });
        }
        let ident = input.expect_ident_cloned().map_err(|_| ())?;
        let (negated, media_type) = match_ignore_ascii_case! { &ident,
            "not" => (true, input.expect_ident_cloned().map_err(|_| ())?),
            "only" => (false, input.expect_ident_cloned().map_err(|_| ())?),
            _ => (false, ident),
        };
        let media_type = match_ignore_ascii_case! { &media_type,
            "all" => MediaType::All,
            "screen" => MediaType::Screen,
            // Reserved words can't be media types.
            "and" | "or" | "not" | "only" | "layer" => return Err(()),
            _ => MediaType::Other,
        };
        let condition = if input.try_parse(|i| i.expect_ident_matching("and")).is_ok() {
            // Only `and` may follow a media type, not `or`.
            Some(parse_condition_without_or(input)?)
        } else {
            None
        };
        input.expect_exhausted().map_err(|_| ())?;
        Ok(Self {
            negated,
            media_type,
            condition,
        })
    }

    fn matches(&self, media: &Media) -> bool {
        let type_matches = match self.media_type {
            MediaType::All | MediaType::Screen => true,
            MediaType::Other => false,
        };
        let matches = type_matches
            && self
                .condition
                .as_ref()
                .is_none_or(|condition| condition.matches(media));
        matches != self.negated
    }
}

/// `<media-condition>`: `not <in-parens>`, or `<in-parens>` joined by all
/// `and` or all `or`.
fn parse_condition(input: &mut Parser) -> Result<Condition, ParseError<()>> {
    parse_condition_inner(input, true).map_err(|()| ParseError::<()>::custom(()))
}

fn parse_condition_without_or(input: &mut Parser) -> Result<Condition, ()> {
    parse_condition_inner(input, false)
}

fn parse_condition_inner(input: &mut Parser, allow_or: bool) -> Result<Condition, ()> {
    if input.try_parse(|i| i.expect_ident_matching("not")).is_ok() {
        return Ok(Condition::Not(Box::new(parse_in_parens(input)?)));
    }
    let first = parse_in_parens(input)?;
    let mut rest = Vec::new();
    let mut joiner: Option<bool> = None; // Some(true) for `and`.
    loop {
        let word = input.try_parse(|i| {
            let ident = i.expect_ident_cloned()?;
            Ok::<_, ParseError<()>>(ident.to_ascii_lowercase())
        });
        let is_and = match word.as_deref() {
            Ok("and") => true,
            Ok("or") if allow_or => false,
            Ok(_) => return Err(()),
            Err(_) => break,
        };
        if joiner.is_some_and(|j| j != is_and) {
            // `and` and `or` can't be mixed without parentheses.
            return Err(());
        }
        joiner = Some(is_and);
        rest.push(parse_in_parens(input)?);
    }
    Ok(match joiner {
        None => first,
        Some(true) => Condition::And(std::iter::once(first).chain(rest).collect()),
        Some(false) => Condition::Or(std::iter::once(first).chain(rest).collect()),
    })
}

/// `( <media-condition> )`, `( <media-feature> )` or anything else in
/// parentheses, which is unknown.
fn parse_in_parens(input: &mut Parser) -> Result<Condition, ()> {
    match input.next().map_err(|_| ())? {
        Token::ParenthesisBlock => {}
        Token::Function(_) => {
            // `<general-enclosed>`.
            input
                .parse_nested_block(|i| {
                    while i.next().is_ok() {}
                    Ok::<_, ParseError<()>>(())
                })
                .map_err(|_| ())?;
            return Ok(Condition::Unknown);
        }
        _ => return Err(()),
    }
    let parsed = input.parse_nested_block(|input| {
        if let Ok(condition) = input.try_parse(parse_condition) {
            input.expect_exhausted()?;
            return Ok(condition);
        }
        if let Ok(feature) = input.try_parse(|i| {
            let feature = parse_feature(i).map_err(|()| ParseError::<()>::custom(()))?;
            i.expect_exhausted()?;
            Ok::<_, ParseError<()>>(feature)
        }) {
            return Ok(Condition::Feature(feature));
        }
        // `<general-enclosed>`: anything balanced, which is unknown.
        while input.next().is_ok() {}
        Ok::<_, ParseError<()>>(Condition::Unknown)
    });
    parsed.map_err(|_| ())
}

fn feature_name(name: &str) -> FeatureName {
    match_ignore_ascii_case! { name,
        "width" | "device-width" => FeatureName::Width,
        "height" | "device-height" => FeatureName::Height,
        "aspect-ratio" | "device-aspect-ratio" => FeatureName::AspectRatio,
        "orientation" => FeatureName::Orientation,
        "resolution" => FeatureName::Resolution,
        "-webkit-device-pixel-ratio" | "-moz-device-pixel-ratio" => FeatureName::DevicePixelRatio,
        "color" => FeatureName::Color,
        "color-index" => FeatureName::ColorIndex,
        "monochrome" => FeatureName::Monochrome,
        "grid" => FeatureName::Grid,
        "prefers-color-scheme" => FeatureName::PrefersColorScheme,
        "prefers-reduced-motion" => FeatureName::PrefersReducedMotion,
        "prefers-contrast" => FeatureName::PrefersContrast,
        "forced-colors" => FeatureName::ForcedColors,
        "hover" => FeatureName::Hover,
        "any-hover" => FeatureName::AnyHover,
        "pointer" => FeatureName::Pointer,
        "any-pointer" => FeatureName::AnyPointer,
        "scan" => FeatureName::Scan,
        _ => FeatureName::Unknown,
    }
}

/// The feature a name refers to, and the comparison a `min-`/`max-`
/// prefix makes.
fn prefixed_feature(name: &str) -> (FeatureName, Option<Comparison>) {
    let lower = name.to_ascii_lowercase();
    // WebKit's and Gecko's prefixed forms: `-webkit-min-device-pixel-ratio`,
    // `min--moz-device-pixel-ratio`.
    let unprefixed = lower
        .strip_prefix("-webkit-")
        .map(|rest| (rest, true))
        .unwrap_or((&lower, false));
    for (prefix, comparison) in [
        ("min-", Comparison::GreaterOrEqual),
        ("max-", Comparison::LessOrEqual),
    ] {
        if let Some(rest) = unprefixed.0.strip_prefix(prefix) {
            let rest = if unprefixed.1 {
                format!("-webkit-{rest}")
            } else {
                rest.to_owned()
            };
            return (feature_name(&rest), Some(comparison));
        }
    }
    (feature_name(&lower), None)
}

/// `<mf-plain>`, `<mf-boolean>` or `<mf-range>`, inside the parentheses.
fn parse_feature(input: &mut Parser) -> Result<Feature, ()> {
    // `name`, `name: value`, `name <op> value`.
    if let Ok(name) = input.try_parse(|i| i.expect_ident_cloned()) {
        let (feature, prefix) = prefixed_feature(&name);
        if input.is_exhausted() {
            return match prefix {
                Some(_) => Err(()),
                None => Ok(Feature {
                    name: feature,
                    tests: Vec::new(),
                }),
            };
        }
        if input.try_parse(|i| i.expect_colon()).is_ok() {
            let value = parse_value(input)?;
            return Ok(Feature {
                name: feature,
                tests: vec![(prefix.unwrap_or(Comparison::Equal), value)],
            });
        }
        if prefix.is_some() {
            return Err(());
        }
        let comparison = parse_comparison(input)?;
        let value = parse_value(input)?;
        return Ok(Feature {
            name: feature,
            tests: vec![(comparison, value)],
        });
    }
    // `value <op> name [<op> value]`.
    let low = parse_value(input)?;
    let first = parse_comparison(input)?;
    let name = input.expect_ident_cloned().map_err(|_| ())?;
    let (feature, prefix) = prefixed_feature(&name);
    if prefix.is_some() {
        return Err(());
    }
    let mut tests = vec![(first.flipped(), low)];
    if !input.is_exhausted() {
        let second = parse_comparison(input)?;
        // Both comparisons must point the same way.
        let same_way = matches!(
            (first, second),
            (
                Comparison::Less | Comparison::LessOrEqual,
                Comparison::Less | Comparison::LessOrEqual
            ) | (
                Comparison::Greater | Comparison::GreaterOrEqual,
                Comparison::Greater | Comparison::GreaterOrEqual
            )
        );
        if !same_way {
            return Err(());
        }
        tests.push((second, parse_value(input)?));
    }
    Ok(Feature {
        name: feature,
        tests,
    })
}

fn parse_comparison(input: &mut Parser) -> Result<Comparison, ()> {
    let first = match input.next().map_err(|_| ())? {
        Token::Delim('<') => Comparison::Less,
        Token::Delim('>') => Comparison::Greater,
        Token::Delim('=') => return Ok(Comparison::Equal),
        _ => return Err(()),
    };
    // `<=` and `>=` are two tokens with nothing between them.
    let equals = input
        .try_parse(|i| match i.next_including_whitespace() {
            Ok(Token::Delim('=')) => Ok(()),
            _ => Err(ParseError::<()>::custom(())),
        })
        .is_ok();
    Ok(match (first, equals) {
        (Comparison::Less, true) => Comparison::LessOrEqual,
        (Comparison::Greater, true) => Comparison::GreaterOrEqual,
        (comparison, _) => comparison,
    })
}

fn parse_value(input: &mut Parser) -> Result<Value, ()> {
    let token = input.next().map_err(|_| ())?.clone();
    let value = match token {
        Token::Ident(ref name) => Value::Ident(name.to_ascii_lowercase()),
        Token::Number { value, .. } => {
            // `<ratio>`: `16/9`.
            if input.try_parse(|i| i.expect_delim('/')).is_ok() {
                let denominator = input.expect_number().map_err(|_| ())?;
                Value::Number(value / denominator)
            } else {
                Value::Number(value)
            }
        }
        Token::Dimension {
            value, ref unit, ..
        } => {
            let dppx = match_ignore_ascii_case! { unit,
                "dppx" | "x" => Some(value),
                "dpi" => Some(value / 96.0),
                "dpcm" => Some(value * 2.54 / 96.0),
                _ => None,
            };
            match dppx {
                Some(dppx) => Value::Resolution(dppx),
                None => Value::Length(length_from_token(&token).ok_or(())?),
            }
        }
        _ => return Err(()),
    };
    Ok(value)
}

impl Condition {
    fn matches(&self, media: &Media) -> bool {
        match self {
            Self::Feature(feature) => feature.matches(media),
            Self::Not(condition) => !condition.matches(media),
            Self::And(conditions) => conditions.iter().all(|c| c.matches(media)),
            Self::Or(conditions) => conditions.iter().any(|c| c.matches(media)),
            Self::Unknown => false,
        }
    }
}

impl Feature {
    fn matches(&self, media: &Media) -> bool {
        use FeatureName as F;
        // Discrete features compare keywords.
        let keyword = match self.name {
            F::Orientation => Some(if media.height >= media.width {
                "portrait"
            } else {
                "landscape"
            }),
            F::PrefersColorScheme => Some(match media.color_scheme {
                ColorScheme::Light => "light",
                ColorScheme::Dark => "dark",
            }),
            F::PrefersReducedMotion | F::PrefersContrast => Some("no-preference"),
            F::ForcedColors => Some("none"),
            F::Hover | F::AnyHover => Some("hover"),
            F::Pointer | F::AnyPointer => Some("fine"),
            F::Scan => Some("progressive"),
            _ => None,
        };
        if let Some(keyword) = keyword {
            return match self.tests.as_slice() {
                // In a boolean context, "none" and "no-preference" are false.
                [] => !matches!(keyword, "none" | "no-preference"),
                [(Comparison::Equal, Value::Ident(value))] => value == keyword,
                _ => false,
            };
        }
        let actual = match self.name {
            F::Width => media.width,
            F::Height => media.height,
            F::AspectRatio => media.width / media.height.max(1.0),
            F::Resolution | F::DevicePixelRatio => media.resolution,
            F::Color => 8.0,
            F::ColorIndex | F::Monochrome | F::Grid => 0.0,
            _ => return false,
        };
        if self.tests.is_empty() {
            return actual != 0.0;
        }
        self.tests.iter().all(|(comparison, value)| {
            let expected = match (self.name, value) {
                (F::Width | F::Height, Value::Length(length)) => length.to_px(MEDIA_EM, MEDIA_EM),
                (F::Resolution, Value::Resolution(dppx)) => *dppx,
                (
                    F::AspectRatio
                    | F::DevicePixelRatio
                    | F::Color
                    | F::ColorIndex
                    | F::Monochrome
                    | F::Grid,
                    Value::Number(n),
                ) => *n,
                _ => return false,
            };
            comparison.holds(actual, expected)
        })
    }
}

/// Parses and evaluates an `@supports` condition: whether Prism supports
/// the declarations it tests. `selector()` and other functions are false.
pub(crate) fn parse_supports(input: &mut Parser) -> Result<bool, ()> {
    if input.try_parse(|i| i.expect_ident_matching("not")).is_ok() {
        return Ok(!parse_supports_in_parens(input)?);
    }
    let mut result = parse_supports_in_parens(input)?;
    let mut joiner: Option<bool> = None;
    while !input.is_exhausted() {
        let word = input.expect_ident_cloned().map_err(|_| ())?;
        let is_and = match_ignore_ascii_case! { &word,
            "and" => true,
            "or" => false,
            _ => return Err(()),
        };
        if joiner.is_some_and(|j| j != is_and) {
            return Err(());
        }
        joiner = Some(is_and);
        let next = parse_supports_in_parens(input)?;
        result = if is_and {
            result && next
        } else {
            result || next
        };
    }
    Ok(result)
}

fn parse_supports_in_parens(input: &mut Parser) -> Result<bool, ()> {
    match input.next().map_err(|_| ())? {
        Token::ParenthesisBlock => {}
        Token::Function(_) => {
            let _ = input.parse_nested_block(|i| {
                while i.next().is_ok() {}
                Ok::<_, ParseError<()>>(())
            });
            return Ok(false);
        }
        _ => return Err(()),
    }
    input
        .parse_nested_block(|input| {
            if let Ok(result) =
                input.try_parse(|i| parse_supports(i).map_err(|()| ParseError::<()>::custom(())))
            {
                return Ok(result);
            }
            // `(property: value)`.
            let supported = input.try_parse(|i| {
                let name = i.expect_ident_cloned()?.to_ascii_lowercase();
                i.expect_colon()?;
                if longhands_of(&name).is_none() {
                    return Err(ParseError::<()>::custom(()));
                }
                parse_property(&name, i).map_err(|()| ParseError::<()>::custom(()))?;
                i.expect_exhausted()?;
                Ok::<_, ParseError<()>>(())
            });
            while input.next().is_ok() {}
            Ok::<_, ParseError<()>>(supported.is_ok())
        })
        .map_err(|_| ())
}
