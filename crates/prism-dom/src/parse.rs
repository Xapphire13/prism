//! Builds a [`Document`] with html5ever's tree builder.

use std::borrow::Cow;
use std::cell::{Ref, RefCell};

use html5ever::interface::{ElementFlags, NodeOrText, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::{ParseOpts, QualName, parse_document};

use crate::{Attribute, Document, Element, NodeData, NodeId, QuirksMode};

pub(crate) fn parse_html(html: &str) -> Document {
    let mut opts = ParseOpts::default();
    opts.tree_builder.scripting_enabled = false;
    parse_document(Sink::default(), opts).one(html)
}

/// html5ever's tree builder calls the sink through `&self`, so the document
/// is behind a `RefCell` while parsing.
#[derive(Default)]
struct Sink {
    document: RefCell<Document>,
}

impl Sink {
    /// Appends text to `parent`, merging it into a trailing text node as the
    /// tree builder expects.
    fn append_text(&self, parent: NodeId, text: &str) {
        let mut document = self.document.borrow_mut();
        if let Some(last) = document.node(parent).last_child()
            && let NodeData::Text(existing) = &mut document.node_mut(last).data
        {
            existing.push_str(text);
            return;
        }
        let node = document.create_node(NodeData::Text(text.to_owned()));
        document.append(parent, node);
    }

    fn create(&self, data: NodeData) -> NodeId {
        self.document.borrow_mut().create_node(data)
    }
}

fn convert_attrs(attrs: Vec<html5ever::Attribute>) -> Vec<Attribute> {
    attrs
        .into_iter()
        .map(|a| Attribute {
            name: a.name,
            value: a.value.to_string(),
        })
        .collect()
}

impl TreeSink for Sink {
    type Handle = NodeId;
    type Output = Document;
    type ElemName<'a> = Ref<'a, QualName>;

    fn finish(self) -> Document {
        self.document.into_inner()
    }

    fn parse_error(&self, _msg: Cow<'static, str>) {}

    fn get_document(&self) -> NodeId {
        NodeId::DOCUMENT
    }

    fn elem_name<'a>(&'a self, target: &'a NodeId) -> Ref<'a, QualName> {
        Ref::map(self.document.borrow(), |document| {
            &document
                .node(*target)
                .as_element()
                .expect("not an element")
                .name
        })
    }

    fn create_element(
        &self,
        name: QualName,
        attrs: Vec<html5ever::Attribute>,
        flags: ElementFlags,
    ) -> NodeId {
        let template_contents = flags.template.then(|| self.create(NodeData::Fragment));
        self.create(NodeData::Element(Element {
            name,
            attrs: convert_attrs(attrs),
            template_contents,
        }))
    }

    fn create_comment(&self, text: StrTendril) -> NodeId {
        self.create(NodeData::Comment(text.to_string()))
    }

    fn create_pi(&self, target: StrTendril, data: StrTendril) -> NodeId {
        self.create(NodeData::ProcessingInstruction {
            target: target.to_string(),
            data: data.to_string(),
        })
    }

    fn append(&self, parent: &NodeId, child: NodeOrText<NodeId>) {
        match child {
            NodeOrText::AppendNode(node) => self.document.borrow_mut().append(*parent, node),
            NodeOrText::AppendText(text) => self.append_text(*parent, &text),
        }
    }

    fn append_based_on_parent_node(
        &self,
        element: &NodeId,
        prev_element: &NodeId,
        child: NodeOrText<NodeId>,
    ) {
        let has_parent = self.document.borrow().node(*element).parent().is_some();
        if has_parent {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(
        &self,
        name: StrTendril,
        _public_id: StrTendril,
        _system_id: StrTendril,
    ) {
        let node = self.create(NodeData::Doctype {
            name: name.to_string(),
        });
        self.document.borrow_mut().append(NodeId::DOCUMENT, node);
    }

    fn get_template_contents(&self, target: &NodeId) -> NodeId {
        self.document
            .borrow()
            .node(*target)
            .as_element()
            .and_then(|e| e.template_contents)
            .expect("not a template element")
    }

    fn same_node(&self, x: &NodeId, y: &NodeId) -> bool {
        x == y
    }

    fn set_quirks_mode(&self, mode: html5ever::interface::QuirksMode) {
        use html5ever::interface::QuirksMode as Html5everQuirks;
        self.document.borrow_mut().quirks_mode = match mode {
            Html5everQuirks::Quirks => QuirksMode::Quirks,
            Html5everQuirks::LimitedQuirks => QuirksMode::LimitedQuirks,
            Html5everQuirks::NoQuirks => QuirksMode::NoQuirks,
        };
    }

    fn append_before_sibling(&self, sibling: &NodeId, new_node: NodeOrText<NodeId>) {
        match new_node {
            NodeOrText::AppendNode(node) => {
                self.document.borrow_mut().insert_before(*sibling, node);
            }
            NodeOrText::AppendText(text) => {
                let mut document = self.document.borrow_mut();
                if let Some(prev) = document.node(*sibling).prev_sibling()
                    && let NodeData::Text(existing) = &mut document.node_mut(prev).data
                {
                    existing.push_str(&text);
                    return;
                }
                let node = document.create_node(NodeData::Text(text.to_string()));
                document.insert_before(*sibling, node);
            }
        }
    }

    fn add_attrs_if_missing(&self, target: &NodeId, attrs: Vec<html5ever::Attribute>) {
        let mut document = self.document.borrow_mut();
        let NodeData::Element(element) = &mut document.node_mut(*target).data else {
            return;
        };
        for attr in convert_attrs(attrs) {
            if !element.attrs.iter().any(|a| a.name == attr.name) {
                element.attrs.push(attr);
            }
        }
    }

    fn remove_from_parent(&self, target: &NodeId) {
        self.document.borrow_mut().detach(*target);
    }

    fn reparent_children(&self, node: &NodeId, new_parent: &NodeId) {
        let mut document = self.document.borrow_mut();
        while let Some(child) = document.node(*node).first_child() {
            document.append(*new_parent, child);
        }
    }
}
