//! Values for flex layout (CSS Flexible Box Layout 1) and the box
//! alignment keywords it uses (CSS Box Alignment 3).

use cssparser::Parser;

use crate::LengthPercentageAuto;

/// `flex-direction`: the main axis, and which way items go along it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlexDirection {
    #[default]
    Row,
    RowReverse,
    Column,
    ColumnReverse,
}

impl FlexDirection {
    /// Whether the main axis is horizontal.
    pub fn is_row(self) -> bool {
        matches!(self, Self::Row | Self::RowReverse)
    }

    /// Whether items go from the main axis's end to its start.
    pub fn is_reversed(self) -> bool {
        matches!(self, Self::RowReverse | Self::ColumnReverse)
    }
}

/// `flex-wrap`: whether items wrap onto more lines, and which way the
/// lines go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlexWrap {
    #[default]
    NoWrap,
    Wrap,
    WrapReverse,
}

/// A box alignment keyword, as `justify-content`, `align-items`,
/// `align-self` and `align-content` take. Each property takes some of
/// them; `left` and `right` only make sense for `justify-content`, and
/// the `space-*` ones only for the `-content` properties. `safe` and
/// `unsafe` are accepted and ignored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    /// `align-self: auto`: the parent's `align-items`.
    Auto,
    #[default]
    Normal,
    Stretch,
    FlexStart,
    FlexEnd,
    Center,
    Start,
    End,
    SelfStart,
    SelfEnd,
    Left,
    Right,
    Baseline,
    LastBaseline,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

/// `flex-basis`: the size an item starts from before it grows or shrinks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FlexBasis {
    /// `content`: the item's own content size.
    Content,
    /// A length or percentage of the container's main size, or `auto`
    /// for the item's `width` or `height`.
    Size(LengthPercentageAuto),
}

impl Default for FlexBasis {
    fn default() -> Self {
        Self::Size(LengthPercentageAuto::Auto)
    }
}

pub(crate) fn flex_direction_keyword(name: &str) -> Option<FlexDirection> {
    Some(match name {
        "row" => FlexDirection::Row,
        "row-reverse" => FlexDirection::RowReverse,
        "column" => FlexDirection::Column,
        "column-reverse" => FlexDirection::ColumnReverse,
        _ => return None,
    })
}

pub(crate) fn flex_wrap_keyword(name: &str) -> Option<FlexWrap> {
    Some(match name {
        "nowrap" => FlexWrap::NoWrap,
        "wrap" => FlexWrap::Wrap,
        "wrap-reverse" => FlexWrap::WrapReverse,
        _ => return None,
    })
}

/// Which alignment property a keyword is for, as each takes a different
/// set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AlignProperty {
    JustifyContent,
    AlignContent,
    AlignItems,
    AlignSelf,
}

/// Parses an alignment property's value: an optional `safe` or `unsafe`,
/// then one of the keywords it takes; `first baseline` and `last baseline`
/// too where baselines apply.
pub(crate) fn parse_align(input: &mut Parser, property: AlignProperty) -> Result<Align, ()> {
    use AlignProperty as P;
    let content = matches!(property, P::JustifyContent | P::AlignContent);
    let mut name = input.expect_ident_cloned().map_err(|_| ())?;
    if name.eq_ignore_ascii_case("safe") || name.eq_ignore_ascii_case("unsafe") {
        name = input.expect_ident_cloned().map_err(|_| ())?;
    } else if name.eq_ignore_ascii_case("first") || name.eq_ignore_ascii_case("last") {
        let last = name.eq_ignore_ascii_case("last");
        input.expect_ident_matching("baseline").map_err(|_| ())?;
        if property == P::JustifyContent {
            return Err(());
        }
        return Ok(if last {
            Align::LastBaseline
        } else {
            Align::Baseline
        });
    }
    let align = match name.to_ascii_lowercase().as_str() {
        "auto" if property == P::AlignSelf => Align::Auto,
        "normal" => Align::Normal,
        "stretch" => Align::Stretch,
        "flex-start" => Align::FlexStart,
        "flex-end" => Align::FlexEnd,
        "center" => Align::Center,
        "start" => Align::Start,
        "end" => Align::End,
        "self-start" if !content => Align::SelfStart,
        "self-end" if !content => Align::SelfEnd,
        "left" if property == P::JustifyContent => Align::Left,
        "right" if property == P::JustifyContent => Align::Right,
        "baseline" if property != P::JustifyContent => Align::Baseline,
        "space-between" if content => Align::SpaceBetween,
        "space-around" if content => Align::SpaceAround,
        "space-evenly" if content => Align::SpaceEvenly,
        _ => return Err(()),
    };
    Ok(align)
}

/// A non-negative number, as `flex-grow` and `flex-shrink` take.
pub(crate) fn parse_flex_factor(input: &mut Parser) -> Result<f32, ()> {
    let value = input.expect_number().map_err(|_| ())?;
    if value < 0.0 {
        return Err(());
    }
    Ok(value)
}
