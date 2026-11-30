//! Parsing style sheets and declaration blocks.

use std::sync::Arc;

use cssparser::{
    AtRuleParser, BasicParseErrorKind, CowRcStr, DeclarationParser, ParseError, Parser,
    ParserState, QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, StyleSheetParser,
};
use selectors::parser::{ParseRelative, SelectorParseErrorKind};

use prism_dom::Url;

use crate::background::SpecifiedImage;
use crate::custom::{CustomDeclaration, UnparsedValue, contains_var, parse_custom_value};
use crate::media::{MediaQueryList, parse_supports};
use crate::properties::{Declaration, SpecifiedValue, longhands_of, parse_property};
use crate::selector::{SelectorParser, Selectors};

/// A parsed style sheet: its `@import`s and style rules, in source order.
///
/// Parsing never fails. As in any browser, an invalid rule or declaration is
/// dropped without affecting the ones around it. Rules in `@media` blocks
/// are kept with their media queries, rules in `@supports` blocks are kept
/// if Prism supports what they test, `@import`s at the start are kept for
/// the sheets they import to be loaded, and other at-rules (`@font-face`,
/// `@keyframes`…) are skipped.
#[derive(Debug, Default)]
pub struct Stylesheet {
    pub(crate) rules: Vec<StyleRule>,
    imports: Vec<Import>,
}

/// A style sheet that another imports with `@import`, whose rules come
/// before the importing sheet's.
#[derive(Clone, Debug)]
pub struct Import {
    /// Resolved against the importing sheet's URL.
    pub url: Url,
    /// The media it applies to, all of which must match; empty for all.
    pub(crate) media: Arc<[Arc<MediaQueryList>]>,
}

/// A selector list and the declarations it applies.
#[derive(Debug)]
pub(crate) struct StyleRule {
    pub selectors: Selectors,
    pub declarations: DeclarationBlock,
    /// The media queries of the `@media` rules it's in, all of which must
    /// match for it to apply.
    pub media: Arc<[Arc<MediaQueryList>]>,
}

/// The declarations of a rule or `style` attribute, in source order.
#[derive(Debug, Default)]
pub(crate) struct DeclarationBlock {
    /// Supported properties, as longhands.
    pub longhands: Vec<Declaration>,
    /// Custom properties.
    pub custom: Vec<CustomDeclaration>,
}

/// What one declaration parses into.
enum Parsed {
    Longhands(Vec<Declaration>),
    Custom(CustomDeclaration),
}

impl Stylesheet {
    /// Parses the text of a style sheet that has no URL of its own, such
    /// as the user-agent sheet. Relative URLs in it resolve against the
    /// document's base URL when styles are computed.
    pub fn parse(css: &str) -> Self {
        Self::parse_at(css, None)
    }

    /// Parses the text of a style sheet whose relative URLs, in `url()`s
    /// and `@import`s, resolve against `base`: a linked sheet's own URL,
    /// or a `<style>` element's document's base URL.
    pub fn parse_at(css: &str, base: Option<&Url>) -> Self {
        let mut input = Parser::new(css);
        let mut parser = RuleListParser {
            media: Arc::new([]),
            imports: Vec::new(),
            imports_allowed: true,
            base,
        };
        let mut rules = parser.parse(&mut input);
        let imports = parser.imports;
        if let Some(base) = base {
            resolve_urls(&mut rules, base);
        }
        Self { rules, imports }
    }

    /// The sheets this one imports, in order.
    pub fn imports(&self) -> &[Import] {
        &self.imports
    }

    /// The number of style rules that parsed.
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }
}

/// Parses a declaration list, such as a `style` attribute.
pub(crate) fn parse_declarations(css: &str) -> DeclarationBlock {
    let mut input = Parser::new(css);
    parse_declaration_block(&mut input)
}

fn parse_declaration_block(input: &mut Parser) -> DeclarationBlock {
    let mut block = DeclarationBlock::default();
    for parsed in RuleBodyParser::new(input, &mut DeclarationListParser).filter_map(Result::ok) {
        match parsed {
            Parsed::Longhands(longhands) => block.longhands.extend(longhands),
            Parsed::Custom(custom) => block.custom.push(custom),
        }
    }
    block
}

/// Parses a list of rules: a sheet's top level, or the inside of a
/// conditional group rule. Style rules come out with the media they're
/// conditional on; `@media` and `@supports` blocks come out as the rules in
/// them; other at-rules are skipped.
struct RuleListParser<'a> {
    /// The media queries of the `@media` rules around these rules.
    media: Arc<[Arc<MediaQueryList>]>,
    /// The `@import`s at the top of the sheet.
    imports: Vec<Import>,
    /// Whether an `@import` may still come: not once anything else has
    /// (other than `@charset`), nor inside a group rule.
    imports_allowed: bool,
    /// What relative URLs resolve against.
    base: Option<&'a Url>,
}

impl RuleListParser<'_> {
    fn parse(&mut self, input: &mut Parser) -> Vec<StyleRule> {
        StyleSheetParser::new(input, self)
            .filter_map(Result::ok)
            .flatten()
            .collect()
    }
}

impl<'i> QualifiedRuleParser<'i> for RuleListParser<'_> {
    type Prelude = Selectors;
    type QualifiedRule = Vec<StyleRule>;
    type Error = SelectorParseErrorKind;

    fn parse_prelude<'t>(
        &mut self,
        input: &mut Parser<'i>,
    ) -> Result<Selectors, ParseError<Self::Error>> {
        self.imports_allowed = false;
        Selectors::parse(&SelectorParser, input, ParseRelative::No)
    }

    fn parse_block<'t>(
        &mut self,
        selectors: Selectors,
        _start: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<Vec<StyleRule>, ParseError<Self::Error>> {
        Ok(vec![StyleRule {
            selectors,
            declarations: parse_declaration_block(input),
            media: self.media.clone(),
        }])
    }
}

/// The at-rules that hold rules, and `@import`.
enum GroupRule {
    Media(MediaQueryList),
    /// An `@supports` rule, and whether its condition holds.
    Supports(bool),
    /// An `@import` in its place, or `None` for one to skip: out of place,
    /// with a URL that doesn't resolve, or a `supports()` that fails.
    Import(Option<Import>),
    /// `@charset`, which only says how the sheet was encoded.
    Charset,
}

impl<'i> AtRuleParser<'i> for RuleListParser<'_> {
    type Prelude = GroupRule;
    type AtRule = Vec<StyleRule>;
    type Error = SelectorParseErrorKind;

    fn parse_prelude<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
    ) -> Result<GroupRule, ParseError<Self::Error>> {
        if name.eq_ignore_ascii_case("charset") {
            while input.next().is_ok() {}
            return Ok(GroupRule::Charset);
        }
        if name.eq_ignore_ascii_case("import") {
            let import = parse_import(input, self.base);
            return Ok(GroupRule::Import(
                import.filter(|_| self.imports_allowed).flatten(),
            ));
        }
        self.imports_allowed = false;
        if name.eq_ignore_ascii_case("media") {
            Ok(GroupRule::Media(MediaQueryList::parse(input)))
        } else if name.eq_ignore_ascii_case("supports") {
            // A condition that doesn't parse is false.
            let supported = parse_supports(input).unwrap_or(false);
            while input.next().is_ok() {}
            Ok(GroupRule::Supports(supported))
        } else {
            Err(ParseError::from_basic_kind(
                BasicParseErrorKind::AtRuleInvalid,
            ))
        }
    }

    fn parse_block<'t>(
        &mut self,
        prelude: GroupRule,
        _start: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<Vec<StyleRule>, ParseError<Self::Error>> {
        Ok(match prelude {
            GroupRule::Media(queries) => {
                let media = self
                    .media
                    .iter()
                    .cloned()
                    .chain(std::iter::once(Arc::new(queries)))
                    .collect();
                RuleListParser {
                    media,
                    imports: Vec::new(),
                    imports_allowed: false,
                    base: self.base,
                }
                .parse(input)
            }
            GroupRule::Supports(true) => RuleListParser {
                media: self.media.clone(),
                imports: Vec::new(),
                imports_allowed: false,
                base: self.base,
            }
            .parse(input),
            GroupRule::Supports(false) | GroupRule::Import(_) | GroupRule::Charset => Vec::new(),
        })
    }

    fn rule_without_block(
        &mut self,
        prelude: GroupRule,
        _start: &ParserState,
    ) -> Result<Vec<StyleRule>, ()> {
        match prelude {
            GroupRule::Import(import) => {
                self.imports.extend(import);
                Ok(Vec::new())
            }
            GroupRule::Charset => Ok(Vec::new()),
            _ => Err(()),
        }
    }
}

/// An `@import`'s prelude: its URL, then optionally `layer`, a
/// `supports()` condition and media queries. `None` (the outer one) if it
/// doesn't parse; `Some(None)` if it parses but has no URL to load or its
/// `supports()` fails.
fn parse_import(input: &mut Parser, base: Option<&Url>) -> Option<Option<Import>> {
    let href = match input.next().ok()?.clone() {
        cssparser::Token::QuotedString(href) | cssparser::Token::UnquotedUrl(href) => href,
        cssparser::Token::Function(name) if name.eq_ignore_ascii_case("url") => input
            .parse_nested_block(|i| i.expect_string_cloned().map_err(ParseError::<()>::from))
            .ok()?,
        _ => return None,
    };
    // Cascade layers aren't supported; a layered import applies unlayered.
    let _ = input.try_parse(|i| i.expect_ident_matching("layer"));
    let _ = input.try_parse(|i| {
        i.expect_function_matching("layer")?;
        i.parse_nested_block(|i| {
            while i.next().is_ok() {}
            Ok::<_, ParseError<()>>(())
        })
    });
    let supported = match input.try_parse(|i| i.expect_function_matching("supports")) {
        Ok(()) => input
            .parse_nested_block(|i| {
                let supported = parse_supports(i).unwrap_or(false);
                while i.next().is_ok() {}
                Ok::<_, ParseError<()>>(supported)
            })
            .ok()?,
        Err(_) => true,
    };
    let queries = if input.is_exhausted() {
        None
    } else {
        Some(MediaQueryList::parse(input))
    };
    let url = match base {
        Some(base) => base.join(&href).ok(),
        None => Url::parse(&href).ok(),
    };
    Some(url.filter(|_| supported).map(|url| Import {
        url,
        media: match queries {
            Some(queries) => Arc::new([Arc::new(queries)]),
            None => Arc::new([]),
        },
    }))
}

/// Resolves the URLs of background images in `rules` against `base`, so
/// they stay right wherever the rules apply.
fn resolve_urls(rules: &mut [StyleRule], base: &Url) {
    for rule in rules {
        for declaration in &mut rule.declarations.longhands {
            if let SpecifiedValue::BackgroundImages(images) = &mut declaration.value
                && images
                    .iter()
                    .any(|image| matches!(image, SpecifiedImage::Url(_)))
            {
                *images = images
                    .iter()
                    .map(|image| match image {
                        SpecifiedImage::Url(href) => match base.join(href) {
                            Ok(url) => SpecifiedImage::Url(url.as_str().into()),
                            Err(_) => SpecifiedImage::None,
                        },
                        other => other.clone(),
                    })
                    .collect();
            }
        }
    }
}

/// Parses the declarations in a block, skipping nested rules.
struct DeclarationListParser;

impl<'i> DeclarationParser<'i> for DeclarationListParser {
    type Declaration = Parsed;
    type Error = ();

    fn parse_value<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
        _start: &ParserState,
    ) -> Result<Parsed, ParseError<()>> {
        if name.starts_with("--") {
            // Custom property names are case-sensitive.
            let value = input.parse_until_before(cssparser::Delimiter::Bang, |input| {
                Ok::<_, ParseError<()>>(parse_custom_value(input))
            })?;
            let important = input.try_parse(cssparser::parse_important).is_ok();
            input.expect_exhausted()?;
            return Ok(Parsed::Custom(CustomDeclaration {
                name: name.as_ref().into(),
                value,
                important,
            }));
        }
        let name = name.to_ascii_lowercase();
        let longhands = input.parse_until_before(cssparser::Delimiter::Bang, |input| {
            let start = input.state();
            if !contains_var(input) {
                input.reset(&start);
                return parse_property(&name, input).map_err(|()| ParseError::custom(()));
            }
            // Kept as text until its element's custom properties are known.
            let ids = longhands_of(&name).ok_or_else(|| ParseError::custom(()))?;
            let value = Arc::new(UnparsedValue {
                property: name.as_str().into(),
                css: input.slice_from(start.position()).trim().into(),
            });
            Ok(ids
                .into_iter()
                .map(|id| (id, SpecifiedValue::Unparsed(value.clone())))
                .collect())
        })?;
        let important = input.try_parse(cssparser::parse_important).is_ok();
        input.expect_exhausted()?;
        Ok(Parsed::Longhands(
            longhands
                .into_iter()
                .map(|(id, value)| Declaration {
                    id,
                    value,
                    important,
                })
                .collect(),
        ))
    }
}

impl<'i> AtRuleParser<'i> for DeclarationListParser {
    type Prelude = ();
    type AtRule = Parsed;
    type Error = ();
}

impl<'i> QualifiedRuleParser<'i> for DeclarationListParser {
    type Prelude = ();
    type QualifiedRule = Parsed;
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, Parsed, ()> for DeclarationListParser {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}
