//! Building the box tree: which elements generate block boxes, which are
//! inline content, and where anonymous blocks wrap inline runs.

use std::borrow::Cow;

use prism_css::{ComputedStyle, Display, Float, ListStyleType, PseudoElement, Styles, WhiteSpace};
use prism_dom::{Document, Element, NodeData, NodeId, Url};

use crate::fragment::TextDecorations;

/// A block-level box.
pub(crate) struct BlockBox<'a> {
    /// `None` for an anonymous block wrapping inline content.
    pub node: Option<NodeId>,
    /// For a form control: what kind it is.
    pub control: Option<Control>,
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

/// A form control, which draws or sizes itself in its own way.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Control {
    /// A one-line text field, `size` characters wide.
    TextField {
        size: u32,
    },
    /// An `<input>` button, sized by its label.
    InputButton,
    /// A `<button>`, whose content is centred down it.
    Button,
    /// A drop-down list, as wide as its widest option.
    Select {
        labels: Vec<String>,
    },
    /// A multi-line text field, `cols` characters by `rows` lines.
    TextArea {
        cols: u32,
        rows: u32,
    },
    Checkbox {
        checked: bool,
    },
    Radio {
        checked: bool,
    },
}

impl Control {
    /// Whether the control's one line of content is centred down it, as
    /// browsers centre the text in a tall field or button.
    pub(crate) fn centres_content(&self) -> bool {
        matches!(
            self,
            Self::TextField { .. } | Self::InputButton | Self::Button | Self::Select { .. }
        )
    }
}

/// What a replaced element shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Replaced {
    /// The image, resolved against the document's base URL, or `None` if
    /// there's none to show.
    pub image: Option<Url>,
}

pub(crate) enum InlineItem<'a> {
    Text(Cow<'a, str>),
    /// A text field's placeholder, drawn in grey.
    Placeholder(String),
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
    /// A floated box, placed beside the lines from where it's met.
    Float(Box<BlockBox<'a>>),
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

    /// Whether the box floats.
    pub(crate) fn is_float(&self) -> bool {
        self.style.float != Float::None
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
                control: None,
                style,
                contents: Contents::Replaced(replaced),
                marker,
                decorations,
            };
        }
        let element = self.document.node(node).as_element();
        if let Some((control, contents)) = element.and_then(|e| control_of(self.document, node, e))
        {
            // One-line controls don't wrap, and clip what doesn't fit.
            let style = if matches!(control, Control::TextArea { .. } | Control::Button) {
                style
            } else {
                let mut owned = style.into_owned();
                owned.white_space = WhiteSpace::Nowrap;
                owned.overflow_x = prism_css::Overflow::Hidden;
                owned.overflow_y = prism_css::Overflow::Hidden;
                Cow::Owned(owned)
            };
            return BlockBox {
                node: Some(node),
                control: Some(control),
                style,
                contents,
                marker,
                decorations,
            };
        }
        let mut children = Vec::new();
        children.extend(self.pseudo(node, PseudoElement::Before, decorations));
        let mut ordinal = list_start(self.document, node);
        for child in self.document.children(node) {
            match &self.document.node(child).data {
                NodeData::Text(text) => {
                    children.push(Child::Inline(InlineItem::Text(Cow::Borrowed(text))));
                }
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
                        _ if child_style.float != Float::None => {
                            let block = self.block(
                                child,
                                Cow::Borrowed(child_style),
                                None,
                                TextDecorations::NONE,
                            );
                            children.push(Child::Inline(InlineItem::Float(Box::new(block))));
                        }
                        Display::Block | Display::Flex => {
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
                        Display::InlineBlock | Display::InlineFlex => {
                            children.push(Child::Inline(InlineItem::Atomic(Box::new(self.block(
                                child,
                                Cow::Borrowed(child_style),
                                None,
                                // Decorations don't propagate into
                                // inline-blocks.
                                TextDecorations::NONE,
                            )))));
                        }
                        Display::Inline if is_atomic_element(element) => {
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

        children.extend(self.pseudo(node, PseudoElement::After, decorations));
        let only_out_of_flow = children.iter().all(|c| match c {
            Child::Inline(item) => {
                matches!(item, InlineItem::OutOfFlow(_) | InlineItem::Float(_))
                    || is_collapsible_space(item, style.white_space)
            }
            Child::Block(_) => false,
        });
        // A flex container's children are each a flex item, and runs of
        // text between them anonymous ones.
        let contents = if style.is_flex_container() {
            self.wrap_inline_runs(children, &style, decorations)
        } else if children.iter().all(|c| matches!(c, Child::Inline(_))) && !only_out_of_flow {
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
            control: element
                .filter(|e| e.is_html("button"))
                .map(|_| Control::Button),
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
                matches!(item, InlineItem::OutOfFlow(_) | InlineItem::Float(_))
                    || is_collapsible_space(item, parent.white_space)
            }) {
                for item in run.drain(..) {
                    if let InlineItem::OutOfFlow(block) | InlineItem::Float(block) = item {
                        blocks.push(*block);
                    }
                }
                return;
            }
            blocks.push(BlockBox {
                node: None,
                control: None,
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
        let generated = |builder: &Self, pseudo| {
            builder
                .pseudo(node, pseudo, decorations)
                .map(|child| match child {
                    Child::Inline(item) => item,
                    // A block in an inline element is laid out as one unit.
                    Child::Block(block) => InlineItem::Atomic(block),
                })
        };
        children.extend(generated(self, PseudoElement::Before));
        for child in self.document.children(node) {
            match &self.document.node(child).data {
                NodeData::Text(text) => children.push(InlineItem::Text(Cow::Borrowed(text))),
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
                        _ if child_style.float != Float::None => {
                            children.push(InlineItem::Float(Box::new(self.block(
                                child,
                                Cow::Borrowed(child_style),
                                None,
                                TextDecorations::NONE,
                            ))));
                        }
                        Display::InlineBlock | Display::InlineFlex => {
                            children.push(InlineItem::Atomic(Box::new(self.block(
                                child,
                                Cow::Borrowed(child_style),
                                None,
                                TextDecorations::NONE,
                            ))));
                        }
                        _ if is_atomic_element(element) => {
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
        children.extend(generated(self, PseudoElement::After));
        InlineItem::Span {
            node,
            style,
            decorations,
            children,
        }
    }

    /// The box `node`'s `pseudo` pseudo-element generates, if any, inside
    /// boxes decorated with `outer`.
    fn pseudo(
        &self,
        node: NodeId,
        pseudo: PseudoElement,
        outer: TextDecorations,
    ) -> Option<Child<'a>> {
        let style = self.styles.pseudo(node, pseudo)?;
        let text = style.content.as_deref().unwrap_or_default();
        // Only white space generates no line.
        let blank = is_collapsible_space(&InlineItem::Text(Cow::Borrowed(text)), style.white_space);
        let items = || {
            if blank {
                Vec::new()
            } else {
                vec![InlineItem::Text(Cow::Borrowed(text))]
            }
        };
        let block = |decorations| {
            Box::new(BlockBox {
                // Generated content belongs to its element, which hit-testing
                // finds around it.
                node: None,
                control: None,
                style: Cow::Borrowed(style),
                contents: Contents::Inline(items()),
                marker: None,
                decorations,
            })
        };
        Some(if style.position.is_out_of_flow() {
            Child::Inline(InlineItem::OutOfFlow(block(TextDecorations::NONE)))
        } else if style.float != Float::None {
            Child::Inline(InlineItem::Float(block(TextDecorations::NONE)))
        } else {
            match style.display {
                Display::None => return None,
                Display::Block | Display::ListItem | Display::Flex => {
                    Child::Block(block(outer.with(style)))
                }
                Display::InlineBlock | Display::InlineFlex => {
                    Child::Inline(InlineItem::Atomic(block(TextDecorations::NONE)))
                }
                Display::Inline => Child::Inline(InlineItem::Span {
                    node,
                    style,
                    decorations: outer.with(style),
                    children: items(),
                }),
            }
        })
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
                && self.styles.get(id).is_some_and(|s| {
                    matches!(
                        s.display,
                        Display::Block | Display::ListItem | Display::Flex
                    )
                })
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
                matches!(
                    s.display,
                    Display::None | Display::InlineBlock | Display::InlineFlex
                ) || s.position.is_out_of_flow()
                    || s.float != Float::None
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

/// Whether `element` is laid out as one unit in a line even when it's
/// `display: inline`: replaced elements and form controls.
fn is_atomic_element(element: &Element) -> bool {
    is_replaced(element)
        || ["input", "select", "textarea", "button"]
            .iter()
            .any(|name| element.is_html(name))
}

/// The control an `<input>`, `<select>` or `<textarea>` is, and the content
/// it shows. `<button>`s keep their own content, so aren't handled here.
fn control_of<'a>(
    document: &'a Document,
    node: NodeId,
    element: &'a Element,
) -> Option<(Control, Contents<'a>)> {
    let text = |text: String| Contents::Inline(vec![InlineItem::Text(Cow::Owned(text))]);
    if element.is_html("input") {
        let kind = element.attr("type").unwrap_or("text").to_ascii_lowercase();
        let value = element.attr("value");
        let number = |name: &str, default: u32| {
            element
                .attr(name)
                .and_then(|v| v.trim().parse().ok())
                .filter(|&n| n > 0)
                .unwrap_or(default)
        };
        return Some(match kind.as_str() {
            "checkbox" => (
                Control::Checkbox {
                    checked: element.attr("checked").is_some(),
                },
                Contents::Inline(Vec::new()),
            ),
            "radio" => (
                Control::Radio {
                    checked: element.attr("checked").is_some(),
                },
                Contents::Inline(Vec::new()),
            ),
            "submit" | "reset" | "button" => {
                let default = match kind.as_str() {
                    "submit" => "Submit",
                    "reset" => "Reset",
                    _ => "",
                };
                (
                    Control::InputButton,
                    text(value.unwrap_or(default).to_owned()),
                )
            }
            _ => {
                let size = number("size", 20);
                let contents = match value.filter(|v| !v.is_empty()) {
                    Some(value) if kind == "password" => text("•".repeat(value.chars().count())),
                    Some(value) => text(value.to_owned()),
                    None => match element.attr("placeholder").filter(|p| !p.is_empty()) {
                        Some(placeholder) => Contents::Inline(vec![InlineItem::Placeholder(
                            placeholder.replace(['\n', '\r'], ""),
                        )]),
                        None => Contents::Inline(Vec::new()),
                    },
                };
                (Control::TextField { size }, contents)
            }
        });
    }
    if element.is_html("select") {
        let options: Vec<NodeId> = document
            .descendants(node)
            .filter(|&id| {
                document
                    .node(id)
                    .as_element()
                    .is_some_and(|e| e.is_html("option"))
            })
            .collect();
        let label = |id: NodeId| {
            let option = document.node(id).as_element().expect("an option");
            match option.attr("label").filter(|l| !l.is_empty()) {
                Some(label) => label.to_owned(),
                None => document
                    .text_content(id)
                    .split_ascii_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
            }
        };
        // The last option marked selected, as each one selected unselects
        // the others; else the first that isn't disabled.
        let attr = |id: NodeId, name: &str| {
            document
                .node(id)
                .as_element()
                .is_some_and(|e| e.attr(name).is_some())
        };
        let chosen = options
            .iter()
            .rev()
            .find(|&&id| attr(id, "selected"))
            .or_else(|| options.iter().find(|&&id| !attr(id, "disabled")))
            .copied();
        let labels = options.iter().map(|&id| label(id)).collect();
        let shown = chosen.map(label).unwrap_or_default();
        return Some((Control::Select { labels }, text(shown)));
    }
    if element.is_html("textarea") {
        let number = |name: &str, default: u32| {
            element
                .attr(name)
                .and_then(|v| v.trim().parse().ok())
                .filter(|&n| n > 0)
                .unwrap_or(default)
        };
        // A newline right after the start tag isn't part of the value.
        let value = document.text_content(node);
        let value = value.strip_prefix('\n').unwrap_or(&value).to_owned();
        let contents = if value.is_empty() {
            match element.attr("placeholder").filter(|p| !p.is_empty()) {
                Some(placeholder) => {
                    Contents::Inline(vec![InlineItem::Placeholder(placeholder.to_owned())])
                }
                None => Contents::Inline(Vec::new()),
            }
        } else {
            text(value)
        };
        return Some((
            Control::TextArea {
                cols: number("cols", 20),
                rows: number("rows", 2),
            },
            contents,
        ));
    }
    None
}

/// Whether `item` would collapse away entirely.
pub(crate) fn is_collapsible_space(item: &InlineItem, white_space: WhiteSpace) -> bool {
    match item {
        InlineItem::Text(text) => {
            white_space.collapses_spaces() && text.chars().all(char::is_whitespace)
        }
        InlineItem::Placeholder(_)
        | InlineItem::Span { .. }
        | InlineItem::LineBreak(_)
        | InlineItem::OutOfFlow(_)
        | InlineItem::Atomic(_)
        | InlineItem::Float(_) => false,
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

    /// The text the control with id `id` shows.
    fn control_text(html: &str, id: &str) -> String {
        let document = Document::parse_html(html);
        let node = document.element_by_id(id).unwrap();
        let element = document.node(node).as_element().unwrap();
        let (_, contents) = control_of(&document, node, element).unwrap();
        match contents {
            Contents::Inline(items) => items
                .iter()
                .map(|item| match item {
                    InlineItem::Text(text) => text.to_string(),
                    InlineItem::Placeholder(text) => format!("[{text}]"),
                    _ => String::new(),
                })
                .collect(),
            _ => panic!("no inline content"),
        }
    }

    #[test]
    fn controls_show_their_values() {
        let html = "<select id=a><option>One<option selected>Two<option selected>  Three \n here </select>\
                    <select id=b><option disabled>Off<option label=Labelled>x</select>\
                    <select id=empty></select>\
                    <input id=v value=Hi><input id=p placeholder=Search><input id=pw type=password value=abc>\
                    <input id=s type=submit><input id=r type=reset value=Clear>\
                    <textarea id=t>\nfirst\nsecond</textarea>";
        assert_eq!(control_text(html, "a"), "Three here");
        assert_eq!(control_text(html, "b"), "Labelled");
        assert_eq!(control_text(html, "empty"), "");
        assert_eq!(control_text(html, "v"), "Hi");
        assert_eq!(control_text(html, "p"), "[Search]");
        assert_eq!(control_text(html, "pw"), "•••");
        assert_eq!(control_text(html, "s"), "Submit");
        assert_eq!(control_text(html, "r"), "Clear");
        assert_eq!(control_text(html, "t"), "first\nsecond");
    }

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
