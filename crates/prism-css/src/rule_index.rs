//! Finding the rules that might match an element without trying them all.
//!
//! Each selector is filed under one key from its rightmost compound
//! selector, the part that must match the element itself: its id, else a
//! class, else its tag name. A selector with none, such as `*` or
//! `:hover`, is filed as universal. An element's candidates are then the
//! rules filed under its own id, classes and tag name, plus the universal
//! ones, which is usually a small fraction of the style sheets.
//!
//! Keys are ASCII-lowercased on both sides, so an element gets every rule
//! that could match it in any quirks mode (where ids and classes match
//! case-insensitively). Candidates are still matched in full.

use std::borrow::Cow;
use std::collections::HashMap;

use selectors::parser::Component;

use crate::selector::Impl;
use crate::stylesheet::StyleRule;

/// The rules of a set of style sheets, filed for lookup by the element
/// they might match. Rules are numbered in cascade order: style sheets in
/// order, and source order within each.
#[derive(Default)]
pub(crate) struct RuleIndex {
    by_id: HashMap<Box<str>, Vec<u32>>,
    by_class: HashMap<Box<str>, Vec<u32>>,
    by_tag: HashMap<Box<str>, Vec<u32>>,
    universal: Vec<u32>,
}

/// Where a selector is filed.
enum Key<'a> {
    Id(&'a str),
    Class(&'a str),
    Tag(&'a str),
    Universal,
}

impl RuleIndex {
    /// Files `rules`, numbering them from 0 in iteration order.
    pub(crate) fn new<'a>(rules: impl IntoIterator<Item = &'a StyleRule>) -> Self {
        let mut index = Self::default();
        for (number, rule) in rules.into_iter().enumerate() {
            let number = u32::try_from(number).expect("fewer than 2³² rules");
            for selector in rule.selectors.slice() {
                let bucket = match key(selector.iter()) {
                    Key::Id(id) => index.by_id.entry(lowercase(id).into()).or_default(),
                    Key::Class(class) => index.by_class.entry(lowercase(class).into()).or_default(),
                    Key::Tag(tag) => index.by_tag.entry(lowercase(tag).into()).or_default(),
                    Key::Universal => &mut index.universal,
                };
                // A rule whose selectors share a key is filed there once.
                if bucket.last() != Some(&number) {
                    bucket.push(number);
                }
            }
        }
        index
    }

    /// The numbers of the rules that might match an element with this
    /// id, these classes and this tag name, in increasing order and each
    /// once, into `out`, which is cleared first.
    pub(crate) fn candidates<'e>(
        &self,
        id: Option<&str>,
        classes: impl Iterator<Item = &'e str>,
        tag: &str,
        out: &mut Vec<u32>,
    ) {
        out.clear();
        out.extend_from_slice(&self.universal);
        if let Some(rules) = self.by_tag.get(&*lowercase(tag)) {
            out.extend_from_slice(rules);
        }
        if let Some(id) = id
            && let Some(rules) = self.by_id.get(&*lowercase(id))
        {
            out.extend_from_slice(rules);
        }
        if !self.by_class.is_empty() {
            for class in classes {
                if let Some(rules) = self.by_class.get(&*lowercase(class)) {
                    out.extend_from_slice(rules);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
    }
}

/// The key a selector is filed under, from the components of its
/// rightmost compound selector.
fn key<'a>(compound: impl Iterator<Item = &'a Component<Impl>>) -> Key<'a> {
    let mut best = Key::Universal;
    for component in compound {
        match component {
            Component::ID(id) => return Key::Id(id.as_ref()),
            Component::Class(class) if !matches!(best, Key::Class(_)) => {
                best = Key::Class(class.as_ref());
            }
            Component::LocalName(name) if matches!(best, Key::Universal) => {
                best = Key::Tag(name.lower_name.as_ref());
            }
            _ => {}
        }
    }
    best
}

/// `text` in ASCII lowercase, borrowed when it already is.
fn lowercase(text: &str) -> Cow<'_, str> {
    if text.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Owned(text.to_ascii_lowercase())
    } else {
        Cow::Borrowed(text)
    }
}
