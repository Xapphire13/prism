//! CSS parsing, selector matching and the cascade.
//!
//! [`compute_styles`] gives every element of a [`prism_dom::Document`] a
//! [`ComputedStyle`], from a built-in user-agent style sheet, the document's
//! `<style>` elements and its `style` attributes.

mod cascade;
mod color;
mod properties;
mod selector;
mod style;
mod stylesheet;
mod values;

pub use cascade::{Styles, compute_styles, user_agent_stylesheet};
pub use color::Color;
pub use style::ComputedStyle;
pub use stylesheet::Stylesheet;
pub use values::{
    BorderSide, BorderStyle, Display, Edges, FontFamily, FontStyle, FontWeight, GenericFontFamily,
    LengthPercentage, LengthPercentageAuto, LineHeight, ListStyleType, Side, TextAlign, WhiteSpace,
};

#[cfg(test)]
mod tests;
