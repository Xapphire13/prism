//! Custom properties (`--name: value`) and `var()` substitution.
//!
//! A custom property's value is kept as the CSS text it was written as.
//! Values are inherited by every element, and `var()` references in them are
//! substituted when an element's style is computed, so an inherited value
//! never holds a `var()`.
//!
//! A declaration of a supported property that uses `var()` can't be parsed
//! until then, so it's kept as an [`UnparsedValue`]: computing substitutes
//! the element's custom properties into its text and parses the result like
//! any other declaration. If that fails, the declaration is invalid at
//! computed-value time and the property computes as `unset`.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use cssparser::{ParseError, Parser, ToCss, Token};

/// The custom properties an element has: its own and those it inherits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CustomProperties {
    values: HashMap<Arc<str>, Arc<str>>,
}

static EMPTY: LazyLock<Arc<CustomProperties>> = LazyLock::new(Default::default);

impl CustomProperties {
    /// No custom properties, the initial state, shared.
    pub(crate) fn empty() -> Arc<Self> {
        EMPTY.clone()
    }

    /// The value of the custom property `name` (with its leading `--`), with
    /// any `var()` already substituted.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(|value| &**value)
    }

    /// How many custom properties there are.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// What a custom property declaration says.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CustomValue {
    /// Its CSS text, which may hold `var()` references.
    Css { text: Arc<str>, has_var: bool },
    /// `inherit`, `unset` or `revert`: the parent's value.
    Inherit,
    /// `initial`: no value.
    Initial,
}

/// A custom property declaration.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CustomDeclaration {
    pub name: Arc<str>,
    pub value: CustomValue,
    pub important: bool,
}

/// A supported property's value that uses `var()`, kept as text until its
/// element's custom properties are known. Every longhand of a shorthand
/// shares one.
#[derive(Debug, PartialEq)]
pub(crate) struct UnparsedValue {
    /// The property the text is a value of, lowercase: possibly a shorthand.
    pub property: Box<str>,
    pub css: Box<str>,
}

/// Parses a custom property's value: everything left in `input`.
pub(crate) fn parse_custom_value(input: &mut Parser) -> CustomValue {
    let keyword = input.try_parse(|input| {
        let name = input.expect_ident_cloned()?;
        input.expect_exhausted()?;
        match name.to_ascii_lowercase().as_str() {
            "initial" => Ok(CustomValue::Initial),
            "inherit" | "unset" | "revert" | "revert-layer" => Ok(CustomValue::Inherit),
            _ => Err(ParseError::<()>::custom(())),
        }
    });
    if let Ok(keyword) = keyword {
        return keyword;
    }
    let start = input.position();
    let has_var = contains_var(input);
    CustomValue::Css {
        text: input.slice_from(start).trim().into(),
        has_var,
    }
}

/// Whether the rest of `input` has a `var()` anywhere, nested blocks
/// included. Consumes it.
pub(crate) fn contains_var(input: &mut Parser) -> bool {
    let mut found = false;
    while let Ok(token) = input.next_including_whitespace_and_comments() {
        let nested = match token {
            Token::Function(name) => {
                found |= name.eq_ignore_ascii_case("var");
                true
            }
            Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => true,
            _ => false,
        };
        if nested {
            let _ = input.parse_nested_block(|input| {
                found |= contains_var(input);
                Ok::<_, ParseError<()>>(())
            });
        }
    }
    found
}

/// `css` with every `var()` replaced by the custom property's value from
/// `lookup` or else its fallback. `None` if a `var()` has neither, or is
/// malformed.
pub(crate) fn substitute(
    css: &str,
    lookup: &mut dyn FnMut(&str) -> Option<Arc<str>>,
) -> Option<String> {
    let mut input = Parser::new(css);
    let mut out = String::with_capacity(css.len());
    substitute_into(&mut input, &mut out, lookup).then_some(out)
}

fn substitute_into(
    input: &mut Parser,
    out: &mut String,
    lookup: &mut dyn FnMut(&str) -> Option<Arc<str>>,
) -> bool {
    while let Ok(token) = input.next_including_whitespace_and_comments() {
        let close = match token {
            Token::Function(name) if name.eq_ignore_ascii_case("var") => {
                let substituted = input
                    .parse_nested_block(|input| {
                        Ok::<_, ParseError<()>>(substitute_var(input, lookup))
                    })
                    .ok()
                    .flatten();
                match substituted {
                    Some(value) => {
                        out.push_str(&value);
                        continue;
                    }
                    None => return false,
                }
            }
            Token::Comment(_) => continue,
            Token::Function(_) => ")",
            Token::ParenthesisBlock => ")",
            Token::SquareBracketBlock => "]",
            Token::CurlyBracketBlock => "}",
            token => {
                let _ = token.to_css(out);
                continue;
            }
        };
        let _ = token.to_css(out);
        let ok = input
            .parse_nested_block(|input| {
                Ok::<_, ParseError<()>>(substitute_into(input, out, lookup))
            })
            .unwrap_or(false);
        if !ok {
            return false;
        }
        out.push_str(close);
    }
    true
}

/// The inside of `var(<name> [, <fallback>]?)`: the value it stands for.
fn substitute_var(
    input: &mut Parser,
    lookup: &mut dyn FnMut(&str) -> Option<Arc<str>>,
) -> Option<String> {
    let name = input.expect_ident_cloned().ok()?;
    if !name.starts_with("--") {
        return None;
    }
    let value = lookup(&name);
    if input.is_exhausted() {
        return value.map(|value| value.to_string());
    }
    input.expect_comma().ok()?;
    // The fallback is substituted too, though only used if the property has
    // no value.
    let mut fallback = String::new();
    let fallback_ok = substitute_into(input, &mut fallback, lookup);
    match value {
        Some(value) => Some(value.to_string()),
        None if fallback_ok => Some(fallback.trim().to_string()),
        None => None,
    }
}

/// The custom properties of an element whose parent has `inherited`, given
/// the custom property declarations that won for it, in cascade order (later
/// wins).
pub(crate) fn compute_custom_properties(
    inherited: &Arc<CustomProperties>,
    declared: &[&CustomDeclaration],
) -> Arc<CustomProperties> {
    if declared.is_empty() {
        return inherited.clone();
    }
    // The winning declaration of each name.
    let mut winners: HashMap<&str, &CustomValue> = HashMap::new();
    for declaration in declared {
        winners.insert(&declaration.name, &declaration.value);
    }
    let mut values = inherited.values.clone();
    let mut pending: HashMap<&str, &str> = HashMap::new();
    for (&name, value) in &winners {
        match value {
            CustomValue::Inherit => {}
            CustomValue::Initial => {
                values.remove(name);
            }
            CustomValue::Css {
                text,
                has_var: false,
            } => {
                values.insert(name.into(), text.clone());
            }
            CustomValue::Css {
                text,
                has_var: true,
            } => {
                pending.insert(name, text);
            }
        }
    }
    // Substitute into the values that need it, following references between
    // them depth first. A reference cycle makes every property in it invalid.
    let mut resolver = Resolver {
        values: &mut values,
        pending: &pending,
        state: HashMap::new(),
    };
    for &name in pending.keys() {
        resolver.resolve(name);
    }
    Arc::new(CustomProperties { values })
}

enum State {
    Resolving,
    Done(Option<Arc<str>>),
}

struct Resolver<'a, 'p> {
    values: &'a mut HashMap<Arc<str>, Arc<str>>,
    /// Declared values holding `var()`.
    pending: &'a HashMap<&'p str, &'p str>,
    state: HashMap<&'p str, State>,
}

impl<'p> Resolver<'_, 'p> {
    /// The value of `name`, substituting into it first if it was declared
    /// with `var()`.
    fn resolve(&mut self, name: &str) -> Option<Arc<str>> {
        let Some((&key, &css)) = self.pending.get_key_value(name) else {
            return self.values.get(name).cloned();
        };
        match self.state.get(key) {
            Some(State::Done(value)) => return value.clone(),
            // A cycle.
            Some(State::Resolving) => return None,
            None => {}
        }
        self.state.insert(key, State::Resolving);
        let value: Option<Arc<str>> =
            substitute(css, &mut |name| self.resolve(name)).map(|value| value.trim().into());
        match &value {
            Some(value) => self.values.insert(key.into(), value.clone()),
            None => self.values.remove(key),
        };
        self.state.insert(key, State::Done(value.clone()));
        value
    }
}
