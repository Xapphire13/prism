//! `calc()` and its relatives `min()`, `max()` and `clamp()`, for lengths
//! and percentages.
//!
//! A calculation over lengths and percentages is linear (sums of lengths,
//! scaled by numbers), so it's kept as one coefficient per unit: px, em, rem
//! and percent. `min()`, `max()` and `clamp()` can't be kept that way, so
//! they're only supported over absolute lengths, which they resolve at
//! parse time.

use cssparser::{ParseError, Parser, Token, match_ignore_ascii_case};

use crate::values::{Length, length_from_token};

/// A linear combination of units: what a `calc()` of lengths and
/// percentages comes to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CalcSum {
    pub px: f32,
    pub em: f32,
    pub rem: f32,
    /// A fraction: `50%` is 0.5.
    pub percent: f32,
}

impl CalcSum {
    fn scale(self, by: f32) -> Self {
        Self {
            px: self.px * by,
            em: self.em * by,
            rem: self.rem * by,
            percent: self.percent * by,
        }
    }

    fn add(self, other: Self, sign: f32) -> Self {
        Self {
            px: self.px + other.px * sign,
            em: self.em + other.em * sign,
            rem: self.rem + other.rem * sign,
            percent: self.percent + other.percent * sign,
        }
    }

    /// The length part, without the percentage.
    pub(crate) fn length(self) -> Length {
        Length::Calc {
            px: self.px,
            em: self.em,
            rem: self.rem,
        }
    }

    /// The value in px if it has only absolute units.
    fn absolute(self) -> Option<f32> {
        (self.em == 0.0 && self.rem == 0.0 && self.percent == 0.0).then_some(self.px)
    }
}

/// A value inside a calculation: a plain number, or a sum of units.
#[derive(Clone, Copy, Debug)]
enum Value {
    Number(f32),
    Sum(CalcSum),
}

/// Whether `name` is a math function this module parses.
pub(crate) fn is_math_function(name: &str) -> bool {
    match_ignore_ascii_case! { name,
        "calc" | "-webkit-calc" | "-moz-calc" | "min" | "max" | "clamp" => true,
        _ => false,
    }
}

/// Parses the arguments of the math function `name`, after its opening
/// token, into a sum. Pure numbers aren't lengths, so fail.
pub(crate) fn parse_math_function(name: &str, input: &mut Parser) -> Result<CalcSum, ()> {
    match function(name, input)? {
        Value::Sum(sum) => Ok(sum),
        // `calc(0)` is a valid length, like a bare 0.
        Value::Number(0.0) => Ok(CalcSum::default()),
        Value::Number(_) => Err(()),
    }
}

fn function(name: &str, input: &mut Parser) -> Result<Value, ()> {
    input
        .parse_nested_block(|input| {
            let lower = name.to_ascii_lowercase();
            let value = match lower.as_str() {
                "min" | "max" | "clamp" => {
                    let args = input.parse_comma_separated(|i| {
                        sum(i).map_err(|()| ParseError::<()>::custom(()))
                    })?;
                    resolve_comparison(&lower, &args).ok_or_else(|| ParseError::custom(()))?
                }
                _ => sum(input).map_err(|()| ParseError::<()>::custom(()))?,
            };
            input.expect_exhausted()?;
            Ok::<_, ParseError<()>>(value)
        })
        .map_err(|_| ())
}

/// `min()`, `max()` or `clamp()` of `args`, which must all be numbers or
/// all be absolute lengths.
fn resolve_comparison(name: &str, args: &[Value]) -> Option<Value> {
    let numbers: Option<Vec<f32>> = args
        .iter()
        .map(|v| match v {
            Value::Number(n) => Some(*n),
            Value::Sum(_) => None,
        })
        .collect();
    let lengths: Option<Vec<f32>> = args
        .iter()
        .map(|v| match v {
            Value::Sum(sum) => sum.absolute(),
            Value::Number(_) => None,
        })
        .collect();
    let (values, is_number) = match (numbers, lengths) {
        (Some(numbers), _) => (numbers, true),
        (None, Some(lengths)) => (lengths, false),
        _ => return None,
    };
    let result = match name {
        "min" => values.iter().copied().reduce(f32::min)?,
        "max" => values.iter().copied().reduce(f32::max)?,
        _ => match values.as_slice() {
            [low, value, high] => value.min(*high).max(*low),
            _ => return None,
        },
    };
    Some(if is_number {
        Value::Number(result)
    } else {
        Value::Sum(CalcSum {
            px: result,
            ..CalcSum::default()
        })
    })
}

/// `<calc-sum>`: products joined by `+` and `-`.
fn sum(input: &mut Parser) -> Result<Value, ()> {
    let mut total = product(input)?;
    while let Ok(sign) = input.try_parse(|i| match i.next() {
        Ok(Token::Delim('+')) => Ok(1.0),
        Ok(Token::Delim('-')) => Ok(-1.0),
        _ => Err(ParseError::<()>::custom(())),
    }) {
        let next = product(input)?;
        total = match (total, next) {
            (Value::Number(a), Value::Number(b)) => Value::Number(a + b * sign),
            (Value::Sum(a), Value::Sum(b)) => Value::Sum(a.add(b, sign)),
            // A number can't be added to a length; `0` alone is a length.
            (Value::Sum(a), Value::Number(0.0)) => Value::Sum(a),
            (Value::Number(0.0), Value::Sum(b)) => Value::Sum(CalcSum::default().add(b, sign)),
            _ => return Err(()),
        };
    }
    Ok(total)
}

/// `<calc-product>`: values joined by `*` and `/`.
fn product(input: &mut Parser) -> Result<Value, ()> {
    let mut total = value(input)?;
    while let Ok(divide) = input.try_parse(|i| match i.next() {
        Ok(Token::Delim('*')) => Ok(false),
        Ok(Token::Delim('/')) => Ok(true),
        _ => Err(ParseError::<()>::custom(())),
    }) {
        let next = value(input)?;
        total = match (total, next, divide) {
            (Value::Number(a), Value::Number(b), false) => Value::Number(a * b),
            (Value::Number(a), Value::Number(b), true) if b != 0.0 => Value::Number(a / b),
            (Value::Sum(a), Value::Number(b), false) | (Value::Number(b), Value::Sum(a), false) => {
                Value::Sum(a.scale(b))
            }
            (Value::Sum(a), Value::Number(b), true) if b != 0.0 => Value::Sum(a.scale(1.0 / b)),
            _ => return Err(()),
        };
    }
    Ok(total)
}

/// `<calc-value>`: a number, dimension, percentage, or a nested
/// calculation.
fn value(input: &mut Parser) -> Result<Value, ()> {
    let token = input.next().map_err(|_| ())?.clone();
    match token {
        Token::Number { value, .. } => Ok(Value::Number(value)),
        Token::Percentage { unit_value, .. } => Ok(Value::Sum(CalcSum {
            percent: unit_value,
            ..CalcSum::default()
        })),
        Token::Dimension { .. } => {
            let length = length_from_token(&token).ok_or(())?;
            Ok(Value::Sum(match length {
                Length::Px(px) => CalcSum {
                    px,
                    ..CalcSum::default()
                },
                Length::Em(em) => CalcSum {
                    em,
                    ..CalcSum::default()
                },
                Length::Rem(rem) => CalcSum {
                    rem,
                    ..CalcSum::default()
                },
                Length::Calc { px, em, rem } => CalcSum {
                    px,
                    em,
                    rem,
                    percent: 0.0,
                },
            }))
        }
        Token::ParenthesisBlock => input
            .parse_nested_block(|i| {
                let v = sum(i).map_err(|()| ParseError::<()>::custom(()))?;
                i.expect_exhausted()?;
                Ok::<_, ParseError<()>>(v)
            })
            .map_err(|_| ()),
        Token::Function(ref name) if is_math_function(name) => function(name, input),
        _ => Err(()),
    }
}
