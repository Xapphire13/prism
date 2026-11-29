//! Parsing style sheets and declaration blocks.

use cssparser::{
    AtRuleParser, CowRcStr, DeclarationParser, ParseError, Parser, ParserState,
    QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, StyleSheetParser,
};
use selectors::parser::{ParseRelative, SelectorParseErrorKind};

use crate::properties::{Declaration, parse_property};
use crate::selector::{SelectorParser, Selectors};

/// A parsed style sheet: its style rules, in source order.
///
/// Parsing never fails. As in any browser, an invalid rule or declaration is
/// dropped without affecting the ones around it, and at-rules (including
/// `@media`, for now) are skipped.
#[derive(Debug, Default)]
pub struct Stylesheet {
    pub(crate) rules: Vec<StyleRule>,
}

/// A selector list and the declarations it applies.
#[derive(Debug)]
pub(crate) struct StyleRule {
    pub selectors: Selectors,
    pub declarations: Vec<Declaration>,
}

impl Stylesheet {
    /// Parses the text of a style sheet.
    pub fn parse(css: &str) -> Self {
        let mut input = Parser::new(css);
        let rules = StyleSheetParser::new(&mut input, &mut TopLevelParser)
            .filter_map(Result::ok)
            .flatten()
            .collect();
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
pub(crate) fn parse_declarations(css: &str) -> Vec<Declaration> {
    let mut input = Parser::new(css);
    parse_declaration_block(&mut input)
}

fn parse_declaration_block(input: &mut Parser) -> Vec<Declaration> {
    RuleBodyParser::new(input, &mut DeclarationListParser)
        .filter_map(Result::ok)
        .flatten()
        .collect()
}

/// Parses the top level of a sheet. Style rules come out as `Some`; at-rules
/// are rejected, which skips them.
struct TopLevelParser;

impl<'i> QualifiedRuleParser<'i> for TopLevelParser {
    type Prelude = Selectors;
    type QualifiedRule = Option<StyleRule>;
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
    ) -> Result<Option<StyleRule>, ParseError<Self::Error>> {
        Ok(Some(StyleRule {
            selectors,
            declarations: parse_declaration_block(input),
        }))
    }
}

impl<'i> AtRuleParser<'i> for TopLevelParser {
    type Prelude = ();
    type AtRule = Option<StyleRule>;
    type Error = SelectorParseErrorKind;
}

/// Parses the declarations in a block, skipping nested rules.
struct DeclarationListParser;

impl<'i> DeclarationParser<'i> for DeclarationListParser {
    type Declaration = Vec<Declaration>;
    type Error = ();

    fn parse_value<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
        _start: &ParserState,
    ) -> Result<Vec<Declaration>, ParseError<()>> {
        let name = name.to_ascii_lowercase();
        let longhands = input.parse_until_before(cssparser::Delimiter::Bang, |input| {
            parse_property(&name, input).map_err(|()| cssparser::ParseError::custom(()))
        })?;
        let important = input.try_parse(cssparser::parse_important).is_ok();
        input.expect_exhausted()?;
        Ok(longhands
            .into_iter()
            .map(|(id, value)| Declaration {
                id,
                value,
                important,
            })
            .collect())
    }
}

impl<'i> AtRuleParser<'i> for DeclarationListParser {
    type Prelude = ();
    type AtRule = Vec<Declaration>;
    type Error = ();
}

impl<'i> QualifiedRuleParser<'i> for DeclarationListParser {
    type Prelude = ();
    type QualifiedRule = Vec<Declaration>;
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, Vec<Declaration>, ()> for DeclarationListParser {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}
