//! Building the box tree: which elements generate block boxes, which are
//! inline content, and where anonymous blocks wrap inline runs.

use std::borrow::Cow;

use prism_css::{ComputedStyle, Display, ListStyleType, Styles, WhiteSpace};
use prism_dom::{Document, Element, NodeData, NodeId, Url};

use crate::fragment::TextDecorations;

/// A block-level box.
pub(crate) struct BlockBox<'a> {
    /// `None` for an anonymous block wrapping inline content.
    pub node: Option<NodeId>,
    pub style: Cow<'a, ComputedStyle>,
    pub contents: Contents<'a>,
    /// For list items: the marker to draw, already numbered.
    pub marker: Option<Marker>,
    /// The decorations of this box and the blocks around it, which its
    /// text is drawn with.
    pub decorations: TextDecorations,
}

pub(crate) enum Contents<'a> {
    Blocks(Vec<BlockBox<'a>>),
    /// An inline formatting context.
    Inline(Vec<InlineItem<'a>>),
    /// A replaced element, such as an image: content from outside the
    /// document, sized by its own natural size.
    Replaced(Replaced),
}

/// What a replaced element shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Replaced {
    /// The image, resolved against the document's base URL, or `None` if
    /// there's none to show.
    pub image: Option<Url>,
}

pub(crate) enum InlineItem<'a> {
    Text(&'a str),
    /// An inline element and its content.
    Span {
        node: NodeId,
        style: &'a ComputedStyle,
        /// The decorations of this element and the boxes around it.
        decorations: TextDecorations,
        children: Vec<InlineItem<'a>>,
    },
    /// A `<br>`.
    LineBreak(&'a ComputedStyle),
    /// An absolutely positioned box, which takes no space in the line; it
    /// marks its static position.
    OutOfFlow(Box<BlockBox<'a>>),
    /// An inline-level block, such as an inline-block, laid out as one unit
    /// in the line.
    Atomic(Box<BlockBox<'a>>),
}

/// A list item's marker.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Marker {
    Disc,
    Circle,
    Square,
    Text(String),
}

/// The box tree for `document`, rooted at its root element's box.
pub(crate) fn build<'a>(document: &'a Document, styles: &'a Styles) -> Option<BlockBox<'a>> {
    let root = document.root_element()?;
    let style = styles.get(root)?;
    if style.display == Display::None {
        return None;
    }
    let builder = Builder { document, styles };
    Some(builder.block(root, Cow::Borrowed(style), None, TextDecorations::NONE))
}

struct Builder<'a> {
    document: &'a Document,
    styles: &'a Styles,
}

/// A child of a block container, before inline runs are grouped.
enum Child<'a> {
    Block(Box<BlockBox<'a>>),
    Inline(InlineItem<'a>),
}

impl BlockBox<'_> {
    /// Whether the box is out of normal flow: absolutely positioned.
    pub(crate) fn is_out_of_flow(&self) -> bool {
        self.style.position.is_out_of_flow()
    }
}

impl<'a> Builder<'a> {
    /// The box for `node`, inside blocks decorated with `outer`.
    fn block(
        &self,
        node: NodeId,
        style: Cow<'a, ComputedStyle>,
        marker: Option<Marker>,
        outer: TextDecorations,
    ) -> BlockBox<'a> {
        let decorations = outer.with(&style);
        if let Some(replaced) = self.replaced(node) {
            return BlockBox {
                node: Some(node),
                style,
                contents: Contents::Replaced(replaced),
                marker,
                decorations,
            };
        }
        let mut children = Vec::new();
        let mut ordinal = list_start(self.document, node);
        for child in self.document.children(node) {
            match &self.document.node(child).data {
                NodeData::Text(text) => children.push(Child::Inline(InlineItem::Text(text))),
                NodeData::Element(element) => {
                    let Some(child_style) = self.styles.get(child) else {
                        continue;
                    };
                    match child_style.display {
                        Display::None => {}
                        _ if child_style.position.is_out_of_flow() => {
                            let block = self.block(
                                child,
                                Cow::Borrowed(child_style),
                                None,
                                // Decorations don't propagate to out-of-flow
                                // descendants.
                                TextDecorations::NONE,
                            );
                            children.push(Child::Inline(InlineItem::OutOfFlow(Box::new(block))));
                        }
                        Display::Block => {
                            children.push(Child::Block(Box::new(self.block(
                                child,
                                Cow::Borrowed(child_style),
                                None,
                                decorations,
                            ))));
                        }
                        Display::ListItem => {
                            let marker = marker_for(child_style.list_style_type, ordinal);
                            ordinal += 1;
                            children.push(Child::Block(Box::new(self.block(
                                child,
                                Cow::Borrowed(child_style),
                                marker,
                                decorations,
                            ))));
                        }
                        Display::InlineBlock => {
                            children.push(Child::Inline(InlineItem::Atomic(Box::new(self.block(
                                child,
                                Cow::Borrowed(child_style),
                                None,
                                // Decorations don't propagate into
                                // inline-blocks.
                                TextDecorations::NONE,
                            )))));
                        }
                        Display::Inline if is_replaced(element) => {
                            children.push(Child::Inline(InlineItem::Atomic(Box::new(self.block(
                                child,
                                Cow::Borrowed(child_style),
                                None,
                                TextDecorations::NONE,
                            )))));
                        }
                        Display::Inline if element.is_html("br") => {
                            children.push(Child::Inline(InlineItem::LineBreak(child_style)));
                        }
                        // An inline element holding blocks is laid out as a
                        // block, rather than split around them.
                        Display::Inline if self.has_block_descendant(child) => {
                            children.push(Child::Block(Box::new(self.block(
                                child,
                                Cow::Borrowed(child_style),
                                None,
                                decorations,
                            ))));
                        }
                        Display::Inline => {
                            children.push(Child::Inline(self.inline(
                                child,
                                child_style,
                                decorations,
                            )));
                        }
                    }
                }
                _ => {}
            }
        }

        let only_out_of_flow = children.iter().all(|c| match c {
            Child::Inline(item) => {
                matches!(item, InlineItem::OutOfFlow(_))
                    || is_collapsible_space(item, style.white_space)
            }
            Child::Block(_) => false,
        });
        let contents =
            if children.iter().all(|c| matches!(c, Child::Inline(_))) && !only_out_of_flow {
                Contents::Inline(
                    children
                        .into_iter()
                        .filter_map(|c| match c {
                            Child::Inline(item) => Some(item),
                            Child::Block(_) => None,
                        })
                        .collect(),
                )
            } else {
                self.wrap_inline_runs(children, &style, decorations)
            };
        BlockBox {
            node: Some(node),
            style,
            contents,
            marker,
            decorations,
        }
    }

    /// Groups runs of inline children into anonymous blocks, dropping runs
    /// that are only collapsible white space.
    fn wrap_inline_runs(
        &self,
        children: Vec<Child<'a>>,
        parent: &ComputedStyle,
        decorations: TextDecorations,
    ) -> Contents<'a> {
        let mut blocks = Vec::new();
        let mut run: Vec<InlineItem<'a>> = Vec::new();
        let flush = |run: &mut Vec<InlineItem<'a>>, blocks: &mut Vec<BlockBox<'a>>| {
            // A run of only white space and out-of-flow boxes makes no
            // anonymous block: the boxes go between the blocks.
            if run.iter().all(|item| {
                matches!(item, InlineItem::OutOfFlow(_))
                    || is_collapsible_space(item, parent.white_space)
            }) {
                for item in run.drain(..) {
                    if let InlineItem::OutOfFlow(block) = item {
                        blocks.push(*block);
                    }
                }
                return;
            }
            blocks.push(BlockBox {
                node: None,
                style: Cow::Owned(anonymous_style(parent)),
                contents: Contents::Inline(std::mem::take(run)),
                marker: None,
                decorations,
            });
        };
        for child in children {
            match child {
                Child::Inline(item) => run.push(item),
                Child::Block(block) => {
                    flush(&mut run, &mut blocks);
                    blocks.push(*block);
                }
            }
        }
        flush(&mut run, &mut blocks);
        Contents::Blocks(blocks)
    }

    /// The inline item for `node`, inside boxes decorated with `outer`.
    fn inline(
        &self,
        node: NodeId,
        style: &'a ComputedStyle,
        outer: TextDecorations,
    ) -> InlineItem<'a> {
        let decorations = outer.with(style);
        let mut children = Vec::new();
        for child in self.document.children(node) {
            match &self.document.node(child).data {
                NodeData::Text(text) => children.push(InlineItem::Text(text)),
                NodeData::Element(element) => {
                    let Some(child_style) = self.styles.get(child) else {
                        continue;
                    };
                    match child_style.display {
                        Display::None => {}
                        _ if child_style.position.is_out_of_flow() => {
                            children.push(InlineItem::OutOfFlow(Box::new(self.block(
                                child,
                                Cow::Borrowed(child_style),
                                None,
                                TextDecorations::NONE,
                            ))));
                        }
                        Display::InlineBlock => {
                            children.push(InlineItem::Atomic(Box::new(self.block(
                                child,
                                Cow::Borrowed(child_style),
                                None,
                                TextDecorations::NONE,
                            ))));
                        }
                        _ if is_replaced(element) => {
                            children.push(InlineItem::Atomic(Box::new(self.block(
                                child,
                                Cow::Borrowed(child_style),
                                None,
                                TextDecorations::NONE,
                            ))));
                        }
                        _ if element.is_html("br") => {
                            children.push(InlineItem::LineBreak(child_style))
                        }
                        _ => children.push(self.inline(child, child_style, decorations)),
                    }
                }
                _ => {}
            }
        }
        InlineItem::Span {
            node,
            style,
            decorations,
            children,
        }
    }

    /// What `node` shows if it's a replaced element.
    fn replaced(&self, node: NodeId) -> Option<Replaced> {
        let element = self.document.node(node).as_element()?;
        is_replaced(element).then(|| Replaced {
            image: element
                .attr("src")
                .filter(|src| !src.trim().is_empty())
                .and_then(|src| self.document.resolve(src.trim())),
        })
    }

    fn has_block_descendant(&self, node: NodeId) -> bool {
        self.document.descendants(node).skip(1).any(|id| {
            self.document.node(id).as_element().is_some()
                && self
                    .styles
                    .get(id)
                    .is_some_and(|s| matches!(s.display, Display::Block | Display::ListItem))
                && !self.hidden_by_ancestor(id, node)
        })
    }

    /// Whether an element between `id` and `top`, or `id` itself, is
    /// `display: none` or out of flow, so `id` doesn't make `top` hold
    /// blocks.
    fn hidden_by_ancestor(&self, id: NodeId, top: NodeId) -> bool {
        let mut current = Some(id);
        while let Some(ancestor) = current {
            if ancestor == top {
                return false;
            }
            if self.styles.get(ancestor).is_some_and(|s| {
                matches!(s.display, Display::None | Display::InlineBlock)
                    || s.position.is_out_of_flow()
            }) {
                return true;
            }
            current = self.document.node(ancestor).parent();
        }
        false
    }
}

/// Whether `element` is a replaced element Prism lays out as one.
fn is_replaced(element: &Element) -> bool {
    element.is_html("img")
}

/// Whether `item` would collapse away entirely.
fn is_collapsible_space(item: &InlineItem, white_space: WhiteSpace) -> bool {
    match item {
        InlineItem::Text(text) => {
            white_space.collapses_spaces() && text.chars().all(char::is_whitespace)
        }
        InlineItem::Span { .. }
        | InlineItem::LineBreak(_)
        | InlineItem::OutOfFlow(_)
        | InlineItem::Atomic(_) => false,
    }
}

/// The style of an anonymous block: inherited properties from its parent,
/// everything else initial.
fn anonymous_style(parent: &ComputedStyle) -> ComputedStyle {
    ComputedStyle {
        display: Display::Block,
        ..ComputedStyle::inherited_from(parent)
    }
}

/// The number of an ordered list's first item.
fn list_start(document: &Document, node: NodeId) -> i64 {
    document
        .node(node)
        .as_element()
        .filter(|e| e.is_html("ol"))
        .and_then(|e| e.attr("start"))
        .and_then(|start| start.trim().parse().ok())
        .unwrap_or(1)
}

fn marker_for(kind: ListStyleType, ordinal: i64) -> Option<Marker> {
    Some(match kind {
        ListStyleType::None => return None,
        ListStyleType::Disc => Marker::Disc,
        ListStyleType::Circle => Marker::Circle,
        ListStyleType::Square => Marker::Square,
        ListStyleType::Decimal => Marker::Text(format!("{ordinal}.")),
        ListStyleType::LowerAlpha => Marker::Text(format!("{}.", alphabetic(ordinal))),
        ListStyleType::UpperAlpha => {
            Marker::Text(format!("{}.", alphabetic(ordinal).to_uppercase()))
        }
        ListStyleType::LowerRoman => Marker::Text(format!("{}.", roman(ordinal))),
        ListStyleType::UpperRoman => Marker::Text(format!("{}.", roman(ordinal).to_uppercase())),
    })
}

/// `a`, `b`, … `z`, `aa`, …; falls back to decimal outside 1 and up.
fn alphabetic(mut n: i64) -> String {
    if n < 1 {
        return n.to_string();
    }
    let mut letters = Vec::new();
    while n > 0 {
        n -= 1;
        letters.push(char::from(b'a' + (n % 26) as u8));
        n /= 26;
    }
    letters.iter().rev().collect()
}

/// Lowercase roman numerals; falls back to decimal outside 1 to 3999.
fn roman(n: i64) -> String {
    if !(1..4000).contains(&n) {
        return n.to_string();
    }
    const NUMERALS: [(i64, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut n = n;
    let mut out = String::new();
    for (value, numeral) in NUMERALS {
        while n >= value {
            out.push_str(numeral);
            n -= value;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_markers() {
        assert_eq!(roman(1994), "mcmxciv");
        assert_eq!(roman(4), "iv");
        assert_eq!(alphabetic(1), "a");
        assert_eq!(alphabetic(27), "aa");
        assert_eq!(
            marker_for(ListStyleType::UpperRoman, 3),
            Some(Marker::Text("III.".into()))
        );
    }
}
