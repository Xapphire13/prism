//! Collecting style sources, the cascade, inheritance and computing values.

use std::collections::{HashMap, HashSet};
use std::ops::Index;
use std::sync::{Arc, LazyLock};

use prism_dom::{Document, NodeData, NodeId};
use selectors::parser::AncestorHashes;

use crate::background::{BackgroundPosition, compute_image, compute_offset, compute_size};
use crate::custom::{
    CustomDeclaration, CustomProperties, UnparsedValue, compute_custom_properties, substitute,
};
use crate::effects::CornerRadius;
use crate::flex::FlexBasis;
use crate::media::{Media, MediaQueryList};
use crate::properties::{CssWideKeyword, LonghandId, SpecifiedValue, parse_property};
use crate::rule_index::RuleIndex;
use crate::selector::{
    ElementState, Matcher, PseudoElement, StateTested, ancestor_hashes, has_pseudo_element,
};
use crate::style::ComputedStyle;
use crate::stylesheet::{DeclarationBlock, StyleRule, Stylesheet, parse_declarations};
use crate::values::{
    Display, Length, LengthPercentage, LengthPercentageAuto, LineHeight, MEDIUM_BORDER_WIDTH,
    Overflow, SpecifiedFontSize, SpecifiedFontWeight, SpecifiedLength, SpecifiedLineHeight,
    SpecifiedVerticalAlign, VerticalAlign,
};
use prism_dom::Url;

static USER_AGENT: LazyLock<Stylesheet> =
    LazyLock::new(|| Stylesheet::parse(include_str!("user_agent.css")));

/// The built-in user-agent style sheet, which gives HTML elements their
/// default display, margins and fonts.
pub fn user_agent_stylesheet() -> &'static Stylesheet {
    &USER_AGENT
}

/// The computed style of every element in a document.
#[derive(Debug, Default)]
pub struct Styles {
    styles: Vec<ComputedStyle>,
    /// Elements and text nodes to indexes in `styles`; a text node shares its
    /// parent element's entry.
    nodes: HashMap<NodeId, usize>,
    /// The elements selectors checked `:hover` and `:active` against.
    tested: StateTested,
    /// The media queries of the rules, each with whether it matched.
    media_queries: Vec<(Arc<MediaQueryList>, bool)>,
    /// Elements' `::before` and `::after` pseudo-elements that generate a
    /// box, to indexes in `styles`.
    pseudos: HashMap<(NodeId, PseudoElement), usize>,
}

impl Styles {
    /// The style of `id`'s `pseudo` pseudo-element, if it generates a box:
    /// some rule gives it `content` other than `none`.
    pub fn pseudo(&self, id: NodeId, pseudo: PseudoElement) -> Option<&ComputedStyle> {
        self.pseudos
            .get(&(id, pseudo))
            .map(|&index| &self.styles[index])
    }
}

impl Styles {
    /// The style of an element, or of a text node's parent element. `None`
    /// for other nodes, and for text directly under the document.
    pub fn get(&self, id: NodeId) -> Option<&ComputedStyle> {
        self.nodes.get(&id).map(|&index| &self.styles[index])
    }

    /// Whether any selector got as far as checking `:hover` or `:active`
    /// while these styles were computed. If none did, a different
    /// [`ElementState`] gives the same styles, so there's no need to
    /// restyle when it changes.
    pub fn depends_on_element_state(&self) -> bool {
        !self.tested.hover.is_empty() || !self.tested.active.is_empty()
    }

    /// Whether these styles, computed for the element state `from`, are
    /// also the styles for `to`, so changing between them needs no
    /// restyle.
    ///
    /// They are when no element selectors checked `:hover` against starts
    /// or stops being hovered, and likewise for `:active`: matching then
    /// gets the same answers, so it gives the same results. Moving the
    /// pointer across plain text on a page whose only `:hover` rules are
    /// for links, say, changes nothing.
    pub fn hold_for_state(
        &self,
        document: &Document,
        from: ElementState,
        to: ElementState,
    ) -> bool {
        let unchanged = |tested: &HashSet<NodeId>, from: Option<NodeId>, to: Option<NodeId>| {
            from == to || {
                let from = inclusive_ancestors(document, from);
                let to = inclusive_ancestors(document, to);
                from.symmetric_difference(&to)
                    .all(|id| !tested.contains(id))
            }
        };
        unchanged(&self.tested.hover, from.hovered, to.hovered)
            && unchanged(&self.tested.active, from.active, to.active)
    }
}

impl Styles {
    /// Whether these styles are also the styles for `media`: every media
    /// query matches it as it matched the media they were computed for, so
    /// a resize or appearance change between them needs no restyle.
    pub fn hold_for_media(&self, media: &Media) -> bool {
        self.media_queries
            .iter()
            .all(|(queries, matched)| queries.matches(media) == *matched)
    }
}

/// `node` and its ancestors; none for `None`.
fn inclusive_ancestors(document: &Document, node: Option<NodeId>) -> HashSet<NodeId> {
    std::iter::successors(node, |&id| document.node(id).parent()).collect()
}

impl Index<NodeId> for Styles {
    type Output = ComputedStyle;

    /// Like [`Styles::get`], but panics for nodes without a style.
    fn index(&self, id: NodeId) -> &ComputedStyle {
        self.get(id)
            .unwrap_or_else(|| panic!("{id:?} has no computed style"))
    }
}

/// Where a declaration came from, in increasing precedence for normal
/// declarations.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Origin {
    UserAgent,
    Author,
}

/// Orders declarations by precedence: origin and importance, then
/// specificity. Equal keys keep source order, since sorting is stable.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Precedence {
    rank: u8,
    specificity: u32,
}

impl Precedence {
    fn new(origin: Origin, important: bool, specificity: u32) -> Self {
        // Important declarations reverse the order of origins.
        let rank = match (important, origin) {
            (false, Origin::UserAgent) => 0,
            (false, Origin::Author) => 1,
            (true, Origin::Author) => 2,
            (true, Origin::UserAgent) => 3,
        };
        Self { rank, specificity }
    }
}

/// Longhands and their values, as one declaration expands to.
type Longhands = Vec<(LonghandId, SpecifiedValue)>;

static UNSET: SpecifiedValue = SpecifiedValue::CssWide(CssWideKeyword::Unset);

/// A `style` attribute beats every selector of the same origin and
/// importance.
const INLINE_SPECIFICITY: u32 = u32::MAX;

/// A document's author style sheets, parsed, in cascade order: its
/// `<style>` elements and `<link rel=stylesheet>`s in document order, each
/// after the sheets it `@import`s. Linked and imported sheets are only
/// included once loaded; [`missing`](Self::missing) lists those that
/// weren't.
///
/// Collect them once per document and its loaded sheets, then compute
/// styles with [`compute_styles_with`] as often as needed.
#[derive(Clone, Debug, Default)]
pub struct AuthorSheets {
    /// Each sheet, with the media lists that must all match for it to
    /// apply: a `media` attribute's, and those of the `@import`s it came
    /// through.
    sheets: Vec<(Arc<Stylesheet>, MediaLists)>,
    missing: Vec<Url>,
}

/// Media query lists that must all match.
type MediaLists = Arc<[Arc<MediaQueryList>]>;

/// How deeply sheets may import each other.
const MAX_IMPORT_DEPTH: usize = 16;

impl AuthorSheets {
    /// The author sheets of `document`, with `linked` giving the linked
    /// and imported sheets that have loaded, by URL.
    pub fn collect(document: &Document, linked: &dyn Fn(&Url) -> Option<Arc<Stylesheet>>) -> Self {
        let mut sheets = Self::default();
        let base = document.base_url();
        for id in document.descendants(NodeId::DOCUMENT) {
            let Some(element) = document.node(id).as_element() else {
                continue;
            };
            let media = media_attribute(element.attr("media"));
            if is_css_style_element(document, id) {
                let sheet = Arc::new(Stylesheet::parse_at(
                    &document.text_content(id),
                    base.as_ref(),
                ));
                sheets.add(sheet, media, linked, &mut Vec::new());
            } else if let Some(url) = stylesheet_link(document, element) {
                match linked(&url) {
                    Some(sheet) => sheets.add(sheet, media, linked, &mut vec![url]),
                    None => sheets.missing.push(url),
                }
            }
        }
        sheets
    }

    /// Adds `sheet`, after the sheets it imports. `chain` is the URLs of
    /// the sheets it was reached through, to stop import cycles.
    fn add(
        &mut self,
        sheet: Arc<Stylesheet>,
        media: MediaLists,
        linked: &dyn Fn(&Url) -> Option<Arc<Stylesheet>>,
        chain: &mut Vec<Url>,
    ) {
        if chain.len() <= MAX_IMPORT_DEPTH {
            for import in sheet.imports() {
                if chain.contains(&import.url) {
                    continue;
                }
                match linked(&import.url) {
                    Some(imported) => {
                        let media = media.iter().chain(import.media.iter()).cloned().collect();
                        chain.push(import.url.clone());
                        self.add(imported, media, linked, chain);
                        chain.pop();
                    }
                    None => {
                        if !self.missing.contains(&import.url) {
                            self.missing.push(import.url.clone());
                        }
                    }
                }
            }
        }
        self.sheets.push((sheet, media));
    }

    /// The linked and imported sheets wanted but not given, in the order
    /// they were found.
    pub fn missing(&self) -> &[Url] {
        &self.missing
    }

    /// How many sheets there are, imported ones included.
    pub fn len(&self) -> usize {
        self.sheets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sheets.is_empty()
    }
}

/// The media list in an element's `media` attribute, as the media lists a
/// sheet must match: none if there's no attribute.
fn media_attribute(media: Option<&str>) -> MediaLists {
    match media.map(str::trim).filter(|media| !media.is_empty()) {
        Some(media) => {
            let queries = MediaQueryList::parse(&mut cssparser::Parser::new(media));
            Arc::new([Arc::new(queries)])
        }
        None => Arc::new([]),
    }
}

/// The URL of the style sheet `element` links to, if it's a `<link>`
/// whose `rel` includes `stylesheet` (and not `alternate`), whose `type`,
/// if any, is CSS, and whose `href` resolves.
fn stylesheet_link(document: &Document, element: &prism_dom::Element) -> Option<Url> {
    if !element.is_html("link") {
        return None;
    }
    let rel = element.attr("rel")?;
    let has = |word: &str| {
        rel.split_ascii_whitespace()
            .any(|token| token.eq_ignore_ascii_case(word))
    };
    if !has("stylesheet") || has("alternate") {
        return None;
    }
    if element.attr("type").is_some_and(|kind| {
        !kind.trim().is_empty() && !kind.trim().eq_ignore_ascii_case("text/css")
    }) {
        return None;
    }
    let href = element.attr("href")?.trim();
    if href.is_empty() {
        return None;
    }
    document.resolve(href)
}

/// Computes the style of every element in `document`, from the user-agent
/// style sheet, its `<style>` elements and its `style` attributes, with
/// nothing hovered or pressed. `<link>`ed style sheets aren't loaded.
pub fn compute_styles(document: &Document) -> Styles {
    compute_styles_with_state(document, ElementState::default())
}

/// Like [`compute_styles`], with `state` saying which elements match
/// `:hover` and `:active`.
pub fn compute_styles_with_state(document: &Document, state: ElementState) -> Styles {
    compute_styles_for(document, &Media::default(), state)
}

/// Computes styles for a page shown on `media`, with `state` saying which
/// elements match `:hover` and `:active`.
///
/// Everything is recomputed, so a page restyled on every hover change
/// costs a full cascade each time; [`Styles::hold_for_state`] and
/// [`Styles::hold_for_media`] say when that can be skipped.
pub fn compute_styles_for(document: &Document, media: &Media, state: ElementState) -> Styles {
    let sheets = AuthorSheets::collect(document, &|_| None);
    compute_styles_with(document, &sheets, media, state)
}

/// Computes styles for a page shown on `media` from its author `sheets`,
/// with `state` saying which elements match `:hover` and `:active`.
pub fn compute_styles_with(
    document: &Document,
    sheets: &AuthorSheets,
    media: &Media,
    state: ElementState,
) -> Styles {
    // Each distinct list of media queries, with whether it matches.
    let mut media_queries: Vec<(Arc<MediaQueryList>, bool)> = Vec::new();
    let mut applies = |lists: &[Arc<MediaQueryList>]| {
        lists.iter().all(|queries| {
            match media_queries
                .iter()
                .find(|(seen, _)| Arc::ptr_eq(seen, queries))
            {
                Some(&(_, matched)) => matched,
                None => {
                    let matched = queries.matches(media);
                    media_queries.push((queries.clone(), matched));
                    matched
                }
            }
        })
    };
    // Every rule that applies, in cascade order, with its origin.
    let no_media: &[Arc<MediaQueryList>] = &[];
    let mut rules: Vec<(Origin, &StyleRule)> = Vec::new();
    let all_sheets = std::iter::once((Origin::UserAgent, &*USER_AGENT, no_media)).chain(
        sheets
            .sheets
            .iter()
            .map(|(sheet, media)| (Origin::Author, &**sheet, &**media)),
    );
    for (origin, sheet, media) in all_sheets {
        if applies(media) {
            for rule in &sheet.rules {
                if applies(&rule.media) {
                    rules.push((origin, rule));
                }
            }
        }
    }
    let index = RuleIndex::new(rules.iter().map(|&(_, rule)| rule));
    let mut candidates = Vec::new();

    let mut matcher = Matcher::new(document, state);
    let quirks_mode = matcher.quirks_mode();
    let hashes: Vec<_> = rules
        .iter()
        .map(|(_, rule)| ancestor_hashes(&rule.selectors, quirks_mode))
        .collect();
    // Which rules might select a pseudo-element.
    let selects_pseudo: Vec<bool> = rules
        .iter()
        .map(|(_, rule)| has_pseudo_element(&rule.selectors))
        .collect();
    // The elements around the one being styled, outermost first, which
    // the matcher's ancestor filter holds.
    let mut ancestors: Vec<NodeId> = Vec::new();
    let mut styles = Styles::default();
    let mut root_font_size = ComputedStyle::initial().font_size;
    let base_url = document.base_url();

    // Tree order visits parents before their children.
    for id in document.descendants(NodeId::DOCUMENT) {
        let node = document.node(id);
        let parent_index = node
            .parent()
            .and_then(|parent| styles.nodes.get(&parent).copied());
        match &node.data {
            NodeData::Element(element) => {
                // Leave the subtrees finished since the last element.
                while let Some(&last) = ancestors.last()
                    && Some(last) != node.parent()
                {
                    matcher.pop_ancestor(last);
                    ancestors.pop();
                }
                let inline = element.attr("style").map(parse_declarations);
                let hints = presentational_hints(element);
                index.candidates(
                    element.id(),
                    element.classes(),
                    &element.name.local,
                    &mut candidates,
                );
                let pseudo_candidates = candidates
                    .iter()
                    .any(|&number| selects_pseudo[number as usize]);
                let candidates: Vec<_> = candidates
                    .iter()
                    .map(|&number| {
                        let (origin, rule) = rules[number as usize];
                        (origin, rule, &*hashes[number as usize])
                    })
                    .collect();
                let cascaded = cascade(
                    &mut matcher,
                    candidates.iter().copied(),
                    id,
                    None,
                    hints.as_ref(),
                    inline.as_ref(),
                );
                let parent = parent_index.map_or(ComputedStyle::initial(), |i| &styles.styles[i]);
                let is_root = node.parent() == Some(NodeId::DOCUMENT);
                let style = compute(
                    &cascaded,
                    parent,
                    root_font_size,
                    is_root,
                    base_url.as_ref(),
                );
                if is_root {
                    root_font_size = style.font_size;
                }
                let index = styles.styles.len();
                styles.nodes.insert(id, index);
                styles.styles.push(style);
                // Pseudo-elements, if a rule might select one.
                if pseudo_candidates {
                    for pseudo in [PseudoElement::Before, PseudoElement::After] {
                        let cascaded = cascade(
                            &mut matcher,
                            candidates.iter().copied(),
                            id,
                            Some(pseudo),
                            None,
                            None,
                        );
                        // Without `content`, a pseudo-element generates
                        // nothing, so its style isn't needed.
                        let content = cascaded.winners[LonghandId::Content.index()];
                        if content
                            .is_none_or(|value| matches!(value, SpecifiedValue::Content(None)))
                        {
                            continue;
                        }
                        let style = compute(
                            &cascaded,
                            &styles.styles[index],
                            root_font_size,
                            false,
                            base_url.as_ref(),
                        );
                        if style.content.is_some() && style.display != Display::None {
                            styles.pseudos.insert((id, pseudo), styles.styles.len());
                            styles.styles.push(style);
                        }
                    }
                }
                matcher.push_ancestor(id);
                ancestors.push(id);
            }
            NodeData::Text(_) => {
                if let Some(index) = parent_index {
                    styles.nodes.insert(id, index);
                }
            }
            _ => {}
        }
    }
    styles.tested = matcher.into_state_tested();
    styles.media_queries = media_queries;
    styles
}

/// The CSS that an element's presentational attributes stand for, such as
/// an image's `width` and `height` attributes.
fn presentational_hints(element: &prism_dom::Element) -> Option<DeclarationBlock> {
    const SIZED: [&str; 7] = ["img", "video", "canvas", "iframe", "embed", "object", "svg"];
    if !SIZED.iter().any(|name| element.is_html(name)) {
        return None;
    }
    let mut css = String::new();
    for attribute in ["width", "height"] {
        if let Some(value) = element.attr(attribute).and_then(dimension_value) {
            css.push_str(&format!("{attribute}: {value};"));
        }
    }
    (!css.is_empty()).then(|| parse_declarations(&css))
}

/// An attribute's dimension value as CSS, by HTML's rules for parsing
/// dimension values: leading digits, maybe a fraction, and `%` for a
/// percentage; anything after is ignored, and zero or no digits is no
/// value.
fn dimension_value(value: &str) -> Option<String> {
    let value = value.trim_start_matches([' ', '\t', '\n', '\r', '\x0c']);
    let digits = value.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let mut end = digits;
    let rest = &value[digits..];
    if let Some(fraction) = rest.strip_prefix('.') {
        let more = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if more > 0 {
            end += 1 + more;
        }
    }
    let number: f32 = value[..end].parse().ok()?;
    let unit = if value[end..].starts_with('%') {
        "%"
    } else {
        "px"
    };
    Some(format!("{number}{unit}"))
}

/// Whether `id` is a `<style>` element holding CSS.
fn is_css_style_element(document: &Document, id: NodeId) -> bool {
    document.node(id).as_element().is_some_and(|element| {
        element.is_html("style")
            && element
                .attr("type")
                .is_none_or(|kind| kind.is_empty() || kind.eq_ignore_ascii_case("text/css"))
    })
}

/// The winning declaration for each longhand, indexed by
/// [`LonghandId::index`].
type Winners<'a> = [Option<&'a SpecifiedValue>; LonghandId::COUNT];

/// What the cascade found for one element.
struct Cascaded<'a> {
    winners: Winners<'a>,
    /// Its custom property declarations, in increasing precedence.
    custom: Vec<&'a CustomDeclaration>,
}

/// Finds the declaration that wins for each longhand on the element `id`,
/// from `rules`, the ones that might match it, in cascade order.
fn cascade<'a>(
    matcher: &mut Matcher,
    rules: impl Iterator<Item = (Origin, &'a StyleRule, &'a [AncestorHashes])>,
    id: NodeId,
    pseudo: Option<PseudoElement>,
    hints: Option<&'a DeclarationBlock>,
    inline: Option<&'a DeclarationBlock>,
) -> Cascaded<'a> {
    // Each matching block with its origin and specificity, then the `style`
    // attribute's.
    let mut matched: Vec<(Origin, u32, &DeclarationBlock)> = Vec::new();
    // Presentational hints come before every author rule, with no
    // specificity, so any author rule beats them.
    matched.extend(hints.map(|hints| (Origin::Author, 0, hints)));
    for (origin, rule, hashes) in rules {
        let specificity = match pseudo {
            None => matcher.matches(&rule.selectors, hashes, id),
            Some(pseudo) => matcher.matches_pseudo(&rule.selectors, hashes, id, pseudo),
        };
        if let Some(specificity) = specificity {
            matched.push((origin, specificity, &rule.declarations));
        }
    }
    matched.extend(inline.map(|inline| (Origin::Author, INLINE_SPECIFICITY, inline)));
    let mut longhands = Vec::new();
    let mut custom = Vec::new();
    for &(origin, specificity, block) in &matched {
        let precedence = |important| Precedence::new(origin, important, specificity);
        longhands.extend(
            block
                .longhands
                .iter()
                .map(|declaration| (precedence(declaration.important), declaration)),
        );
        custom.extend(
            block
                .custom
                .iter()
                .map(|declaration| (precedence(declaration.important), declaration)),
        );
    }
    longhands.sort_by_key(|&(precedence, _)| precedence);
    custom.sort_by_key(|&(precedence, _)| precedence);

    let mut winners: Winners<'a> = [None; LonghandId::COUNT];
    for (_, declaration) in longhands {
        winners[declaration.id.index()] = Some(&declaration.value);
    }
    Cascaded {
        winners,
        custom: custom
            .into_iter()
            .map(|(_, declaration)| declaration)
            .collect(),
    }
}

/// Parses `unparsed` once its `var()`s are substituted from `custom`: the
/// longhands it gives, or `None` if it's invalid at computed-value time.
fn parse_unparsed(unparsed: &UnparsedValue, custom: &CustomProperties) -> Option<Longhands> {
    let css = substitute(&unparsed.css, &mut |name| custom.get(name).map(Arc::from))?;
    let mut input = cssparser::Parser::new(&css);
    parse_property(&unparsed.property, &mut input).ok()
}

/// Computes an element's style from its winning declarations and its
/// parent's style.
fn compute(
    cascaded: &Cascaded,
    parent: &ComputedStyle,
    root_font_size: f32,
    is_root: bool,
    base_url: Option<&Url>,
) -> ComputedStyle {
    let mut style = parent.clone();
    style.custom_properties =
        compute_custom_properties(&parent.custom_properties, &cascaded.custom);
    // Values with `var()`, parsed: one parse per declaration, shared by its
    // longhands.
    let mut parsed: Vec<(*const UnparsedValue, Option<Longhands>)> = Vec::new();
    let context = Context {
        parent,
        base_url,
        // While computing the root itself, rem refers to the initial size.
        root_font_size: if is_root {
            ComputedStyle::initial().font_size
        } else {
            root_font_size
        },
    };
    for id in LonghandId::COMPUTE_ORDER {
        let mut winner = cascaded.winners[id.index()];
        if let Some(SpecifiedValue::Unparsed(unparsed)) = winner {
            let key = Arc::as_ptr(unparsed);
            let index = match parsed.iter().position(|(k, _)| *k == key) {
                Some(index) => index,
                None => {
                    parsed.push((key, parse_unparsed(unparsed, &style.custom_properties)));
                    parsed.len() - 1
                }
            };
            winner = parsed[index]
                .1
                .as_ref()
                .and_then(|longhands| {
                    longhands
                        .iter()
                        .find(|(longhand, _)| *longhand == id)
                        .map(|(_, value)| value)
                })
                // Invalid at computed-value time: as if `unset`.
                .or(Some(&UNSET));
        }
        match winner {
            Some(SpecifiedValue::CssWide(CssWideKeyword::Inherit)) => {
                copy_property(&mut style, parent, id);
            }
            Some(SpecifiedValue::CssWide(CssWideKeyword::Initial)) => set_initial(&mut style, id),
            Some(SpecifiedValue::CssWide(CssWideKeyword::Unset)) | None => {
                if id.inherited() {
                    copy_property(&mut style, parent, id);
                } else {
                    set_initial(&mut style, id);
                }
            }
            Some(value) => context.apply(&mut style, id, value),
        }
    }
    // A box can't scroll on one axis only: if either axis is hidden,
    // scroll or auto, visible on the other becomes auto, and clip hidden.
    let scrolls = |o: Overflow| !matches!(o, Overflow::Visible | Overflow::Clip);
    if scrolls(style.overflow_x) != scrolls(style.overflow_y) {
        for overflow in [&mut style.overflow_x, &mut style.overflow_y] {
            *overflow = match *overflow {
                Overflow::Visible => Overflow::Auto,
                Overflow::Clip => Overflow::Hidden,
                other => other,
            };
        }
    }
    // Absolutely positioned boxes don't float, and they and floats are
    // blocks.
    if style.position.is_out_of_flow() {
        style.float = crate::values::Float::None;
    }
    // Absolutely positioned boxes, floats and flex items are blocks.
    let flex_item = parent.is_flex_container() && !is_root;
    if flex_item {
        style.float = crate::values::Float::None;
    }
    if style.position.is_out_of_flow() || style.float != crate::values::Float::None || flex_item {
        style.display = match style.display {
            Display::Inline | Display::InlineBlock => Display::Block,
            Display::InlineFlex => Display::Flex,
            other => other,
        };
    }
    // A border with no style takes no space.
    for side in crate::Side::ALL {
        let border = style.border.get_mut(side);
        if border.style.is_none() {
            border.width = 0.0;
        }
    }
    style
}

struct Context<'a> {
    parent: &'a ComputedStyle,
    root_font_size: f32,
    /// What URLs in the document's style sheets are relative to.
    base_url: Option<&'a Url>,
}

impl Context<'_> {
    fn length(&self, style: &ComputedStyle, length: Length) -> f32 {
        length.to_px(style.font_size, self.root_font_size)
    }

    /// Computes `value` for `id` into `style`. Font size and color are
    /// already computed, so em and `currentcolor` resolve against them.
    fn apply(&self, style: &mut ComputedStyle, id: LonghandId, value: &SpecifiedValue) {
        use LonghandId as L;
        match (id, value) {
            (L::Display, SpecifiedValue::Display(display)) => style.display = *display,
            (L::Color, SpecifiedValue::Color(color)) => {
                // `color: currentcolor` means the inherited color.
                style.color = color.resolve(self.parent.color);
            }
            (L::BackgroundColor, SpecifiedValue::Color(color)) => {
                style.background_color = color.resolve(style.color);
            }
            (L::BorderColor(side), SpecifiedValue::Color(color)) => {
                style.border.get_mut(side).color = color.resolve(style.color);
            }
            (L::BorderStyle(side), SpecifiedValue::BorderStyle(border_style)) => {
                style.border.get_mut(side).style = *border_style;
            }
            (L::BorderWidth(side), SpecifiedValue::BorderWidth(width)) => {
                style.border.get_mut(side).width = self.length(style, *width).max(0.0);
            }
            (L::Margin(side), SpecifiedValue::Length(length)) => {
                *style.margin.get_mut(side) = self.length_percentage_auto(style, *length);
            }
            (L::Padding(side), SpecifiedValue::Length(length)) => {
                *style.padding.get_mut(side) = self.length_percentage(style, *length);
            }
            (L::Width, SpecifiedValue::Length(length)) => {
                style.width = self.length_percentage_auto(style, *length);
            }
            (L::Height, SpecifiedValue::Length(length)) => {
                style.height = self.length_percentage_auto(style, *length);
            }
            (L::FontSize, SpecifiedValue::FontSize(size)) => {
                let parent = self.parent.font_size;
                style.font_size = match *size {
                    // Em in font-size is relative to the parent's size.
                    SpecifiedFontSize::Length(length) => length.to_px(parent, self.root_font_size),
                    SpecifiedFontSize::Percent(fraction) => fraction * parent,
                    SpecifiedFontSize::Keyword(px) => px,
                    SpecifiedFontSize::Larger => parent * 1.2,
                    SpecifiedFontSize::Smaller => parent / 1.2,
                }
                .max(0.0);
            }
            (L::FontWeight, SpecifiedValue::FontWeight(weight)) => {
                style.font_weight = match *weight {
                    SpecifiedFontWeight::Absolute(weight) => weight,
                    SpecifiedFontWeight::Bolder => self.parent.font_weight.bolder(),
                    SpecifiedFontWeight::Lighter => self.parent.font_weight.lighter(),
                };
            }
            (L::FontStyle, SpecifiedValue::FontStyle(font_style)) => style.font_style = *font_style,
            (L::FontFamily, SpecifiedValue::FontFamily(family)) => {
                style.font_family = family.clone();
            }
            (L::LineHeight, SpecifiedValue::LineHeight(line_height)) => {
                style.line_height = match *line_height {
                    SpecifiedLineHeight::Normal => LineHeight::Normal,
                    SpecifiedLineHeight::Number(factor) => LineHeight::Number(factor),
                    SpecifiedLineHeight::Length(length) => {
                        LineHeight::Px(self.length(style, length))
                    }
                    SpecifiedLineHeight::Percent(fraction) => {
                        LineHeight::Px(fraction * style.font_size)
                    }
                };
            }
            (L::TextAlign, SpecifiedValue::TextAlign(align)) => style.text_align = *align,
            (L::WhiteSpace, SpecifiedValue::WhiteSpace(white_space)) => {
                style.white_space = *white_space;
            }
            (L::ListStyleType, SpecifiedValue::ListStyleType(kind)) => {
                style.list_style_type = *kind;
            }
            (L::TextDecorationLine, SpecifiedValue::TextDecorationLine(line)) => {
                style.text_decoration_line = *line;
            }
            (L::TextDecorationStyle, SpecifiedValue::TextDecorationStyle(kind)) => {
                style.text_decoration_style = *kind;
            }
            (L::TextDecorationColor, SpecifiedValue::Color(color)) => {
                style.text_decoration_color = color.resolve(style.color);
            }
            (L::Cursor, SpecifiedValue::Cursor(cursor)) => style.cursor = *cursor,
            (L::Position, SpecifiedValue::Position(position)) => style.position = *position,
            (L::Inset(side), SpecifiedValue::Length(length)) => {
                *style.inset.get_mut(side) = self.length_percentage_auto(style, *length);
            }
            (L::ZIndex, SpecifiedValue::ZIndex(z)) => style.z_index = *z,
            (L::Visibility, SpecifiedValue::Visibility(v)) => style.visibility = *v,
            (L::OverflowX, SpecifiedValue::Overflow(o)) => style.overflow_x = *o,
            (L::OverflowY, SpecifiedValue::Overflow(o)) => style.overflow_y = *o,
            (L::Opacity, SpecifiedValue::Opacity(o)) => style.opacity = *o,
            (L::VerticalAlign, SpecifiedValue::VerticalAlign(align)) => {
                style.vertical_align = match *align {
                    SpecifiedVerticalAlign::Keyword(keyword) => keyword,
                    SpecifiedVerticalAlign::Length(length) => {
                        VerticalAlign::Length(self.length(style, length))
                    }
                    // Of the line height; `normal` counts as 1.2.
                    SpecifiedVerticalAlign::Percent(fraction) => VerticalAlign::Length(
                        fraction
                            * style
                                .line_height
                                .resolve(style.font_size)
                                .unwrap_or(style.font_size * 1.2),
                    ),
                };
            }
            (L::TextIndent, SpecifiedValue::Length(length)) => {
                style.text_indent = match self.length_percentage_auto(style, *length) {
                    LengthPercentageAuto::Px(px) => LengthPercentage::Px(px),
                    LengthPercentageAuto::Percent(f) => LengthPercentage::Percent(f),
                    LengthPercentageAuto::Calc { px, percent } => {
                        LengthPercentage::Calc { px, percent }
                    }
                    LengthPercentageAuto::Auto => LengthPercentage::Px(0.0),
                };
            }
            (L::WordSpacing, SpecifiedValue::Spacing(length)) => {
                style.word_spacing = self.length(style, *length);
            }
            (L::LetterSpacing, SpecifiedValue::Spacing(length)) => {
                style.letter_spacing = self.length(style, *length);
            }
            (L::BoxSizing, SpecifiedValue::BoxSizing(sizing)) => style.box_sizing = *sizing,
            (L::BackgroundImage, SpecifiedValue::BackgroundImages(images)) => {
                let length = |l: Length| self.length(style, l);
                style.background_image = images
                    .iter()
                    .map(|image| compute_image(image, self.base_url, style.color, &length))
                    .collect();
            }
            (L::BackgroundPosition, SpecifiedValue::BackgroundPositions(positions)) => {
                let length = |l: Length| self.length(style, l);
                style.background_position = positions
                    .iter()
                    .map(|p| BackgroundPosition {
                        x: compute_offset(p.x, &length),
                        y: compute_offset(p.y, &length),
                    })
                    .collect();
            }
            (L::BackgroundSize, SpecifiedValue::BackgroundSizes(sizes)) => {
                let length = |l: Length| self.length(style, l);
                style.background_size = sizes.iter().map(|s| compute_size(*s, &length)).collect();
            }
            (L::BackgroundRepeat, SpecifiedValue::BackgroundRepeats(repeats)) => {
                style.background_repeat = repeats.clone();
            }
            (L::Appearance, SpecifiedValue::Appearance(appearance)) => {
                style.appearance = *appearance;
            }
            (L::Float, SpecifiedValue::Float(float)) => style.float = *float,
            (L::Clear, SpecifiedValue::Clear(clear)) => style.clear = *clear,
            (L::Content, SpecifiedValue::Content(content)) => style.content = content.clone(),
            (L::ColumnWidth, SpecifiedValue::Length(length)) => {
                style.column_width = self.length_percentage_auto(style, *length);
            }
            (L::ColumnCount, SpecifiedValue::ColumnCount(count)) => style.column_count = *count,
            (L::Filter, SpecifiedValue::Filter(filter)) => style.filter = filter.clone(),
            (L::FlexDirection, SpecifiedValue::FlexDirection(v)) => style.flex_direction = *v,
            (L::FlexWrap, SpecifiedValue::FlexWrap(v)) => style.flex_wrap = *v,
            (L::JustifyContent, SpecifiedValue::Align(v)) => style.justify_content = *v,
            (L::AlignItems, SpecifiedValue::Align(v)) => style.align_items = *v,
            (L::AlignSelf, SpecifiedValue::Align(v)) => style.align_self = *v,
            (L::AlignContent, SpecifiedValue::Align(v)) => style.align_content = *v,
            (L::FlexGrow, SpecifiedValue::FlexFactor(v)) => style.flex_grow = *v,
            (L::FlexShrink, SpecifiedValue::FlexFactor(v)) => style.flex_shrink = *v,
            (L::FlexBasis, SpecifiedValue::FlexBasis(basis)) => {
                style.flex_basis = match basis {
                    None => FlexBasis::Content,
                    Some(length) => FlexBasis::Size(self.length_percentage_auto(style, *length)),
                };
            }
            (L::Order, SpecifiedValue::Order(v)) => style.order = *v,
            (L::TextOverflow, SpecifiedValue::TextOverflow(v)) => style.text_overflow = *v,
            (L::RowGap, SpecifiedValue::Length(length)) => {
                style.row_gap = self.length_percentage_auto(style, *length);
            }
            (L::BoxShadow, SpecifiedValue::BoxShadow(shadows)) => {
                style.box_shadow = shadows
                    .iter()
                    .map(|shadow| shadow.compute(style.color, |length| self.length(style, length)))
                    .collect();
            }
            (L::BorderRadius(corner), SpecifiedValue::Radius((x, y))) => {
                style.border_radius[corner as usize] = CornerRadius {
                    x: self.length_percentage(style, *x),
                    y: self.length_percentage(style, *y),
                };
            }
            (L::ColumnGap, SpecifiedValue::Length(length)) => {
                style.column_gap = self.length_percentage_auto(style, *length);
            }
            (L::MinWidth, SpecifiedValue::Length(length)) => {
                style.min_width = self.length_percentage_auto(style, *length);
            }
            (L::MaxWidth, SpecifiedValue::Length(length)) => {
                style.max_width = self.length_percentage_auto(style, *length);
            }
            (L::MinHeight, SpecifiedValue::Length(length)) => {
                style.min_height = self.length_percentage_auto(style, *length);
            }
            (L::MaxHeight, SpecifiedValue::Length(length)) => {
                style.max_height = self.length_percentage_auto(style, *length);
            }
            (id, value) => unreachable!("{value:?} isn't a value of {id:?}"),
        }
    }

    /// A length or percentage, with `auto` (which the property doesn't
    /// take) as zero.
    fn length_percentage(
        &self,
        style: &ComputedStyle,
        length: SpecifiedLength,
    ) -> LengthPercentage {
        match self.length_percentage_auto(style, length) {
            LengthPercentageAuto::Px(px) => LengthPercentage::Px(px),
            LengthPercentageAuto::Percent(fraction) => LengthPercentage::Percent(fraction),
            LengthPercentageAuto::Calc { px, percent } => LengthPercentage::Calc { px, percent },
            LengthPercentageAuto::Auto => LengthPercentage::Px(0.0),
        }
    }

    fn length_percentage_auto(
        &self,
        style: &ComputedStyle,
        length: SpecifiedLength,
    ) -> LengthPercentageAuto {
        match length {
            SpecifiedLength::Length(length) => LengthPercentageAuto::Px(self.length(style, length)),
            SpecifiedLength::Percent(fraction) => LengthPercentageAuto::Percent(fraction),
            SpecifiedLength::Calc(length, percent) => LengthPercentageAuto::Calc {
                px: self.length(style, length),
                percent,
            },
            SpecifiedLength::Auto => LengthPercentageAuto::Auto,
        }
    }
}

/// Sets `id` on `style` to its initial value.
fn set_initial(style: &mut ComputedStyle, id: LonghandId) {
    match id {
        // The initial style stores 0, since its border style is none, but the
        // initial value proper is medium, which shows once a style is set.
        LonghandId::BorderWidth(side) => style.border.get_mut(side).width = MEDIUM_BORDER_WIDTH,
        // The initial border color is currentcolor.
        LonghandId::BorderColor(side) => style.border.get_mut(side).color = style.color,
        LonghandId::TextDecorationColor => style.text_decoration_color = style.color,
        _ => copy_property(style, ComputedStyle::initial(), id),
    }
}

/// Copies the value of `id` from `source` to `style`.
pub(crate) fn copy_property(style: &mut ComputedStyle, source: &ComputedStyle, id: LonghandId) {
    use LonghandId as L;
    match id {
        L::Display => style.display = source.display,
        L::Color => style.color = source.color,
        L::BackgroundColor => style.background_color = source.background_color,
        L::Margin(side) => *style.margin.get_mut(side) = *source.margin.get(side),
        L::Padding(side) => *style.padding.get_mut(side) = *source.padding.get(side),
        L::BorderWidth(side) => style.border.get_mut(side).width = source.border.get(side).width,
        L::BorderStyle(side) => style.border.get_mut(side).style = source.border.get(side).style,
        L::BorderColor(side) => style.border.get_mut(side).color = source.border.get(side).color,
        L::Width => style.width = source.width,
        L::Height => style.height = source.height,
        L::FontSize => style.font_size = source.font_size,
        L::FontWeight => style.font_weight = source.font_weight,
        L::FontStyle => style.font_style = source.font_style,
        L::FontFamily => style.font_family = source.font_family.clone(),
        L::LineHeight => style.line_height = source.line_height,
        L::TextAlign => style.text_align = source.text_align,
        L::WhiteSpace => style.white_space = source.white_space,
        L::ListStyleType => style.list_style_type = source.list_style_type,
        L::TextDecorationLine => style.text_decoration_line = source.text_decoration_line,
        L::TextDecorationStyle => style.text_decoration_style = source.text_decoration_style,
        L::TextDecorationColor => style.text_decoration_color = source.text_decoration_color,
        L::Cursor => style.cursor = source.cursor,
        L::Position => style.position = source.position,
        L::Inset(side) => *style.inset.get_mut(side) = *source.inset.get(side),
        L::ZIndex => style.z_index = source.z_index,
        L::Visibility => style.visibility = source.visibility,
        L::OverflowX => style.overflow_x = source.overflow_x,
        L::OverflowY => style.overflow_y = source.overflow_y,
        L::Opacity => style.opacity = source.opacity,
        L::VerticalAlign => style.vertical_align = source.vertical_align,
        L::TextIndent => style.text_indent = source.text_indent,
        L::WordSpacing => style.word_spacing = source.word_spacing,
        L::LetterSpacing => style.letter_spacing = source.letter_spacing,
        L::BoxSizing => style.box_sizing = source.box_sizing,
        L::MinWidth => style.min_width = source.min_width,
        L::MaxWidth => style.max_width = source.max_width,
        L::MinHeight => style.min_height = source.min_height,
        L::MaxHeight => style.max_height = source.max_height,
        L::BackgroundImage => style.background_image = source.background_image.clone(),
        L::BackgroundPosition => style.background_position = source.background_position.clone(),
        L::BackgroundSize => style.background_size = source.background_size.clone(),
        L::BackgroundRepeat => style.background_repeat = source.background_repeat.clone(),
        L::Appearance => style.appearance = source.appearance,
        L::Float => style.float = source.float,
        L::Clear => style.clear = source.clear,
        L::Content => style.content = source.content.clone(),
        L::ColumnWidth => style.column_width = source.column_width,
        L::ColumnCount => style.column_count = source.column_count,
        L::ColumnGap => style.column_gap = source.column_gap,
        L::BorderRadius(corner) => {
            style.border_radius[corner as usize] = source.border_radius[corner as usize];
        }
        L::BoxShadow => style.box_shadow = source.box_shadow.clone(),
        L::Filter => style.filter = source.filter.clone(),
        L::FlexDirection => style.flex_direction = source.flex_direction,
        L::FlexWrap => style.flex_wrap = source.flex_wrap,
        L::JustifyContent => style.justify_content = source.justify_content,
        L::AlignItems => style.align_items = source.align_items,
        L::AlignSelf => style.align_self = source.align_self,
        L::AlignContent => style.align_content = source.align_content,
        L::FlexGrow => style.flex_grow = source.flex_grow,
        L::FlexShrink => style.flex_shrink = source.flex_shrink,
        L::FlexBasis => style.flex_basis = source.flex_basis,
        L::Order => style.order = source.order,
        L::RowGap => style.row_gap = source.row_gap,
        L::TextOverflow => style.text_overflow = source.text_overflow,
    }
}
