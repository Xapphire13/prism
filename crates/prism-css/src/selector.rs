//! Selector parsing and matching through the `selectors` crate, over a
//! [`Document`].

use std::borrow::Borrow;
use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;

use cssparser::{ToCss, serialize_identifier};
use precomputed_hash::PrecomputedHash;
use prism_dom::{Document, NodeData, NodeId, ns};
use selectors::attr::{AttrSelectorOperation, CaseSensitivity, NamespaceConstraint};
use selectors::bloom::BloomFilter;
use selectors::context::{
    MatchingContext, MatchingForInvalidation, MatchingMode, NeedsSelectorFlags, QuirksMode,
    SelectorCaches,
};
use selectors::matching::ElementSelectorFlags;
use selectors::parser::{AncestorHashes, SelectorParseErrorKind};
use selectors::{OpaqueElement, SelectorList};

/// The `selectors` crate's view of our types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Impl;

/// A string for identifiers, names and attribute values in selectors.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct CssString(String);

impl From<&str> for CssString {
    fn from(s: &str) -> Self {
        Self(s.to_owned())
    }
}

impl AsRef<str> for CssString {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl Borrow<str> for CssString {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl ToCss for CssString {
    fn to_css<W: fmt::Write>(&self, dest: &mut W) -> fmt::Result {
        serialize_identifier(&self.0, dest)
    }
}

impl PrecomputedHash for CssString {
    fn precomputed_hash(&self) -> u32 {
        bloom_hash(&self.0)
    }
}

/// The hash of a name in the ancestor bloom filter: FNV-1a. Elements'
/// names, ids and classes must hash as selectors' do.
fn bloom_hash(text: &str) -> u32 {
    text.bytes().fold(0x811c_9dc5, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

/// Pseudo-classes other than the tree-structural ones `selectors` handles
/// itself. A selector using any other fails to parse and its rule is
/// dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PseudoClass {
    /// `:hover`: the element under the pointer, and its ancestors.
    Hover,
    /// `:active`: the element being pressed, and its ancestors.
    Active,
    /// `:focus`, which never matches until there's focus in pages.
    Focus,
    /// `:link`: every link, since none counts as visited.
    Link,
    /// `:any-link`.
    AnyLink,
    /// `:visited`, which never matches: history isn't kept, and not
    /// telling pages which links were visited keeps it private.
    Visited,
}

impl ToCss for PseudoClass {
    fn to_css<W: fmt::Write>(&self, dest: &mut W) -> fmt::Result {
        dest.write_str(match self {
            Self::Hover => ":hover",
            Self::Active => ":active",
            Self::Focus => ":focus",
            Self::Link => ":link",
            Self::AnyLink => ":any-link",
            Self::Visited => ":visited",
        })
    }
}

impl selectors::parser::NonTSPseudoClass for PseudoClass {
    fn is_active_or_hover(&self) -> bool {
        matches!(self, Self::Hover | Self::Active)
    }

    fn is_user_action_state(&self) -> bool {
        matches!(self, Self::Hover | Self::Active | Self::Focus)
    }
}

/// The pseudo-elements Prism supports: generated content before and
/// after an element's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PseudoElement {
    Before,
    After,
}

impl ToCss for PseudoElement {
    fn to_css<W: fmt::Write>(&self, dest: &mut W) -> fmt::Result {
        dest.write_str(match self {
            Self::Before => "::before",
            Self::After => "::after",
        })
    }
}

impl selectors::parser::PseudoElement for PseudoElement {
    fn is_before_or_after(&self) -> bool {
        true
    }
}

impl selectors::SelectorImpl for Impl {
    type ExtraMatchingData<'a> = ();
    type AttrValue = CssString;
    type Identifier = CssString;
    type LocalName = CssString;
    type NamespaceUrl = CssString;
    type NamespacePrefix = CssString;
    type BorrowedNamespaceUrl = str;
    type BorrowedLocalName = str;
    type NonTSPseudoClass = PseudoClass;
    type PseudoElement = PseudoElement;
}

/// Parses selector lists. Namespace prefixes aren't supported.
pub(crate) struct SelectorParser;

impl<'i> selectors::Parser<'i> for SelectorParser {
    type Impl = Impl;
    type Error = SelectorParseErrorKind;

    fn parse_is_and_where(&self) -> bool {
        true
    }

    fn parse_pseudo_element(
        &self,
        name: &str,
    ) -> Result<PseudoElement, cssparser::ParseError<SelectorParseErrorKind>> {
        match name.to_ascii_lowercase().as_str() {
            "before" => Ok(PseudoElement::Before),
            "after" => Ok(PseudoElement::After),
            _ => Err(cssparser::ParseError::custom(
                SelectorParseErrorKind::UnsupportedPseudoClassOrElement,
            )),
        }
    }

    fn parse_non_ts_pseudo_class(
        &self,
        name: &str,
    ) -> Result<PseudoClass, cssparser::ParseError<SelectorParseErrorKind>> {
        Ok(match name.to_ascii_lowercase().as_str() {
            "hover" => PseudoClass::Hover,
            "active" => PseudoClass::Active,
            "focus" => PseudoClass::Focus,
            "link" => PseudoClass::Link,
            "any-link" => PseudoClass::AnyLink,
            "visited" => PseudoClass::Visited,
            _ => {
                return Err(cssparser::ParseError::custom(
                    SelectorParseErrorKind::UnsupportedPseudoClassOrElement,
                ));
            }
        })
    }
}

/// What the user is doing to a document's elements, which the
/// user-action pseudo-classes match.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ElementState {
    /// The element under the pointer. It and its ancestors match `:hover`.
    pub hovered: Option<NodeId>,
    /// The element being pressed. It and its ancestors match `:active`.
    pub active: Option<NodeId>,
}

/// Whether `id` is `target` or one of its ancestors.
fn is_inclusive_ancestor(document: &Document, id: NodeId, target: Option<NodeId>) -> bool {
    let mut current = target;
    while let Some(node) = current {
        if node == id {
            return true;
        }
        current = document.node(node).parent();
    }
    false
}

pub(crate) type Selectors = SelectorList<Impl>;

/// An element in a document, as `selectors` sees it.
#[derive(Clone, Copy)]
pub(crate) struct ElementRef<'a> {
    pub document: &'a Document,
    pub id: NodeId,
    state: &'a StateMatching,
}

/// The element state selectors match against, and which elements
/// matching has asked about.
#[derive(Default)]
pub(crate) struct StateMatching {
    state: ElementState,
    /// The elements `:hover` and `:active` have been checked against.
    /// Matching gives the same results under another state that answers
    /// the same for each of them, since everything else it does follows
    /// from those answers.
    tested: RefCell<StateTested>,
}

/// The elements `:hover` and `:active` were checked against while
/// matching.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StateTested {
    pub hover: HashSet<NodeId>,
    pub active: HashSet<NodeId>,
}

impl fmt::Debug for ElementRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "ElementRef({:?})", self.id)
    }
}

impl<'a> ElementRef<'a> {
    fn new(document: &'a Document, id: NodeId, state: &'a StateMatching) -> Option<Self> {
        document.node(id).as_element()?;
        Some(Self {
            document,
            id,
            state,
        })
    }

    fn element(&self) -> &'a prism_dom::Element {
        self.document
            .node(self.id)
            .as_element()
            .expect("ElementRef always points at an element")
    }

    /// The first element among `start` and the siblings `next` leads to.
    fn find_element(
        &self,
        start: Option<NodeId>,
        next: impl Fn(&prism_dom::Node) -> Option<NodeId>,
    ) -> Option<Self> {
        let mut current = start;
        while let Some(id) = current {
            if let Some(element) = Self::new(self.document, id, self.state) {
                return Some(element);
            }
            current = next(self.document.node(id));
        }
        None
    }
}

impl selectors::Element for ElementRef<'_> {
    type Impl = Impl;

    fn opaque(&self) -> OpaqueElement {
        OpaqueElement::new(self.document.node(self.id))
    }

    fn parent_element(&self) -> Option<Self> {
        Self::new(
            self.document,
            self.document.node(self.id).parent()?,
            self.state,
        )
    }

    fn parent_node_is_shadow_root(&self) -> bool {
        false
    }

    fn containing_shadow_host(&self) -> Option<Self> {
        None
    }

    fn is_pseudo_element(&self) -> bool {
        false
    }

    fn prev_sibling_element(&self) -> Option<Self> {
        self.find_element(self.document.node(self.id).prev_sibling(), |n| {
            n.prev_sibling()
        })
    }

    fn next_sibling_element(&self) -> Option<Self> {
        self.find_element(self.document.node(self.id).next_sibling(), |n| {
            n.next_sibling()
        })
    }

    fn first_element_child(&self) -> Option<Self> {
        self.find_element(self.document.node(self.id).first_child(), |n| {
            n.next_sibling()
        })
    }

    fn is_html_element_in_html_document(&self) -> bool {
        self.element().name.ns == ns!(html)
    }

    fn has_local_name(&self, local_name: &str) -> bool {
        &*self.element().name.local == local_name
    }

    fn has_namespace(&self, namespace: &str) -> bool {
        &*self.element().name.ns == namespace
    }

    fn is_same_type(&self, other: &Self) -> bool {
        self.element().name == other.element().name
    }

    fn attr_matches(
        &self,
        namespace: &NamespaceConstraint<&CssString>,
        local_name: &CssString,
        operation: &AttrSelectorOperation<&CssString>,
    ) -> bool {
        self.element().attrs.iter().any(|attr| {
            let namespace_matches = match namespace {
                NamespaceConstraint::Any => true,
                NamespaceConstraint::Specific(ns) => &*attr.name.ns == ns.as_ref(),
            };
            namespace_matches
                && &*attr.name.local == local_name.as_ref()
                && operation.eval_str(&attr.value)
        })
    }

    fn match_non_ts_pseudo_class(
        &self,
        pseudo_class: &PseudoClass,
        _context: &mut MatchingContext<Impl>,
    ) -> bool {
        let state = &self.state.state;
        match pseudo_class {
            PseudoClass::Hover | PseudoClass::Active => {
                let mut tested = self.state.tested.borrow_mut();
                let (target, tested) = if *pseudo_class == PseudoClass::Hover {
                    (state.hovered, &mut tested.hover)
                } else {
                    (state.active, &mut tested.active)
                };
                tested.insert(self.id);
                is_inclusive_ancestor(self.document, self.id, target)
            }
            PseudoClass::Link | PseudoClass::AnyLink => self.is_link(),
            PseudoClass::Visited | PseudoClass::Focus => false,
        }
    }

    fn match_pseudo_element(
        &self,
        pseudo_element: &PseudoElement,
        _context: &mut MatchingContext<Impl>,
    ) -> bool {
        // Elements aren't pseudo-elements; those are matched in their own
        // mode, by `Matcher::matches_pseudo`.
        let _ = pseudo_element;
        false
    }

    fn apply_selector_flags(&self, _flags: ElementSelectorFlags) {}

    fn is_link(&self) -> bool {
        let element = self.element();
        (element.is_html("a") || element.is_html("area") || element.is_html("link"))
            && element.attr("href").is_some()
    }

    fn is_html_slot_element(&self) -> bool {
        false
    }

    fn has_id(&self, id: &CssString, case_sensitivity: CaseSensitivity) -> bool {
        self.element()
            .id()
            .is_some_and(|own| case_sensitivity.eq(own.as_bytes(), id.0.as_bytes()))
    }

    fn has_class(&self, name: &CssString, case_sensitivity: CaseSensitivity) -> bool {
        self.element()
            .classes()
            .any(|class| case_sensitivity.eq(class.as_bytes(), name.0.as_bytes()))
    }

    fn has_custom_state(&self, _name: &CssString) -> bool {
        false
    }

    fn imported_part(&self, _name: &CssString) -> Option<CssString> {
        None
    }

    fn is_part(&self, _name: &CssString) -> bool {
        false
    }

    fn is_empty(&self) -> bool {
        self.document
            .children(self.id)
            .all(|child| match &self.document.node(child).data {
                NodeData::Element(_) => false,
                NodeData::Text(text) => text.is_empty(),
                _ => true,
            })
    }

    fn is_root(&self) -> bool {
        self.document.node(self.id).parent() == Some(NodeId::DOCUMENT)
    }

    fn add_element_unique_hashes(&self, _filter: &mut BloomFilter) -> bool {
        false
    }
}

/// Matches selectors against one document's elements.
///
/// It keeps a bloom filter of the names, ids and classes of the elements
/// whose descendants are being matched, which callers maintain with
/// [`push_ancestor`](Self::push_ancestor) and
/// [`pop_ancestor`](Self::pop_ancestor). Selectors that need an ancestor
/// the filter can't hold, such as `.a .b` with no `.a` above, are
/// rejected without walking up the tree.
pub(crate) struct Matcher<'a> {
    document: &'a Document,
    caches: SelectorCaches,
    state: StateMatching,
    ancestors: BloomFilter,
}

impl<'a> Matcher<'a> {
    pub(crate) fn new(document: &'a Document, state: ElementState) -> Self {
        Self {
            document,
            caches: SelectorCaches::default(),
            state: StateMatching {
                state,
                tested: RefCell::default(),
            },
            ancestors: BloomFilter::new(),
        }
    }

    /// The selectors-crate quirks mode of the document.
    pub(crate) fn quirks_mode(&self) -> QuirksMode {
        match self.document.quirks_mode {
            prism_dom::QuirksMode::NoQuirks => QuirksMode::NoQuirks,
            prism_dom::QuirksMode::LimitedQuirks => QuirksMode::LimitedQuirks,
            prism_dom::QuirksMode::Quirks => QuirksMode::Quirks,
        }
    }

    /// Adds the element `id` to the ancestors, before matching its
    /// descendants.
    pub(crate) fn push_ancestor(&mut self, id: NodeId) {
        for hash in element_hashes(self.document, id) {
            self.ancestors.insert_hash(hash);
        }
    }

    /// Removes the element `id`, the last one pushed and not yet popped,
    /// from the ancestors.
    pub(crate) fn pop_ancestor(&mut self, id: NodeId) {
        for hash in element_hashes(self.document, id) {
            self.ancestors.remove_hash(hash);
        }
    }

    /// The elements selectors have checked `:hover` and `:active`
    /// against so far.
    pub(crate) fn into_state_tested(self) -> StateTested {
        self.state.tested.into_inner()
    }

    /// The highest specificity among the selectors in `list` that match the
    /// element `id`, or `None` if none do.
    ///
    /// `hashes` holds each selector's [`ancestor_hashes`], for the bloom
    /// filter, so every ancestor of `id` must have been pushed.
    pub(crate) fn matches(
        &mut self,
        list: &Selectors,
        hashes: &[AncestorHashes],
        id: NodeId,
    ) -> Option<u32> {
        let element = ElementRef::new(self.document, id, &self.state)?;
        let quirks = self.quirks_mode();
        let mut context = MatchingContext::new(
            MatchingMode::Normal,
            Some(&self.ancestors),
            &mut self.caches,
            quirks,
            NeedsSelectorFlags::No,
            MatchingForInvalidation::No,
        );
        list.slice()
            .iter()
            .enumerate()
            .filter(|&(i, selector)| {
                let hashes = Some(&hashes[i]);
                selectors::matching::matches_selector(selector, 0, hashes, element, &mut context)
            })
            .map(|(_, selector)| selector.specificity())
            .max()
    }
}

impl Matcher<'_> {
    /// Like [`matches`](Self::matches), for the pseudo-element `pseudo` of
    /// the element `id`: the highest specificity of the selectors in `list`
    /// that select it.
    pub(crate) fn matches_pseudo(
        &mut self,
        list: &Selectors,
        hashes: &[AncestorHashes],
        id: NodeId,
        pseudo: PseudoElement,
    ) -> Option<u32> {
        let element = ElementRef::new(self.document, id, &self.state)?;
        let quirks = self.quirks_mode();
        let mut context = MatchingContext::new(
            MatchingMode::ForStatelessPseudoElement,
            Some(&self.ancestors),
            &mut self.caches,
            quirks,
            NeedsSelectorFlags::No,
            MatchingForInvalidation::No,
        );
        list.slice()
            .iter()
            .enumerate()
            .filter(|(_, selector)| selector.pseudo_element() == Some(&pseudo))
            .filter(|&(i, selector)| {
                let hashes = Some(&hashes[i]);
                selectors::matching::matches_selector(selector, 0, hashes, element, &mut context)
            })
            .map(|(_, selector)| selector.specificity())
            .max()
    }
}

/// Whether any selector in `list` selects a pseudo-element.
pub(crate) fn has_pseudo_element(list: &Selectors) -> bool {
    list.slice()
        .iter()
        .any(|selector| selector.pseudo_element().is_some())
}

/// The ancestor hashes of each selector in `list`, in order, for
/// [`Matcher::matches`].
pub(crate) fn ancestor_hashes(list: &Selectors, quirks_mode: QuirksMode) -> Box<[AncestorHashes]> {
    list.slice()
        .iter()
        .map(|selector| AncestorHashes::new(selector, quirks_mode))
        .collect()
}

/// The bloom filter hashes of the element `id`: its local name, namespace,
/// id and classes. Nothing for other nodes.
fn element_hashes(document: &Document, id: NodeId) -> impl Iterator<Item = u32> + '_ {
    let element = document.node(id).as_element();
    element.into_iter().flat_map(|element| {
        [&*element.name.local, &*element.name.ns]
            .into_iter()
            .chain(element.id())
            .chain(element.classes())
            .map(bloom_hash)
    })
}
