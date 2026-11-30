//! The document tree, and HTML parsing into it.
//!
//! Nodes live in one arena owned by the [`Document`] and refer to each other
//! by [`NodeId`], so the tree has no reference counting or interior
//! mutability.
//!
//! [`decode_html`] turns a fetched document's bytes into the text to parse,
//! choosing its character encoding as browsers do.

mod decode;
mod parse;
mod refresh;

pub use encoding_rs::Encoding;
pub use html5ever::{LocalName, Namespace, QualName, local_name, ns};
pub use url::Url;

pub use self::decode::decode_html;
pub use self::refresh::{Refresh, parse_refresh};

/// Identifies a node within its [`Document`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(u32);

impl NodeId {
    /// The document node, which is always the root.
    pub const DOCUMENT: Self = Self(0);

    fn index(self) -> usize {
        self.0 as usize
    }
}

/// An element's attribute.
#[derive(Clone, Debug, PartialEq)]
pub struct Attribute {
    pub name: QualName,
    pub value: String,
}

/// An element: its name and attributes.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub name: QualName,
    pub attrs: Vec<Attribute>,
    /// For `<template>`, the fragment holding its contents, which aren't
    /// children of the element itself.
    pub template_contents: Option<NodeId>,
}

impl Element {
    /// The value of the attribute named `name` with no namespace.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.name.ns == ns!() && &*a.name.local == name)
            .map(|a| a.value.as_str())
    }

    /// The element's `id` attribute.
    pub fn id(&self) -> Option<&str> {
        self.attr("id")
    }

    /// The whitespace-separated classes in the element's `class` attribute.
    pub fn classes(&self) -> impl Iterator<Item = &str> {
        self.attr("class")
            .unwrap_or_default()
            .split_ascii_whitespace()
    }

    /// Whether this is the HTML element with local name `local`.
    pub fn is_html(&self, local: &str) -> bool {
        self.name.ns == ns!(html) && &*self.name.local == local
    }
}

/// What kind of node a [`Node`] is, with its kind-specific data.
#[derive(Clone, Debug, PartialEq)]
pub enum NodeData {
    Document,
    /// A `<template>`'s contents.
    Fragment,
    Doctype {
        name: String,
    },
    Element(Element),
    Text(String),
    Comment(String),
    ProcessingInstruction {
        target: String,
        data: String,
    },
}

/// A node and its links to the rest of the tree.
#[derive(Clone, Debug)]
pub struct Node {
    pub data: NodeData,
    parent: Option<NodeId>,
    first_child: Option<NodeId>,
    last_child: Option<NodeId>,
    prev_sibling: Option<NodeId>,
    next_sibling: Option<NodeId>,
}

impl Node {
    fn new(data: NodeData) -> Self {
        Self {
            data,
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
        }
    }

    pub fn parent(&self) -> Option<NodeId> {
        self.parent
    }

    pub fn first_child(&self) -> Option<NodeId> {
        self.first_child
    }

    pub fn last_child(&self) -> Option<NodeId> {
        self.last_child
    }

    pub fn prev_sibling(&self) -> Option<NodeId> {
        self.prev_sibling
    }

    pub fn next_sibling(&self) -> Option<NodeId> {
        self.next_sibling
    }

    pub fn as_element(&self) -> Option<&Element> {
        match &self.data {
            NodeData::Element(element) => Some(element),
            _ => None,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match &self.data {
            NodeData::Text(text) => Some(text),
            _ => None,
        }
    }
}

/// Whether the document renders in quirks mode, as decided by its doctype.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QuirksMode {
    #[default]
    NoQuirks,
    LimitedQuirks,
    Quirks,
}

/// A document tree.
#[derive(Clone, Debug)]
pub struct Document {
    nodes: Vec<Node>,
    pub quirks_mode: QuirksMode,
    /// Where the document came from, after any redirects; `None` for one
    /// made from a string. Set it after parsing. It's the base for the
    /// document's relative URLs unless a `<base href>` says otherwise.
    pub url: Option<Url>,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    /// An empty document holding only the document node.
    pub fn new() -> Self {
        Self {
            nodes: vec![Node::new(NodeData::Document)],
            quirks_mode: QuirksMode::default(),
            url: None,
        }
    }

    /// The URL the document's relative URLs resolve against: the first
    /// `<base>` element with an `href`, resolved against the document's
    /// [`url`](Self::url), or the document's URL without one. `None` if
    /// there's neither.
    pub fn base_url(&self) -> Option<Url> {
        let href = self.descendants(NodeId::DOCUMENT).find_map(|id| {
            let element = self.node(id).as_element()?;
            element.is_html("base").then(|| element.attr("href"))?
        });
        if let Some(href) = href {
            let base = match &self.url {
                Some(url) => url.join(href),
                None => Url::parse(href),
            };
            // An unusable `href` leaves the document's URL as the base.
            if let Ok(base) = base {
                return Some(base);
            }
        }
        self.url.clone()
    }

    /// Resolves `href`, e.g. a link's or a stylesheet's, against the
    /// document's [base URL](Self::base_url). An absolute `href` resolves
    /// to itself even without a base. `None` if it isn't a valid URL.
    pub fn resolve(&self, href: &str) -> Option<Url> {
        match self.base_url() {
            Some(base) => base.join(href).ok(),
            None => Url::parse(href).ok(),
        }
    }

    /// Parses `html` as a full HTML document. Parsing never fails: like any
    /// browser, it recovers from malformed markup.
    ///
    /// It's parsed as with scripting disabled, since Prism doesn't run
    /// scripts: `<noscript>` content is markup, as it is for a browser
    /// with JavaScript off.
    pub fn parse_html(html: &str) -> Self {
        parse::parse_html(html)
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }

    /// The `<html>` element, if there is one.
    pub fn root_element(&self) -> Option<NodeId> {
        self.children(NodeId::DOCUMENT)
            .find(|&id| self.node(id).as_element().is_some())
    }

    /// The first `<body>` child of the root element.
    pub fn body(&self) -> Option<NodeId> {
        let html = self.root_element()?;
        self.children(html).find(|&id| {
            self.node(id)
                .as_element()
                .is_some_and(|e| e.is_html("body"))
        })
    }

    /// The children of `id`, in order.
    pub fn children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(self.node(id).first_child, |&child| {
            self.node(child).next_sibling
        })
    }

    /// `id` and everything under it, in tree order.
    pub fn descendants(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(Some(id), move |&node| {
            if let Some(child) = self.node(node).first_child {
                return Some(child);
            }
            let mut current = node;
            loop {
                if current == id {
                    return None;
                }
                if let Some(next) = self.node(current).next_sibling {
                    return Some(next);
                }
                current = self.node(current).parent?;
            }
        })
    }

    /// The first element in tree order whose `id` attribute is `id`.
    pub fn element_by_id(&self, id: &str) -> Option<NodeId> {
        self.descendants(NodeId::DOCUMENT)
            .find(|&node| self.node(node).as_element().and_then(Element::id) == Some(id))
    }

    /// The text of `id` and its descendants, concatenated.
    pub fn text_content(&self, id: NodeId) -> String {
        self.descendants(id)
            .filter_map(|node| self.node(node).as_text())
            .collect()
    }

    /// Adds a detached node to the arena.
    pub fn create_node(&mut self, data: NodeData) -> NodeId {
        let id = NodeId(u32::try_from(self.nodes.len()).expect("too many nodes"));
        self.nodes.push(Node::new(data));
        id
    }

    /// Appends `child` as the last child of `parent`, detaching it first.
    pub fn append(&mut self, parent: NodeId, child: NodeId) {
        self.detach(child);
        let last = self.nodes[parent.index()].last_child;
        let node = &mut self.nodes[child.index()];
        node.parent = Some(parent);
        node.prev_sibling = last;
        match last {
            Some(last) => self.nodes[last.index()].next_sibling = Some(child),
            None => self.nodes[parent.index()].first_child = Some(child),
        }
        self.nodes[parent.index()].last_child = Some(child);
    }

    /// Inserts `node` immediately before `sibling`, detaching it first.
    pub fn insert_before(&mut self, sibling: NodeId, node: NodeId) {
        self.detach(node);
        let parent = self.nodes[sibling.index()]
            .parent
            .expect("sibling has no parent");
        let prev = self.nodes[sibling.index()].prev_sibling;
        let inserted = &mut self.nodes[node.index()];
        inserted.parent = Some(parent);
        inserted.prev_sibling = prev;
        inserted.next_sibling = Some(sibling);
        self.nodes[sibling.index()].prev_sibling = Some(node);
        match prev {
            Some(prev) => self.nodes[prev.index()].next_sibling = Some(node),
            None => self.nodes[parent.index()].first_child = Some(node),
        }
    }

    /// Removes `id` from its parent, keeping its own children.
    pub fn detach(&mut self, id: NodeId) {
        let node = &mut self.nodes[id.index()];
        let (parent, prev, next) = (node.parent.take(), node.prev_sibling, node.next_sibling);
        node.prev_sibling = None;
        node.next_sibling = None;
        let Some(parent) = parent else { return };
        match prev {
            Some(prev) => self.nodes[prev.index()].next_sibling = next,
            None => self.nodes[parent.index()].first_child = next,
        }
        match next {
            Some(next) => self.nodes[next.index()].prev_sibling = prev,
            None => self.nodes[parent.index()].last_child = prev,
        }
    }

    fn node_mut(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[id.index()]
    }
}

#[cfg(test)]
mod tests;
