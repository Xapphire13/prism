//! Parsing style sheets and declaration blocks.

use std::sync::Arc;

use cssparser::{
    AtRuleParser, BasicParseErrorKind, CowRcStr, DeclarationParser, ParseError, Parser,
    ParserState, QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, StyleSheetParser,
};
use selectors::parser::{ParseRelative, SelectorParseErrorKind};

use crate::custom::{CustomDeclaration, UnparsedValue, contains_var, parse_custom_value};
use crate::media::{MediaQueryList, parse_supports};
use crate::properties::{Declaration, SpecifiedValue, longhands_of, parse_property};
use crate::selector::{SelectorParser, Selectors};

/// A parsed style sheet: its style rules, in source order.
///
/// Parsing never fails. As in any browser, an invalid rule or declaration is
/// dropped without affecting the ones around it. Rules in `@media` blocks
/// are kept with their media queries, rules in `@supports` blocks are kept
/// if Prism supports what they test, and other at-rules (`@import`,
/// `@font-face`, `@keyframes`…) are skipped.
#[derive(Debug, Default)]
pub struct Stylesheet {
    pub(crate) rules: Vec<StyleRule>,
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
    /// Parses the text of a style sheet.
    pub fn parse(css: &str) -> Self {
        let mut input = Parser::new(css);
        let rules = RuleListParser {
            media: Arc::new([]),
        }
        .parse(&mut input);
        Self { rules }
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
struct RuleListParser {
    /// The media queries of the `@media` rules around these rules.
    media: Arc<[Arc<MediaQueryList>]>,
}

impl RuleListParser {
    fn parse(&mut self, input: &mut Parser) -> Vec<StyleRule> {
        StyleSheetParser::new(input, self)
            .filter_map(Result::ok)
            .flatten()
            .collect()
    }
}

impl<'i> QualifiedRuleParser<'i> for RuleListParser {
    type Prelude = Selectors;
    type QualifiedRule = Vec<StyleRule>;
    type Error = SelectorParseErrorKind;

    fn parse_prelude<'t>(
        &mut self,
        input: &mut Parser<'i>,
    ) -> Result<Selectors, ParseError<Self::Error>> {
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

/// The at-rules that hold rules.
enum GroupRule {
    Media(MediaQueryList),
    /// An `@supports` rule, and whether its condition holds.
    Supports(bool),
}

impl<'i> AtRuleParser<'i> for RuleListParser {
    type Prelude = GroupRule;
    type AtRule = Vec<StyleRule>;
    type Error = SelectorParseErrorKind;

    fn parse_prelude<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
    ) -> Result<GroupRule, ParseError<Self::Error>> {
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
                RuleListParser { media }.parse(input)
            }
            GroupRule::Supports(true) => RuleListParser {
                media: self.media.clone(),
            }
            .parse(input),
            GroupRule::Supports(false) => Vec::new(),
        })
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
