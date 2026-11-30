//! CSS parsing, selector matching and the cascade.
//!
//! [`compute_styles`] gives every element of a [`prism_dom::Document`] a
//! [`ComputedStyle`], from a built-in user-agent style sheet, the document's
//! `<style>` elements and its `style` attributes.
//! [`compute_styles_with_state`] also takes what the user is doing to the
//! page, such as which element is hovered, for `:hover` and `:active`, and
//! [`compute_styles_for`] the [`Media`] it's shown on, for `@media`.

mod background;
mod calc;
mod cascade;
mod color;
mod custom;
mod decode;
mod effects;
mod flex;
mod media;
mod properties;
mod rule_index;
mod selector;
mod style;
mod stylesheet;
mod values;

pub use background::{
    BackgroundImage, BackgroundPosition, BackgroundRepeat, BackgroundSize, ColorStop,
    GradientDirection, LinearGradient, Repeat,
};
pub use cascade::{
    AuthorSheets, Styles, compute_styles, compute_styles_for, compute_styles_with,
    compute_styles_with_state, user_agent_stylesheet,
};
pub use color::Color;
pub use custom::CustomProperties;
pub use decode::decode_stylesheet;
pub use effects::{BoxShadow, Corner, CornerRadius, FilterFunction};
pub use flex::{Align, FlexBasis, FlexDirection, FlexWrap};
pub use media::{ColorScheme, Media};
pub use selector::{ElementState, PseudoElement};
pub use style::ComputedStyle;
pub use stylesheet::{Import, Stylesheet};
pub use values::{
    Appearance, BorderSide, BorderStyle, BoxSizing, Clear, Cursor, Display, Edges, Float,
    FontFamily, FontStyle, FontWeight, GenericFontFamily, LengthPercentage, LengthPercentageAuto,
    LineHeight, ListStyleType, Overflow, Position, Side, TextAlign, TextDecorationLine,
    TextDecorationStyle, TextOverflow, VerticalAlign, Visibility, WhiteSpace,
};

#[cfg(test)]
mod tests;
