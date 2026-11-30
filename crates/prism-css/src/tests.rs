use prism_dom::Document;

use crate::color::{SpecifiedColor, parse_color};
use crate::properties::{LonghandId, SpecifiedValue};
use crate::values::Length;
use crate::*;

/// Parses `html` and returns the computed style of the element with id
/// `target`.
fn style_of(html: &str, target: &str) -> ComputedStyle {
    let document = Document::parse_html(html);
    let styles = compute_styles(&document);
    let id = document
        .element_by_id(target)
        .unwrap_or_else(|| panic!("no element #{target}"));
    styles[id].clone()
}

/// The style of `#t` in a document with `css` in a `<style>` and `body` as
/// the body's markup.
fn style_with(css: &str, body: &str) -> ComputedStyle {
    style_of(
        &format!("<!DOCTYPE html><style>{css}</style><body>{body}"),
        "t",
    )
}

fn color(css: &str) -> Option<Color> {
    let mut input = cssparser::Parser::new(css);
    let parsed = parse_color(&mut input).ok()?;
    input.expect_exhausted().ok()?;
    match parsed {
        SpecifiedColor::Rgba(color) => Some(color),
        SpecifiedColor::CurrentColor => None,
    }
}

fn px(value: f32) -> LengthPercentageAuto {
    LengthPercentageAuto::Px(value)
}

fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

// Parsing.

#[test]
fn parses_rules_and_skips_unknown_at_rules() {
    let sheet = Stylesheet::parse(
        "p { color: red } @media print { p { color: blue } } @import 'x.css'; \
         @frob { } div, span { margin: 0 } @supports (frob: 1) { p { color: red } }",
    );
    // The `@media` rule is kept, to match against the media.
    assert_eq!(sheet.len(), 3);
}

#[test]
fn drops_invalid_selectors_and_unsupported_pseudo_classes() {
    let sheet = Stylesheet::parse(
        "p::nope { color: red } a:focus-visible { color: red } p::before { color: red } \
         p:first-child, p:not(.x) { color: red } a:hover, a:active { color: red } \
         p::first-line { color: red }",
    );
    // `::before` is supported now; `::nope` and `::first-line` aren't.
    assert_eq!(sheet.len(), 3);
}

#[test]
fn drops_only_bad_declarations() {
    let sheet = Stylesheet::parse(
        "p { color: red; frob: 1; margin-left: 10quux; padding: -1px; width: 10px; color }",
    );
    let ids: Vec<_> = sheet.rules[0]
        .declarations
        .longhands
        .iter()
        .map(|d| d.id)
        .collect();
    assert_eq!(ids, [LonghandId::Color, LonghandId::Width]);
}

#[test]
fn parses_important() {
    let sheet =
        Stylesheet::parse("p { color: red !important; width: 1px ! IMPORTANT; height: 1px }");
    let important: Vec<_> = sheet.rules[0]
        .declarations
        .longhands
        .iter()
        .map(|d| d.important)
        .collect();
    assert_eq!(important, [true, true, false]);
}

#[test]
fn unclosed_block_keeps_its_declarations() {
    let sheet = Stylesheet::parse("p { color: red } div { width: 5px;");
    assert_eq!(sheet.len(), 2);
    assert_eq!(sheet.rules[1].declarations.longhands.len(), 1);
}

#[test]
fn parses_colors() {
    assert_eq!(color("red"), Some(Color::rgb(255, 0, 0)));
    assert_eq!(color("CornflowerBlue"), Some(Color::rgb(100, 149, 237)));
    assert_eq!(color("#f80"), Some(Color::rgb(255, 136, 0)));
    assert_eq!(color("#f808"), Some(Color::rgba(255, 136, 0, 136)));
    assert_eq!(color("#00897b"), Some(Color::rgb(0, 137, 123)));
    assert_eq!(color("#00897b80"), Some(Color::rgba(0, 137, 123, 128)));
    assert_eq!(color("rgb(255, 193, 7)"), Some(Color::rgb(255, 193, 7)));
    assert_eq!(color("RGB(100%, 50%, 0%)"), Some(Color::rgb(255, 128, 0)));
    assert_eq!(
        color("rgba(233, 30, 99, 0.5)"),
        Some(Color::rgba(233, 30, 99, 128))
    );
    assert_eq!(
        color("rgb(33 150 243 / 25%)"),
        Some(Color::rgba(33, 150, 243, 64))
    );
    assert_eq!(color("rgba(0, 0, 0)"), Some(Color::BLACK));
    assert_eq!(color("hsl(120, 100%, 25%)"), Some(Color::rgb(0, 128, 0)));
    assert_eq!(
        color("hsl(0deg 100% 50% / 0.5)"),
        Some(Color::rgba(255, 0, 0, 128))
    );
    assert_eq!(color("transparent"), Some(Color::TRANSPARENT));
    assert_eq!(color("currentColor"), None);
    for bad in [
        "#12",
        "rgb(1, 2)",
        "rgb(1 2, 3)",
        "notacolor",
        "12px",
        "rgb(1, 2, 3, 4, 5)",
    ] {
        assert_eq!(color(bad), None, "{bad}");
    }
}

#[test]
fn expands_box_shorthands() {
    let style = style_with("#t { margin: 1px 2px 3px; padding: 4px 5px }", "<div id=t>");
    assert_eq!(
        style.margin,
        Edges {
            top: px(1.0),
            right: px(2.0),
            bottom: px(3.0),
            left: px(2.0)
        }
    );
    let padding = |v| LengthPercentage::Px(v);
    assert_eq!(
        style.padding,
        Edges {
            top: padding(4.0),
            right: padding(5.0),
            bottom: padding(4.0),
            left: padding(5.0)
        }
    );

    let style = style_with("#t { margin: 0 auto; margin-top: 10% }", "<div id=t>");
    assert_eq!(style.margin.top, LengthPercentageAuto::Percent(0.1));
    assert_eq!(style.margin.right, LengthPercentageAuto::Auto);
    assert_eq!(style.margin.bottom, px(0.0));
}

#[test]
fn expands_border_shorthands() {
    let style = style_with(
        "#t { border: 2px solid red; border-left: dotted; border-top-color: blue }",
        "<div id=t style='color: green'>",
    );
    let red = Color::rgb(255, 0, 0);
    assert_eq!(
        style.border.right,
        BorderSide {
            width: 2.0,
            style: BorderStyle::Solid,
            color: red
        }
    );
    assert_eq!(style.border.top.color, Color::rgb(0, 0, 255));
    // Parts a shorthand leaves out reset: medium width and currentcolor.
    assert_eq!(
        style.border.left,
        BorderSide {
            width: 3.0,
            style: BorderStyle::Dotted,
            color: Color::rgb(0, 128, 0)
        }
    );

    let style = style_with(
        "#t { border-width: 1px 2px 3px 4px; border-style: solid none; border-color: red }",
        "<div id=t>",
    );
    let widths = Side::ALL.map(|side| style.border.get(side).width);
    // Widths compute to 0 where the style is none.
    assert_eq!(widths, [1.0, 0.0, 3.0, 0.0]);
    assert_eq!(style.border.bottom.color, red);

    let style = style_with("#t { border-width: thick }", "<div id=t>");
    assert_eq!(style.border.top.width, 0.0);
    let style = style_with(
        "#t { border-style: solid; border-top-width: thin }",
        "<div id=t>",
    );
    assert_eq!(style.border.top.width, 1.0);
    assert_eq!(style.border.left.width, 3.0);
}

#[test]
fn background_shorthand_sets_color_only() {
    let style = style_with(
        "#t { background: url(x.png) no-repeat #123456 }",
        "<div id=t>",
    );
    assert_eq!(style.background_color, Color::rgb(0x12, 0x34, 0x56));
    let style = style_with(
        "#t { background-color: red; background: url(x.png) }",
        "<div id=t>",
    );
    assert_eq!(style.background_color, Color::TRANSPARENT);
}

#[test]
fn font_shorthand() {
    let style = style_with(
        "#t { font-weight: 100; font: italic bold 12px/1.5 \"Helvetica Neue\", sans-serif }",
        "<div id=t>",
    );
    assert_eq!(style.font_style, FontStyle::Italic);
    assert_eq!(style.font_weight, FontWeight::BOLD);
    assert_eq!(style.font_size, 12.0);
    assert_eq!(style.line_height, LineHeight::Number(1.5));
    assert_eq!(
        &*style.font_family,
        [
            FontFamily::Named("Helvetica Neue".into()),
            FontFamily::Generic(GenericFontFamily::SansSerif)
        ]
    );
    // A size and family are required; otherwise the declaration is dropped.
    let style = style_with("#t { font-weight: 100; font: bold }", "<div id=t>");
    assert_eq!(style.font_weight, FontWeight(100));
}

#[test]
fn list_style_shorthand() {
    let style = style_with("#t { list-style: inside square }", "<li id=t>");
    assert_eq!(style.list_style_type, ListStyleType::Square);
    let style = style_with("#t { list-style: none }", "<li id=t>");
    assert_eq!(style.list_style_type, ListStyleType::None);
}

#[test]
fn css_wide_keywords_expand_through_shorthands() {
    let sheet = Stylesheet::parse("p { margin: inherit }");
    let declarations = &sheet.rules[0].declarations.longhands;
    assert_eq!(declarations.len(), 4);
    assert!(
        declarations
            .iter()
            .all(|d| matches!(d.value, SpecifiedValue::CssWide(_)))
    );
    // A CSS-wide keyword can't be mixed with other values.
    assert!(
        Stylesheet::parse("p { margin: 1px inherit }").rules[0]
            .declarations
            .longhands
            .is_empty()
    );
}

#[test]
fn parses_font_families() {
    let style = style_with(
        "#t { font-family: Iowan  Old Style, 'Georgia', serif }",
        "<p id=t>",
    );
    assert_eq!(
        &*style.font_family,
        [
            FontFamily::Named("Iowan Old Style".into()),
            FontFamily::Named("Georgia".into()),
            FontFamily::Generic(GenericFontFamily::Serif)
        ]
    );
}

#[test]
fn display_maps_unsupported_values() {
    for (value, expected) in [
        ("flex", Display::Flex),
        ("grid", Display::Block),
        ("inline-grid", Display::InlineBlock),
        ("list-item", Display::ListItem),
        ("table-cell", Display::Block),
        ("none", Display::None),
    ] {
        let style = style_with(&format!("#t {{ display: {value} }}"), "<span id=t>");
        assert_eq!(style.display, expected, "{value}");
    }
}

// Units.

#[test]
fn resolves_length_units() {
    let html = "<!DOCTYPE html><html style='font-size: 10px'><body style='font-size: 20px'>\
                <div id=t style='margin: 1em 2rem 12pt 1in; padding-left: 1ex; width: 50%'>";
    let style = style_of(html, "t");
    assert_eq!(
        style.margin,
        Edges {
            top: px(20.0),
            right: px(20.0),
            bottom: px(16.0),
            left: px(96.0)
        }
    );
    assert_eq!(style.padding.left, LengthPercentage::Px(10.0));
    assert_eq!(style.width, LengthPercentageAuto::Percent(0.5));
}

#[test]
fn em_lengths_use_the_elements_own_font_size() {
    // The margin is declared before the font size but still resolves against it.
    let style = style_with("#t { margin-top: 2em; font-size: 10px }", "<div id=t>");
    assert_eq!(style.margin.top, px(20.0));
}

#[test]
fn resolves_font_sizes() {
    let parent = "<div style='font-size: 20px'><span id=t></span></div>";
    for (value, expected) in [
        ("1.5em", 30.0),
        ("50%", 10.0),
        ("2rem", 32.0),
        ("small", 13.0),
        ("x-large", 24.0),
        ("larger", 24.0),
        ("smaller", 20.0 / 1.2),
        ("12pt", 16.0),
        ("-1px", 20.0),
    ] {
        let style = style_with(&format!("#t {{ font-size: {value} }}"), parent);
        assert!(
            approx(style.font_size, expected),
            "{value}: {}",
            style.font_size
        );
    }
}

#[test]
fn em_compounds_through_nesting() {
    let style = style_with(
        ".g { font-size: 1.5em }",
        "<div class=g><div class=g><div class=g id=t>",
    );
    assert!(approx(style.font_size, 16.0 * 1.5 * 1.5 * 1.5));
}

#[test]
fn rem_on_the_root_uses_the_initial_size() {
    let style = style_of("<html id=t style='font-size: 2rem'>", "t");
    assert_eq!(style.font_size, 32.0);
}

#[test]
fn computes_line_heights() {
    let css = "#p { font-size: 10px; line-height: 2 } #q { font-size: 10px; line-height: 2em } \
               #r { font-size: 10px; line-height: 150% } #s { line-height: 1.5 }";
    let body = "<div id=p><span id=t style='font-size: 20px'></span></div>\
                <div id=q><span id=u style='font-size: 20px'></span></div>\
                <div id=r><span id=v style='font-size: 20px'></span></div>";
    let html = format!("<style>{css}</style>{body}");
    // A number inherits as a number, so the child scales it to its own size.
    assert_eq!(style_of(&html, "t").line_height, LineHeight::Number(2.0));
    // Lengths and percentages inherit as the parent's px value.
    assert_eq!(style_of(&html, "u").line_height, LineHeight::Px(20.0));
    assert_eq!(style_of(&html, "v").line_height, LineHeight::Px(15.0));
    assert_eq!(LineHeight::Number(2.0).resolve(20.0), Some(40.0));
}

#[test]
fn relative_font_weights() {
    for (parent, value, expected) in [
        (400, "bolder", 700),
        (700, "bolder", 900),
        (300, "bolder", 400),
        (400, "lighter", 100),
        (700, "lighter", 400),
        (900, "lighter", 700),
    ] {
        let style = style_with(
            &format!("#t {{ font-weight: {value} }}"),
            &format!("<div style='font-weight: {parent}'><span id=t>"),
        );
        assert_eq!(style.font_weight, FontWeight(expected), "{parent} {value}");
    }
}

#[test]
fn absolute_units_convert_at_parse_time() {
    let sheet = Stylesheet::parse("p { border-top-width: 1in }");
    assert_eq!(
        sheet.rules[0].declarations.longhands[0].value,
        SpecifiedValue::BorderWidth(Length::Px(96.0))
    );
}

// Selectors and specificity.

#[test]
fn matches_selector_kinds() {
    let body = "<div class='a b' id=outer data-x data-kind=ok lang=en-GB>\
                  <p class=first>one</p><span>two</span><p id=t class=c>three</p>\
                </div>";
    for selector in [
        "p",
        "*",
        ".c",
        "#t",
        "P",
        "div > p",
        "div p",
        "#outer #t",
        ".a.b p",
        "span + p",
        ".first ~ p",
        "[data-x] p",
        "[data-kind=ok] p",
        "[data-kind='ok'] > .c",
        "[lang|=en] p",
        "[class~=b] p",
        "[data-kind^=o] p",
        "p:last-child",
        "p:nth-child(3)",
        "p:not(.first)",
        ":is(span, .c)",
        ":root p",
    ] {
        let style = style_with(&format!("{selector} {{ width: 7px }}"), body);
        assert_eq!(style.width, px(7.0), "{selector} should match");
    }
    for selector in [
        "span",
        ".first + p",
        "body > p",
        "#t p",
        "[data-kind=no] p",
        "[data-y] p",
        "p:first-child",
        "span ~ span",
        ".C",
    ] {
        let style = style_with(&format!("{selector} {{ width: 7px }}"), body);
        assert_eq!(
            style.width,
            LengthPercentageAuto::Auto,
            "{selector} shouldn't match"
        );
    }
}

#[test]
fn specificity_beats_source_order() {
    let body = "<div class=box id=t>";
    let css = "#t { width: 1px } .box { width: 2px } div { width: 3px }";
    assert_eq!(style_with(css, body).width, px(1.0));
    let css = "div.box { width: 1px } .box { width: 2px }";
    assert_eq!(style_with(css, body).width, px(1.0));
    // A list's specificity is that of its most specific matching selector.
    let css = "#nope, div { width: 1px } .box { width: 2px }";
    assert_eq!(style_with(css, body).width, px(2.0));
}

#[test]
fn later_rules_win_ties() {
    let css = ".box { width: 1px } .box { width: 2px; width: 3px }";
    assert_eq!(style_with(css, "<div class=box id=t>").width, px(3.0));
    // Across style elements too.
    let html = "<style>#t { width: 1px }</style><style>#t { width: 2px }</style><div id=t>";
    assert_eq!(style_of(html, "t").width, px(2.0));
}

#[test]
fn rules_filed_under_several_keys_keep_source_order() {
    // The first rule is found through both its class and its tag; the
    // last must still win the tie it's later for.
    let css = ".box, div { width: 1px } div { width: 2px } .box { width: 3px }";
    assert_eq!(style_with(css, "<div id=t class=box>").width, px(3.0));
    let css = ".box, #t { height: 1px } #t { height: 2px }";
    assert_eq!(style_with(css, "<div id=t class=box>").height, px(2.0));
}

#[test]
fn ids_and_classes_match_case_insensitively_only_in_quirks_mode() {
    let body = "<div class=Box id=Outer><p id=t>x</p></div>";
    let css = ".box p { width: 1px } #outer p { height: 1px }";
    // No doctype: quirks mode.
    let quirks = style_of(&format!("<style>{css}</style>{body}"), "t");
    assert_eq!(quirks.width, px(1.0));
    assert_eq!(quirks.height, px(1.0));
    let standard = style_with(css, body);
    assert_eq!(standard.width, LengthPercentageAuto::Auto);
    assert_eq!(standard.height, LengthPercentageAuto::Auto);
    // A class on the element itself, filed by its lowercased name.
    let style = style_of("<style>.BOX { width: 4px }</style><p id=t class=box>", "t");
    assert_eq!(style.width, px(4.0));
}

#[test]
fn descendant_selectors_see_only_the_elements_own_ancestors() {
    // The ancestor filter must forget a subtree once it's left: #t follows
    // .side's subtree but isn't inside it.
    let body = "<div class=side><section class=deep><p>in</p></section></div>                <div><p id=t>out</p></div>";
    let css = ".side p { width: 1px } .deep p { height: 1px } div p { margin-top: 3px }";
    let style = style_with(css, body);
    assert_eq!(style.width, LengthPercentageAuto::Auto);
    assert_eq!(style.height, LengthPercentageAuto::Auto);
    assert_eq!(style.margin.top, px(3.0));
    // And remember the ancestors it's still inside, however deep.
    let body = "<div class=side><ul><li><span><b id=t>x</b></span></li></ul></div>";
    assert_eq!(style_with(".side b { width: 5px }", body).width, px(5.0));
}

#[test]
fn importance_and_inline_style() {
    let body = "<div id=t class=box style='width: 1px; height: 1px'>";
    // Inline beats any selector.
    let style = style_with("#t { width: 2px }", body);
    assert_eq!(style.width, px(1.0));
    // !important beats inline.
    let style = style_with(".box { width: 3px !important }", body);
    assert_eq!(style.width, px(3.0));
    // Important inline beats important rules.
    let body = "<div id=t style='width: 1px !important'>";
    let style = style_with("#t { width: 3px !important }", body);
    assert_eq!(style.width, px(1.0));
    // Among important declarations, specificity still counts.
    let style = style_with(
        "#t { width: 4px !important } div { width: 5px !important }",
        "<div id=t>",
    );
    assert_eq!(style.width, px(4.0));
}

#[test]
fn author_rules_beat_user_agent_rules() {
    // The UA gives p a 1em margin; the author's type selector overrides it.
    let style = style_with("p { margin-top: 0 }", "<p id=t>");
    assert_eq!(style.margin.top, px(0.0));
    assert_eq!(style.margin.bottom, px(16.0));
}

#[test]
fn ignores_non_css_style_elements() {
    let html = "<style type=text/plain>#t { width: 1px }</style><div id=t>";
    assert_eq!(style_of(html, "t").width, LengthPercentageAuto::Auto);
}

// Inheritance.

#[test]
fn inherited_properties_flow_down() {
    let css = "#p { color: red; font-family: monospace; font-style: italic; text-align: center; \
               white-space: pre; background-color: blue; margin: 5px; width: 9px }";
    let style = style_with(css, "<div id=p><div><span id=t>");
    assert_eq!(style.color, Color::rgb(255, 0, 0));
    assert_eq!(
        &*style.font_family,
        [FontFamily::Generic(GenericFontFamily::Monospace)]
    );
    assert_eq!(style.font_style, FontStyle::Italic);
    assert_eq!(style.text_align, TextAlign::Center);
    assert_eq!(style.white_space, WhiteSpace::Pre);
    // Non-inherited properties start from their initial values.
    assert_eq!(style.background_color, Color::TRANSPARENT);
    assert_eq!(style.margin.top, px(0.0));
    assert_eq!(style.width, LengthPercentageAuto::Auto);
    assert_eq!(style.display, Display::Inline);
}

#[test]
fn inherit_initial_and_unset() {
    let css = "#p { color: red; background-color: blue; border: 2px solid green; text-align: right } \
               #t { color: initial; background-color: inherit; border-top: inherit; \
                    text-align: unset; display: unset }";
    let style = style_with(css, "<div id=p><p id=t>");
    assert_eq!(style.color, Color::BLACK);
    assert_eq!(style.background_color, Color::rgb(0, 0, 255));
    assert_eq!(style.border.top.width, 2.0);
    assert_eq!(style.border.top.color, Color::rgb(0, 128, 0));
    assert_eq!(style.border.bottom.width, 0.0);
    assert_eq!(style.text_align, TextAlign::Right);
    // unset on a non-inherited property is initial, beating the UA's block.
    assert_eq!(style.display, Display::Inline);
}

#[test]
fn currentcolor_uses_the_elements_color() {
    let css = "#t { border: 1px solid; background-color: currentcolor; color: red }";
    let style = style_with(css, "<div id=t>");
    let red = Color::rgb(255, 0, 0);
    assert_eq!(style.border.top.color, red);
    assert_eq!(style.background_color, red);
    // color: currentcolor is the inherited color.
    let style = style_with(
        "#p { color: blue } #t { color: currentcolor }",
        "<div id=p><p id=t>",
    );
    assert_eq!(style.color, Color::rgb(0, 0, 255));
}

// The user-agent sheet and the Styles map.

#[test]
fn user_agent_defaults() {
    let html = "<!DOCTYPE html><head><title>x</title></head><body>\
                <h1 id=h1>a</h1><ul id=ul><li id=li>b<ul id=ul2></ul></li></ul>\
                <b id=b>c</b><pre id=pre></pre><div hidden id=hidden></div>";
    let document = Document::parse_html(html);
    let styles = compute_styles(&document);
    let get = |id| &styles[document.element_by_id(id).unwrap()];
    assert_eq!(get("h1").font_size, 32.0);
    assert_eq!(get("h1").font_weight, FontWeight::BOLD);
    assert!(approx(get("h1").margin.top.resolve(0.0).unwrap(), 21.44));
    assert_eq!(get("ul").padding.left, LengthPercentage::Px(40.0));
    assert_eq!(get("li").display, Display::ListItem);
    assert_eq!(get("ul2").list_style_type, ListStyleType::Circle);
    assert_eq!(get("ul2").margin.top, px(0.0));
    assert_eq!(get("b").font_weight, FontWeight::BOLD);
    assert_eq!(get("pre").white_space, WhiteSpace::Pre);
    assert_eq!(get("hidden").display, Display::None);

    let head = document
        .children(document.root_element().unwrap())
        .next()
        .unwrap();
    assert_eq!(styles[head].display, Display::None);
    let body = document.body().unwrap();
    assert_eq!(styles[body].margin, Edges::all(px(8.0)));
    assert!(user_agent_stylesheet().len() > 20);
}

#[test]
fn text_nodes_use_their_parents_style() {
    let document = Document::parse_html("<p id=p style='color: red'>hello</p><!-- c -->");
    let styles = compute_styles(&document);
    let p = document.element_by_id("p").unwrap();
    let text = document.children(p).next().unwrap();
    assert!(std::ptr::eq(&styles[text], &styles[p]));
    assert!(styles.get(prism_dom::NodeId::DOCUMENT).is_none());
    let comment = document
        .descendants(prism_dom::NodeId::DOCUMENT)
        .find(|&id| matches!(document.node(id).data, prism_dom::NodeData::Comment(_)))
        .unwrap();
    assert!(styles.get(comment).is_none());
}

// Interactive pseudo-classes.

/// The computed style of every element with an id, for `html` styled with
/// `state` built from the ids `hovered` and `active`.
fn styles_with_state(
    html: &str,
    hovered: Option<&str>,
    active: Option<&str>,
) -> (Document, Styles) {
    let document = Document::parse_html(html);
    let find = |id: Option<&str>| id.map(|id| document.element_by_id(id).expect("no such id"));
    let state = ElementState {
        hovered: find(hovered),
        active: find(active),
    };
    let styles = compute_styles_with_state(&document, state);
    (document, styles)
}

fn color_of(document: &Document, styles: &Styles, id: &str) -> Color {
    styles[document.element_by_id(id).unwrap()].color
}

const HOVER_PAGE: &str = "<!DOCTYPE html><style>\
    :hover { color: red } \
    #inner:active { color: blue } \
    </style><body><div id=outer><p id=mid><span id=inner>x</span><span id=sib>y</span></p></div>";

#[test]
fn hover_matches_the_element_and_its_ancestors() {
    let (document, styles) = styles_with_state(HOVER_PAGE, Some("inner"), None);
    let red = Color::rgb(255, 0, 0);
    for id in ["outer", "mid", "inner"] {
        assert_eq!(color_of(&document, &styles, id), red, "#{id}");
    }
    assert!(styles.depends_on_element_state());
}

#[test]
fn hover_does_not_reach_descendants_or_siblings() {
    let html = "<!DOCTYPE html><style>span:hover { color: red }</style>\
        <p><span id=a><span id=b>x</span></span><span id=c>y</span></p>";
    let (document, styles) = styles_with_state(html, Some("a"), None);
    let red = Color::rgb(255, 0, 0);
    assert_eq!(color_of(&document, &styles, "a"), red);
    // #b inherits red from #a, but doesn't match itself: check with a
    // property that doesn't inherit.
    let html = "<!DOCTYPE html><style>span:hover { background-color: red }</style>\
        <p><span id=a><span id=b>x</span></span><span id=c>y</span></p>";
    let (document, styles) = styles_with_state(html, Some("a"), None);
    let background = |id| styles[document.element_by_id(id).unwrap()].background_color;
    assert_eq!(background("a"), red);
    assert!(background("b").is_transparent());
    assert!(background("c").is_transparent());
}

#[test]
fn active_matches_the_pressed_chain() {
    let (document, styles) = styles_with_state(HOVER_PAGE, Some("inner"), Some("inner"));
    assert_eq!(color_of(&document, &styles, "inner"), Color::rgb(0, 0, 255));
    let (document, styles) = styles_with_state(HOVER_PAGE, None, Some("sib"));
    assert_eq!(color_of(&document, &styles, "inner"), Color::BLACK);
}

#[test]
fn nothing_hovered_matches_no_hover_rules() {
    let (document, styles) = styles_with_state(HOVER_PAGE, None, None);
    assert_eq!(color_of(&document, &styles, "inner"), Color::BLACK);
}

#[test]
fn styles_without_state_rules_say_so() {
    let (_, styles) = styles_with_state("<p id=x>hi", Some("x"), None);
    assert!(!styles.depends_on_element_state());
    // A rule that can't match any element never gets as far as `:hover`.
    let (_, styles) = styles_with_state(
        "<style>blink:hover { color: red }</style><p id=x>hi",
        Some("x"),
        None,
    );
    assert!(!styles.depends_on_element_state());
}

#[test]
fn styles_hold_across_state_changes_no_selector_notices() {
    let html = "<!DOCTYPE html><style>a:hover { color: red } a:hover + b { color: blue }</style>\
        <p id=p1><span id=s>text <a id=a href=x>link</a><b id=b>bold</b></span></p><p id=p2>more";
    let document = Document::parse_html(html);
    let id = |name| document.element_by_id(name);
    let state = |hovered| ElementState {
        hovered: id(hovered),
        active: None,
    };
    let styles = compute_styles_with_state(&document, state("s"));
    // From text to text: no link starts or stops being hovered.
    assert!(styles.hold_for_state(&document, state("s"), state("p2")));
    assert!(styles.hold_for_state(&document, state("s"), ElementState::default()));
    // Onto the link, which changes its color and its sibling's.
    assert!(!styles.hold_for_state(&document, state("s"), state("a")));
    // Pressing changes nothing without `:active` rules.
    let pressed = ElementState {
        active: id("a"),
        ..state("s")
    };
    assert!(styles.hold_for_state(&document, state("s"), pressed));

    // Styles computed with the link hovered hold only while it stays so.
    let hovered = compute_styles_with_state(&document, state("a"));
    assert_eq!(color_of(&document, &hovered, "b"), Color::rgb(0, 0, 255));
    assert!(!hovered.hold_for_state(&document, state("a"), state("p2")));
    assert!(hovered.hold_for_state(&document, state("a"), state("a")));
}

#[test]
fn link_pseudo_classes() {
    let html = "<!DOCTYPE html><style>\
        a { color: black } \
        :link { background-color: lime } \
        :any-link { color: green } \
        :visited { color: red !important } \
        :focus { color: red !important } \
        </style><body><a id=link href=x>x</a><a id=bare>y</a><area id=area href=z>";
    let (document, styles) = styles_with_state(html, None, None);
    let style = |id| &styles[document.element_by_id(id).unwrap()];
    let green = Color::rgb(0, 128, 0);
    assert_eq!(style("link").color, green);
    assert_eq!(style("link").background_color, Color::rgb(0, 255, 0));
    assert_eq!(style("area").color, green);
    assert_eq!(style("bare").color, Color::BLACK);
    assert!(style("bare").background_color.is_transparent());
}

#[test]
fn user_agent_styles_links() {
    let link = style_with("", "<a id=t href=x>x</a>");
    assert_eq!(link.color, Color::rgb(0, 0, 0xee));
    assert!(link.text_decoration_line.underline);
    assert_eq!(link.cursor, Cursor::Pointer);
    let anchor = style_with("", "<a id=t name=x>x</a>");
    assert!(anchor.text_decoration_line.is_none());
    assert_eq!(anchor.cursor, Cursor::Auto);
}

// Text decoration and cursor.

#[test]
fn parses_text_decoration() {
    let style = style_with(
        "#t { color: rgb(1, 2, 3); text-decoration: underline overline dashed }",
        "<p id=t>",
    );
    assert_eq!(
        style.text_decoration_line,
        TextDecorationLine {
            underline: true,
            overline: true,
            line_through: false,
        }
    );
    assert_eq!(style.text_decoration_style, TextDecorationStyle::Dashed);
    // currentcolor, resolved.
    assert_eq!(style.text_decoration_color, Color::rgb(1, 2, 3));

    let style = style_with(
        "#t { text-decoration: line-through red 2px; text-decoration-style: wavy }",
        "<p id=t>",
    );
    assert!(style.text_decoration_line.line_through);
    assert_eq!(style.text_decoration_color, Color::rgb(255, 0, 0));
    assert_eq!(style.text_decoration_style, TextDecorationStyle::Wavy);

    // The shorthand resets parts left out.
    let style = style_with(
        "#t { text-decoration-color: red; text-decoration-style: dotted; text-decoration: none }",
        "<p id=t>",
    );
    assert!(style.text_decoration_line.is_none());
    assert_eq!(style.text_decoration_style, TextDecorationStyle::Solid);
    assert_eq!(style.text_decoration_color, Color::BLACK);

    // Invalid values are dropped.
    for bad in [
        "underline underline",
        "none underline",
        "solid dashed",
        "frob",
    ] {
        let style = style_with(
            &format!("#t {{ text-decoration: underline; text-decoration: {bad} }}"),
            "<p id=t>",
        );
        assert!(style.text_decoration_line.underline, "{bad}");
    }
}

#[test]
fn text_decoration_is_not_inherited() {
    let style = style_with("p { text-decoration: underline }", "<p><span id=t>x</span>");
    assert!(style.text_decoration_line.is_none());
}

#[test]
fn parses_cursor() {
    let cursor = |value: &str| style_with(&format!("#t {{ cursor: {value} }}"), "<p id=t>").cursor;
    assert_eq!(cursor("pointer"), Cursor::Pointer);
    assert_eq!(cursor("TEXT"), Cursor::Text);
    assert_eq!(cursor("not-allowed"), Cursor::NotAllowed);
    assert_eq!(cursor("url(hand.png), pointer"), Cursor::Pointer);
    assert_eq!(cursor("url('a.cur') 4 4, url(b.png), move"), Cursor::Move);
    // A list without a keyword at the end is invalid.
    assert_eq!(cursor("url(hand.png)"), Cursor::Auto);
    assert_eq!(cursor("hand"), Cursor::Auto);
    // Inherited.
    let style = style_with("p { cursor: wait }", "<p><span id=t>x</span>");
    assert_eq!(style.cursor, Cursor::Wait);
}

// Custom properties and var().

#[test]
fn var_substitutes_custom_properties() {
    let style = style_with(
        ":root { --fg: #00f; --gap: 12px } #t { color: var(--fg); margin-left: var(--gap) }",
        "<p id=t>x</p>",
    );
    assert_eq!(style.color, color("#00f").unwrap());
    assert_eq!(style.margin.left, px(12.0));
}

#[test]
fn custom_properties_inherit_and_are_case_sensitive() {
    let style = style_with(
        "body { --Gap: 3px; --gap: 7px } #t { padding-top: var(--gap) }",
        "<div><p id=t>x</p></div>",
    );
    assert_eq!(style.padding.top, LengthPercentage::Px(7.0));
    assert_eq!(style.custom_properties.get("--Gap"), Some("3px"));
}

#[test]
fn var_falls_back_and_missing_values_compute_as_unset() {
    let style = style_with(
        "body { color: #0f0 } #t { color: var(--nope); background-color: var(--nope); \
         margin-top: var(--nope, 4px); margin-bottom: var(--nope, var(--also-nope, 2em)) }",
        "<p id=t style='font-size: 10px'>x</p>",
    );
    // Inherited properties take the parent's value, others their initial one.
    assert_eq!(style.color, color("#0f0").unwrap());
    assert_eq!(style.background_color, Color::TRANSPARENT);
    assert_eq!(style.margin.top, px(4.0));
    assert_eq!(style.margin.bottom, px(20.0));
}

#[test]
fn var_in_shorthands_and_in_custom_properties() {
    let style = style_with(
        ":root { --w: 2px; --style: solid; --line: var(--w) var(--style) red } \
         #t { border: var(--line); padding: 1px var(--w) }",
        "<p id=t>x</p>",
    );
    for side in Side::ALL {
        assert_eq!(style.border.get(side).width, 2.0);
        assert_eq!(style.border.get(side).color, color("red").unwrap());
    }
    assert_eq!(style.padding.top, LengthPercentage::Px(1.0));
    assert_eq!(style.padding.left, LengthPercentage::Px(2.0));
    assert_eq!(style.custom_properties.get("--line"), Some("2px solid red"));
}

#[test]
fn custom_property_cycles_are_invalid() {
    let style = style_with(
        ":root { --a: var(--b); --b: var(--a); --c: 1px } \
         #t { margin-top: var(--a, 5px); margin-left: var(--c) }",
        "<p id=t>x</p>",
    );
    assert_eq!(style.custom_properties.get("--a"), None);
    assert_eq!(style.custom_properties.get("--b"), None);
    assert_eq!(style.margin.top, px(5.0));
    assert_eq!(style.margin.left, px(1.0));
}

#[test]
fn custom_properties_cascade_with_importance_and_keywords() {
    let style = style_with(
        "#t { --x: 1px !important } p { --x: 2px } \
         div { --y: 3px } #t { --y: initial; --z: inherit }",
        "<div style='--z: 9px'><p id=t style='--x: 4px'>x</p></div>",
    );
    assert_eq!(style.custom_properties.get("--x"), Some("1px"));
    assert_eq!(style.custom_properties.get("--y"), None);
    assert_eq!(style.custom_properties.get("--z"), Some("9px"));
}

#[test]
fn var_values_are_reparsed_per_element() {
    // The same declaration gives each element its own value.
    let html = "<!DOCTYPE html><style>p { margin-top: var(--m) }</style>\
                <body><div style='--m: 1px'><p id=a></p></div>\
                <div style='--m: 2px'><p id=b></p></div>";
    assert_eq!(style_of(html, "a").margin.top, px(1.0));
    assert_eq!(style_of(html, "b").margin.top, px(2.0));
}

#[test]
fn invalid_var_results_are_unset() {
    let style = style_with(
        ":root { --c: 12px } #t { color: var(--c); margin-top: 3px; margin-top: var(--c) var(--c) }",
        "<p id=t>x</p>",
    );
    assert_eq!(style.color, Color::BLACK);
    // The last declaration still wins the cascade, then fails to parse.
    assert_eq!(style.margin.top, px(0.0));
}

#[test]
fn vendor_system_font_names_are_system_ui() {
    let style = style_with(
        "#t { font-family: -apple-system, BlinkMacSystemFont, sans-serif }",
        "<p id=t>x</p>",
    );
    assert_eq!(
        &*style.font_family,
        &[
            FontFamily::Generic(GenericFontFamily::SystemUi),
            FontFamily::Generic(GenericFontFamily::SystemUi),
            FontFamily::Generic(GenericFontFamily::SansSerif),
        ]
    );
}

// Media queries.

/// The style of `#t` in a document with `css`, shown on `media`.
fn style_on(media: &Media, css: &str) -> ComputedStyle {
    let document = Document::parse_html(&format!(
        "<!DOCTYPE html><style>{css}</style><body><p id=t>x</p>"
    ));
    let styles = compute_styles_for(&document, media, ElementState::default());
    styles[document.element_by_id("t").unwrap()].clone()
}

fn media(width: f32) -> Media {
    Media {
        width,
        ..Media::default()
    }
}

/// Whether `@media <query>` matches `media`.
fn query(media: &Media, query: &str) -> bool {
    let css = format!("#t {{ margin-top: 0 }} @media {query} {{ #t {{ margin-top: 1px }} }}");
    style_on(media, &css).margin.top == px(1.0)
}

#[test]
fn media_types_and_widths() {
    let wide = media(1024.0);
    let narrow = media(400.0);
    for (q, on_wide, on_narrow) in [
        ("all", true, true),
        ("screen", true, true),
        ("print", false, false),
        ("tv", false, false),
        ("only screen", true, true),
        ("not print", true, true),
        ("not screen", false, false),
        ("(max-width: 480px)", false, true),
        ("(min-width: 720px)", true, false),
        ("screen and (max-width: 480px)", false, true),
        ("only screen and (max-width:480px)", false, true),
        ("not screen and (max-width: 480px)", true, false),
        ("(max-width: 30em)", false, true),
        ("(width: 400px)", false, true),
        ("print, (max-width: 500px)", false, true),
        ("(width >= 600px)", true, false),
        ("(width<600px)", false, true),
        ("(300px < width <= 400px)", false, true),
        ("(1000px > width)", false, true),
        ("(min-width: 300px) and (max-width: 500px)", false, true),
        ("(max-width: 300px) or (min-width: 1000px)", true, false),
        ("not (max-width: 480px)", true, false),
        ("((min-width: 300px) and (max-width: 500px))", false, true),
        ("(orientation: landscape)", true, false),
        ("(min-aspect-ratio: 4/3)", true, false),
        ("(frobs: 2)", false, false),
        ("(min-width: 1px) and (frobs)", false, false),
        // Malformed queries are `not all`.
        ("screen and", false, false),
        (
            "(min-width: 1px) and (max-width: 2000px) or (color)",
            false,
            false,
        ),
        ("garbage!, screen", true, true),
    ] {
        assert_eq!(query(&wide, q), on_wide, "{q} on 1024px");
        assert_eq!(query(&narrow, q), on_narrow, "{q} on 400px");
    }
}

#[test]
fn media_color_scheme_and_resolution() {
    let light = Media::default();
    let dark = Media {
        color_scheme: ColorScheme::Dark,
        resolution: 2.0,
        ..Media::default()
    };
    for (q, on_light, on_dark) in [
        ("(prefers-color-scheme: dark)", false, true),
        ("(prefers-color-scheme: light)", true, false),
        ("only screen and (prefers-color-scheme: dark)", false, true),
        ("(min-resolution: 2dppx)", false, true),
        ("(min-resolution: 192dpi)", false, true),
        ("(min-resolution: 120dpi)", false, true),
        ("(-webkit-min-device-pixel-ratio: 1.25)", false, true),
        ("(min--moz-device-pixel-ratio: 2)", false, true),
        (
            "(-webkit-min-device-pixel-ratio:1.25),(min-resolution:120dpi)",
            false,
            true,
        ),
        ("(color)", true, true),
        ("(monochrome)", false, false),
        ("(hover: hover)", true, true),
        ("(prefers-reduced-motion)", false, false),
        ("(prefers-reduced-motion: no-preference)", true, true),
    ] {
        assert_eq!(query(&light, q), on_light, "{q} on light 1x");
        assert_eq!(query(&dark, q), on_dark, "{q} on dark 2x");
    }
}

#[test]
fn media_rules_keep_their_place_in_the_cascade() {
    let css = "#t { color: red } @media screen { #t { color: green } } p { color: blue }";
    assert_eq!(
        style_on(&Media::default(), css).color,
        color("green").unwrap()
    );
    // Nested `@media` rules need every query to match.
    let nested = "#t { margin-top: 0 } @media (min-width: 500px) { @media (max-width: 600px) { #t { margin-top: 1px } } }";
    assert_eq!(style_on(&media(550.0), nested).margin.top, px(1.0));
    assert_eq!(style_on(&media(700.0), nested).margin.top, px(0.0));
}

#[test]
fn media_dependence_is_tracked() {
    let document = Document::parse_html(
        "<style>@media (max-width: 480px) { p { color: red } } @media print { p { color: blue } }</style><p>x",
    );
    let styles = compute_styles_for(&document, &media(1024.0), ElementState::default());
    assert!(styles.hold_for_media(&media(800.0)));
    assert!(!styles.hold_for_media(&media(400.0)));
    let plain = compute_styles(&Document::parse_html("<p>x"));
    assert!(plain.hold_for_media(&media(10.0)));
}

#[test]
fn supports_rules_apply_when_supported() {
    let css = "@supports (color: red) { #t { margin-top: 1px } } \
               @supports (frob: 1) { #t { margin-left: 1px } } \
               @supports not (frob: 1) { #t { margin-right: 1px } } \
               @supports (display: block) and ((color: x) or (width: 1px)) { #t { margin-bottom: 1px } } \
               @supports selector(p) { #t { padding-top: 1px } } \
               @supports (-webkit-marquee-style:slide) { #t { padding-left: 1px } }";
    let style = style_on(&Media::default(), css);
    assert_eq!(style.margin.top, px(1.0));
    assert_eq!(style.margin.left, px(0.0));
    assert_eq!(style.margin.right, px(1.0));
    assert_eq!(style.margin.bottom, px(1.0));
    assert_eq!(style.padding.top, LengthPercentage::Px(0.0));
    assert_eq!(style.padding.left, LengthPercentage::Px(0.0));
}

// Positioning, visibility, overflow and opacity.

#[test]
fn parses_position_and_insets() {
    let style = style_with(
        "#t { position: absolute; top: 10px; right: 5%; inset-inline: 0; left: -2em; z-index: 3 }",
        "<span id=t style='font-size: 10px'>x</span>",
    );
    assert_eq!(style.position, Position::Absolute);
    assert_eq!(style.inset.top, px(10.0));
    assert_eq!(style.inset.right, LengthPercentageAuto::Percent(0.05));
    assert_eq!(style.inset.bottom, LengthPercentageAuto::Auto);
    assert_eq!(style.inset.left, px(-20.0));
    assert_eq!(style.z_index, Some(3));
    // Absolutely positioned boxes are blocks.
    assert_eq!(style.display, Display::Block);
    let style = style_with(
        "#t { inset: 1px 2px; z-index: auto; z-index: 1.5 }",
        "<p id=t>x</p>",
    );
    assert_eq!(style.inset.right, px(2.0));
    assert_eq!(style.inset.bottom, px(1.0));
    assert_eq!(style.z_index, None);
    assert_eq!(style.position, Position::Static);
}

#[test]
fn visibility_inherits_and_overflow_pairs() {
    let style = style_with(
        "div { visibility: hidden; opacity: 50% } #t { overflow: hidden visible }",
        "<div><p id=t>x</p></div>",
    );
    assert_eq!(style.visibility, Visibility::Hidden);
    assert_eq!(style.opacity, 1.0);
    // Visible can't pair with a clipping value.
    assert_eq!(style.overflow_x, Overflow::Hidden);
    assert_eq!(style.overflow_y, Overflow::Auto);
    assert!(style.clips_overflow());
    let style = style_with("#t { overflow-y: clip; opacity: 2 }", "<p id=t>x</p>");
    assert_eq!(
        (style.overflow_x, style.overflow_y, style.opacity),
        (Overflow::Visible, Overflow::Clip, 1.0)
    );
    let style = style_with(
        "#t { overflow-x: clip; overflow-y: scroll }",
        "<p id=t>x</p>",
    );
    assert_eq!(style.overflow_x, Overflow::Hidden);
}

#[test]
fn anonymous_styles_inherit_only_inherited_properties() {
    let parent = style_with(
        "#t { color: red; position: relative; overflow: hidden; visibility: hidden; margin: 3px }",
        "<p id=t>x</p>",
    );
    let anonymous = ComputedStyle::inherited_from(&parent);
    assert_eq!(anonymous.color, parent.color);
    assert_eq!(anonymous.visibility, Visibility::Hidden);
    assert_eq!(anonymous.position, Position::Static);
    assert_eq!(anonymous.overflow_x, Overflow::Visible);
    assert_eq!(anonymous.margin.top, px(0.0));
}

// Inline-block, vertical-align, text-indent and spacing.

#[test]
fn parses_inline_block_and_its_relatives() {
    for (value, display) in [
        ("inline-block", Display::InlineBlock),
        ("inline-flex", Display::InlineFlex),
        ("inline-table", Display::InlineBlock),
        ("inline", Display::Inline),
    ] {
        let style = style_with(&format!("#t {{ display: {value} }}"), "<p id=t>x</p>");
        assert_eq!(style.display, display, "{value}");
    }
    let style = style_with(
        "#t { display: inline-block; position: fixed }",
        "<p id=t>x</p>",
    );
    assert_eq!(style.display, Display::Block);
}

#[test]
fn parses_vertical_align_and_text_spacing() {
    let style = style_with(
        "#t { vertical-align: middle; text-indent: -1em; word-spacing: -4px; letter-spacing: 0.1em }",
        "<p id=t style='font-size: 20px'>x</p>",
    );
    assert_eq!(style.vertical_align, VerticalAlign::Middle);
    assert_eq!(style.text_indent, LengthPercentage::Px(-20.0));
    assert_eq!(style.word_spacing, -4.0);
    assert_eq!(style.letter_spacing, 2.0);
    let style = style_with(
        "div { text-indent: 10%; word-spacing: 3px } #t { vertical-align: 50%; line-height: 30px }",
        "<div><span id=t>x</span></div>",
    );
    assert_eq!(style.vertical_align, VerticalAlign::Length(15.0));
    // Inherited.
    assert_eq!(style.text_indent, LengthPercentage::Percent(0.1));
    assert_eq!(style.word_spacing, 3.0);
    let style = style_with(
        "#t { vertical-align: -2px; word-spacing: normal }",
        "<b id=t>x</b>",
    );
    assert_eq!(
        (style.vertical_align, style.word_spacing),
        (VerticalAlign::Length(-2.0), 0.0)
    );
}

// calc(), box-sizing and min/max sizes.

#[test]
fn computes_calc() {
    let style = style_with(
        "#t { width: calc(100% - 20px); margin-left: calc(2em + 3px); padding-top: calc((1rem + 2px) * 2);
              height: calc(50% / 2 + 1em); margin-right: -webkit-calc(10px * -1);
              border-top: calc(1px + 1px) solid; font-size: calc(10px + 0.5em) }",
        "<p id=t>x</p>",
    );
    assert_eq!(
        style.width,
        LengthPercentageAuto::Calc {
            px: -20.0,
            percent: 1.0
        }
    );
    assert_eq!(style.width.resolve(200.0), Some(180.0));
    // font-size: 10px + half the parent's 16px.
    assert_eq!(style.font_size, 18.0);
    assert_eq!(style.margin.left, px(39.0));
    assert_eq!(style.padding.top, LengthPercentage::Px(36.0));
    assert_eq!(style.height.resolve(100.0), Some(25.0 + 18.0));
    assert_eq!(style.margin.right, px(-10.0));
    assert_eq!(style.border.top.width, 2.0);
}

#[test]
fn calc_min_max_clamp_and_errors() {
    let style = style_with(
        "#t { margin-top: min(10px, 2px, 5px); margin-bottom: max(1px, calc(2px * 3));
              margin-left: clamp(4px, 100px, 8px); margin-right: 7px; margin-right: calc(1px + 2);
              padding-left: 3px; padding-left: calc(10px +5px); width: calc(10px - 50%) }",
        "<p id=t>x</p>",
    );
    assert_eq!(style.margin.top, px(2.0));
    assert_eq!(style.margin.bottom, px(6.0));
    assert_eq!(style.margin.left, px(8.0));
    // Adding a number to a length, and `+` without spaces, are invalid.
    assert_eq!(style.margin.right, px(7.0));
    assert_eq!(style.padding.left, LengthPercentage::Px(3.0));
    assert_eq!(style.width.resolve(100.0), Some(-40.0));
}

#[test]
fn parses_box_sizing_and_limits() {
    let style = style_with(
        "#t { box-sizing: border-box; min-width: 10%; max-width: calc(100% - 1px); min-height: 2em;
              max-height: none }",
        "<p id=t style='font-size: 10px'>x</p>",
    );
    assert_eq!(style.box_sizing, BoxSizing::BorderBox);
    assert_eq!(style.min_width, LengthPercentageAuto::Percent(0.1));
    assert_eq!(style.max_width.resolve(100.0), Some(99.0));
    assert_eq!(style.min_height, px(20.0));
    assert_eq!(style.max_height, LengthPercentageAuto::Auto);
    let style = style_with(
        "#t { min-width: auto; max-width: max-content; max-height: auto; min-height: -1px }",
        "<p id=t>x</p>",
    );
    assert_eq!(style.min_width, LengthPercentageAuto::Auto);
    assert_eq!(style.max_width, LengthPercentageAuto::Auto);
    assert_eq!(style.min_height, LengthPercentageAuto::Auto);
}

#[test]
fn image_size_attributes_are_presentational_hints() {
    let html = "<!DOCTYPE html><style>.w { width: 7px } * { height: 3px }</style><body>\
                <img id=a width=200 height='183.5px'><img id=b width='50%' height=0 class=w>\
                <img id=c width=x height=' 12abc'><p id=d width=99>p</p>\
                <img id=e width=20 style='width: 9px'>";
    let get = |id| style_of(html, id);
    assert_eq!(get("a").width, px(200.0));
    // The universal rule beats the hint: author rules always win.
    assert_eq!(get("a").height, px(3.0));
    assert_eq!(get("b").width, px(7.0));
    assert_eq!(get("c").width, LengthPercentageAuto::Auto);
    assert_eq!(get("c").height, px(3.0));
    assert_eq!(get("d").width, LengthPercentageAuto::Auto);
    assert_eq!(get("e").width, px(9.0));
    let html =
        "<img id=a width=200 height='183.5px'><img id=b width='50%'><img id=c height=' 12abc'>";
    assert_eq!(style_of(html, "a").height, px(183.5));
    assert_eq!(
        style_of(html, "b").width,
        LengthPercentageAuto::Percent(0.5)
    );
    assert_eq!(style_of(html, "c").height, px(12.0));
}

// Backgrounds.

fn background_style(css: &str) -> ComputedStyle {
    let mut document = Document::parse_html(&format!(
        "<!DOCTYPE html><style>{css}</style><body><p id=t>x</p>"
    ));
    document.url = prism_dom::Url::parse("https://example.com/dir/page.html").ok();
    let styles = compute_styles(&document);
    styles[document.element_by_id("t").unwrap()].clone()
}

#[test]
fn parses_background_images_and_resolves_urls() {
    let style = background_style(
        "#t { background-image: linear-gradient(transparent,transparent), url(img/sprite.svg) }",
    );
    assert_eq!(style.background_image.len(), 2);
    assert!(matches!(
        style.background_image[0],
        BackgroundImage::LinearGradient(_)
    ));
    assert_eq!(
        style.background_image[1].url().map(|u| u.as_str()),
        Some("https://example.com/dir/img/sprite.svg")
    );
    let style = background_style(
        "#t { background-image: url('/a b.png'); background-image: radial-gradient(red, blue) }",
    );
    // An unsupported image drops the declaration, leaving the one before.
    assert_eq!(
        style.background_image[0].url().map(|u| u.as_str()),
        Some("https://example.com/a%20b.png")
    );
}

#[test]
fn parses_gradients() {
    let style = background_style(
        "#t { color: #00f; background-image: linear-gradient(to bottom right, red 10%, currentcolor) }",
    );
    let BackgroundImage::LinearGradient(gradient) = &style.background_image[0] else {
        panic!("not a gradient");
    };
    assert_eq!(
        gradient.direction,
        GradientDirection::Corner {
            right: true,
            bottom: true
        }
    );
    assert_eq!(
        gradient.stops[0].position,
        Some(LengthPercentage::Percent(0.1))
    );
    assert_eq!(gradient.stops[1].color, color("#00f").unwrap());
    let style = background_style("#t { background-image: linear-gradient(0.25turn, red, blue) }");
    let BackgroundImage::LinearGradient(gradient) = &style.background_image[0] else {
        panic!("not a gradient");
    };
    assert_eq!(gradient.direction, GradientDirection::Angle(90.0));
}

#[test]
fn parses_background_positions() {
    let position = |value: &str| {
        let style = background_style(&format!("#t {{ background-position: {value} }}"));
        style.background_position[0]
    };
    let lp = |x: f32| LengthPercentage::Percent(x);
    assert_eq!(
        position("0 -126px"),
        BackgroundPosition {
            x: LengthPercentage::Px(0.0),
            y: LengthPercentage::Px(-126.0)
        }
    );
    assert_eq!(
        position("center"),
        BackgroundPosition {
            x: lp(0.5),
            y: lp(0.5)
        }
    );
    assert_eq!(
        position("top"),
        BackgroundPosition {
            x: lp(0.5),
            y: lp(0.0)
        }
    );
    assert_eq!(
        position("bottom left"),
        BackgroundPosition {
            x: lp(0.0),
            y: lp(1.0)
        }
    );
    assert_eq!(
        position("right 10px top 20%").x,
        LengthPercentage::Calc {
            px: -10.0,
            percent: 1.0
        }
    );
    assert_eq!(position("right 10px top 20%").y, lp(0.2));
    assert_eq!(
        position("25% 75%"),
        BackgroundPosition {
            x: lp(0.25),
            y: lp(0.75)
        }
    );
}

#[test]
fn background_shorthand_sets_every_layer_part() {
    let style = background_style(
        "#t { background-size: 3px; background: url(a.png) no-repeat 10px 20px / 30px auto, #fff }",
    );
    assert_eq!(style.background_color, Color::rgb(255, 255, 255));
    assert_eq!(style.background_image.len(), 2);
    assert_eq!(
        style.background_repeat[0],
        BackgroundRepeat {
            x: Repeat::NoRepeat,
            y: Repeat::NoRepeat
        }
    );
    assert_eq!(
        style.background_size[0],
        BackgroundSize::Explicit {
            width: px(30.0),
            height: LengthPercentageAuto::Auto
        }
    );
    // The second layer's parts reset.
    assert_eq!(style.background_size[1], BackgroundSize::default());
    let style = background_style("#t { background: red, blue }");
    // A color in a layer other than the last makes the declaration invalid.
    assert_eq!(style.background_color, Color::TRANSPARENT);
    let style = background_style(
        "#t { background-image: url(a.png); background: transparent; background-size: cover }",
    );
    assert_eq!(style.background_image[0], BackgroundImage::None);
    assert_eq!(style.background_size[0], BackgroundSize::Cover);
}

#[test]
fn background_layers_repeat_shorter_lists() {
    let style = background_style(
        "#t { background-image: url(a.png), url(b.png), url(c.png); background-repeat: repeat-x, no-repeat }",
    );
    let repeats: Vec<_> = style.background_layers().map(|(_, _, _, r)| r.x).collect();
    assert_eq!(repeats, [Repeat::Repeat, Repeat::NoRepeat, Repeat::Repeat]);
}

#[test]
fn form_controls_get_user_agent_styles() {
    let html = "<input id=text><input id=hidden type=HIDDEN><input id=submit type=submit>\
                <button id=button>b</button><select id=select style='-webkit-appearance: none'></select>\
                <input id=check type=checkbox>";
    let get = |id| style_of(html, id);
    assert_eq!(get("text").display, Display::InlineBlock);
    assert_eq!(get("text").font_size, 13.333);
    assert_eq!(get("text").border.top.width, 1.0);
    assert_eq!(get("hidden").display, Display::None);
    assert_eq!(get("submit").text_align, TextAlign::Center);
    assert_eq!(get("button").background_color, Color::rgb(0xef, 0xef, 0xef));
    assert_eq!(get("select").appearance, Appearance::None);
    assert_eq!(get("text").appearance, Appearance::Auto);
    assert_eq!(get("check").width, px(13.0));
}

#[test]
fn closed_dialogs_are_hidden() {
    let html = "<dialog id=closed>x</dialog><dialog id=open open>y</dialog>";
    assert_eq!(style_of(html, "closed").display, Display::None);
    assert_eq!(style_of(html, "open").display, Display::Block);
    assert_eq!(style_of(html, "open").position, Position::Absolute);
}

// Pseudo-elements.

#[test]
fn computes_before_and_after_styles() {
    let html = "<!DOCTYPE html><style>
        p { color: red }
        #t::before { content: '[' open-quote; font-weight: bold }
        #t:after { content: counter(x) '\u{2022}' / 'bullet'; display: inline-block }
        #none::before { content: none } #none::after { color: blue }
        .clearfix::after { content: ' '; display: table; clear: both }
        #hidden::before { content: 'x'; display: none }
        </style><body><p id=t>x</p><p id=none>y</p><div id=c class=clearfix></div><p id=hidden>z</p>";
    let document = Document::parse_html(html);
    let styles = compute_styles(&document);
    let id = |name| document.element_by_id(name).unwrap();
    let before = styles.pseudo(id("t"), PseudoElement::Before).unwrap();
    assert_eq!(before.content.as_deref(), Some("[\u{201c}"));
    assert_eq!(before.font_weight, FontWeight::BOLD);
    // Inherits from its element.
    assert_eq!(before.color, Color::rgb(255, 0, 0));
    let after = styles.pseudo(id("t"), PseudoElement::After).unwrap();
    assert_eq!(after.content.as_deref(), Some("\u{2022}"));
    assert_eq!(after.display, Display::InlineBlock);
    // No content, no pseudo-element.
    assert!(styles.pseudo(id("none"), PseudoElement::Before).is_none());
    assert!(styles.pseudo(id("none"), PseudoElement::After).is_none());
    let clearfix = styles.pseudo(id("c"), PseudoElement::After).unwrap();
    assert_eq!(
        (clearfix.display, clearfix.clear),
        (Display::Block, Clear::Both)
    );
    assert!(styles.pseudo(id("hidden"), PseudoElement::Before).is_none());
    // The element itself isn't styled by pseudo-element rules.
    assert_eq!(styles[id("t")].font_weight, FontWeight::NORMAL);
}

#[test]
fn parses_columns() {
    let style = style_with(
        "#t { -webkit-column-width: 11.2rem; column-width: 11.2rem; column-gap: 2em }",
        "<ul id=t style='font-size: 10px'></ul>",
    );
    assert_eq!(style.column_width, px(179.2));
    assert_eq!(style.column_count, None);
    assert_eq!(style.column_gap, px(20.0));
    assert!(style.is_multicol());
    let style = style_with(
        "#t { columns: 3 auto; column-gap: normal }",
        "<p id=t>x</p>",
    );
    assert_eq!(
        (style.column_width, style.column_count),
        (LengthPercentageAuto::Auto, Some(3))
    );
    assert_eq!(style.column_gap, LengthPercentageAuto::Auto);
    let style = style_with("#t { columns: 100px; column-count: 0 }", "<p id=t>x</p>");
    assert_eq!((style.column_width, style.column_count), (px(100.0), None));
    assert!(!style_with("", "<p id=t>x</p>").is_multicol());
}

#[test]
fn parses_border_radius() {
    let r = |x, y| CornerRadius { x, y };
    let px = LengthPercentage::Px;
    let style = style_with(
        "#t { border-radius: 4px 50% / 1em }",
        "<p id=t style='font-size: 10px'>x</p>",
    );
    assert_eq!(
        style.border_radius,
        [
            r(px(4.0), px(10.0)),
            r(LengthPercentage::Percent(0.5), px(10.0)),
            r(px(4.0), px(10.0)),
            r(LengthPercentage::Percent(0.5), px(10.0)),
        ]
    );
    // Longhands, with one radius or two, and the -webkit- alias.
    let style = style_with(
        "#t { -webkit-border-radius: 1px 2px 3px; border-top-left-radius: 5px 6px; border-bottom-left-radius: 0 }",
        "<p id=t>x</p>",
    );
    assert_eq!(
        style.border_radius,
        [
            r(px(5.0), px(6.0)),
            r(px(2.0), px(2.0)),
            r(px(3.0), px(3.0)),
            r(px(0.0), px(0.0)),
        ]
    );
    assert!(style.border_radius[3].is_zero());
    // Negative radii and too many values are invalid.
    for css in [
        "#t { border-radius: -1px }",
        "#t { border-radius: 1px 2px 3px 4px 5px }",
        "#t { border-radius: 1px / }",
    ] {
        assert!(
            style_with(css, "<p id=t>x</p>")
                .border_radius
                .iter()
                .all(CornerRadius::is_zero),
            "{css}"
        );
    }
}

#[test]
fn parses_box_shadow() {
    let shadow = |inset, offset_x, offset_y, blur, spread, color| BoxShadow {
        inset,
        offset_x,
        offset_y,
        blur,
        spread,
        color,
    };
    let style = style_with(
        "#t { color: blue; box-shadow: 0 4px 4px 0 rgba(0,0,0,0.5), inset 0 0 0 1px, red 1em -2px }",
        "<p id=t style='font-size: 10px'>x</p>",
    );
    assert_eq!(
        &*style.box_shadow,
        [
            shadow(false, 0.0, 4.0, 4.0, 0.0, Color::rgba(0, 0, 0, 128)),
            shadow(true, 0.0, 0.0, 0.0, 1.0, Color::rgb(0, 0, 255)),
            shadow(false, 10.0, -2.0, 0.0, 0.0, Color::rgb(255, 0, 0)),
        ]
    );
    // `none`, and invalid lists, which leave the shadows as they were.
    for css in [
        "#t { box-shadow: none }",
        "#t { box-shadow: 1px }",
        "#t { box-shadow: 1px 1px -1px }",
        "#t { box-shadow: 1px 1px, }",
        "#t { box-shadow: inset inset 1px 1px }",
        "#t { box-shadow: 1px 1px 1px 1px 1px }",
    ] {
        assert!(
            style_with(css, "<p id=t>x</p>").box_shadow.is_empty(),
            "{css}"
        );
    }
    // The -webkit- alias.
    let style = style_with("#t { -webkit-box-shadow: 2px 2px }", "<p id=t>x</p>");
    assert_eq!(style.box_shadow.len(), 1);
}

#[test]
fn parses_filters() {
    use FilterFunction as F;
    let filter = |css: &str| style_with(css, "<p id=t>x</p>").filter;
    assert_eq!(
        &*filter(
            "#t { filter: invert(100%) opacity(.5) brightness(1.5) hue-rotate(0.5turn) grayscale() }"
        ),
        [
            F::Invert(1.0),
            F::Opacity(0.5),
            F::Brightness(1.5),
            F::HueRotate(180.0),
            F::Grayscale(1.0),
        ]
    );
    // Amounts past 100% are clamped where they mean nothing more.
    assert_eq!(
        &*filter("#t { -webkit-filter: invert(3) }"),
        [F::Invert(1.0)]
    );
    // Functions Prism doesn't draw still parse, so they win the cascade as
    // they would elsewhere.
    assert_eq!(
        &*filter(
            "#t { filter: url('data:image/svg+xml,<svg></svg>#f') blur(2px) drop-shadow(0 0 2px red) }"
        ),
        [F::Unsupported; 3]
    );
    // Wikipedia's dark-mode logo: the url() is overridden by invert().
    assert_eq!(
        &*filter("#t { filter: url(x.svg#f); -webkit-filter: invert(100%); filter: invert(100%) }"),
        [F::Invert(1.0)]
    );
    for css in [
        "#t { filter: none }",
        "#t { filter: invert(-1) }",
        "#t { filter: bogus(1) }",
        "#t { filter: invert(1) 2 }",
        "#t { filter: hue-rotate(10px) }",
    ] {
        assert!(filter(css).is_empty(), "{css}");
    }
}

#[test]
fn links_and_imports_cascade_in_document_order() {
    use std::collections::HashMap;
    use std::sync::Arc;
    let url = |path: &str| prism_dom::Url::parse(&format!("https://example.com/{path}")).unwrap();
    let mut document = Document::parse_html(
        "<link rel=stylesheet href=css/a.css>\
         <style>#t { color: green }</style>\
         <link rel='Stylesheet' href=css/b.css media='(min-width: 600px)'>\
         <link rel='alternate stylesheet' href=alt.css>\
         <link rel=stylesheet href=other.txt type=text/plain>\
         <link rel=icon href=icon.png>\
         <p id=t>x</p><p id=u>y</p>",
    );
    document.url = Some(url("page.html"));
    let sheet = |css: &str, at: &str| Arc::new(Stylesheet::parse_at(css, Some(&url(at))));
    let mut loaded: HashMap<prism_dom::Url, Arc<Stylesheet>> = HashMap::new();
    let collect = |loaded: &HashMap<_, Arc<Stylesheet>>| {
        AuthorSheets::collect(&document, &|u| loaded.get(u).cloned())
    };

    // Nothing loaded: both linked sheets are missing.
    let sheets = collect(&loaded);
    assert_eq!(sheets.missing(), [url("css/a.css"), url("css/b.css")]);
    assert_eq!(sheets.len(), 1);

    loaded.insert(
        url("css/a.css"),
        sheet(
            "@charset \"utf-8\"; @import url(base.css) screen; @import 'nope.css' supports(display: nonsense);\
             #t { color: red; background-image: url(img/a.png) } #u { color: red }",
            "css/a.css",
        ),
    );
    loaded.insert(url("css/b.css"), sheet("#u { color: blue }", "css/b.css"));
    let sheets = collect(&loaded);
    // a.css's import is found once a.css has loaded.
    assert_eq!(sheets.missing(), [url("css/base.css")]);
    loaded.insert(
        url("css/base.css"),
        // An import cycle is cut.
        sheet(
            "@import 'a.css'; @import 'empty.css'; #u { font-weight: bold }",
            "css/base.css",
        ),
    );
    loaded.insert(
        url("css/empty.css"),
        sheet("#t { font-style: italic }", "css/empty.css"),
    );
    let sheets = collect(&loaded);
    assert!(sheets.missing().is_empty());
    assert_eq!(sheets.len(), 5);

    let style = |sheets: &AuthorSheets, width: f32, id: &str| {
        let media = Media {
            width,
            ..Media::default()
        };
        let styles = compute_styles_with(&document, sheets, &media, ElementState::default());
        styles[document.element_by_id(id).unwrap()].clone()
    };
    // The <style> comes after a.css, so wins.
    let t = style(&sheets, 800.0, "t");
    assert_eq!(t.color, Color::rgb(0, 128, 0));
    // URLs resolve against the sheet they're in.
    assert_eq!(
        t.background_image[0].url().unwrap().as_str(),
        "https://example.com/css/img/a.png"
    );
    // b.css applies only where its media attribute matches.
    assert_eq!(style(&sheets, 800.0, "u").color, Color::rgb(0, 0, 255));
    assert_eq!(style(&sheets, 400.0, "u").color, Color::rgb(255, 0, 0));
    assert_eq!(style(&sheets, 400.0, "u").font_weight, FontWeight::BOLD);
    // An import without media applies everywhere.
    assert_eq!(style(&sheets, 400.0, "t").font_style, FontStyle::Italic);

    // Imports after other rules, and in groups, are ignored.
    let late = Stylesheet::parse_at(
        "p {} @import 'x.css'; @media all { @import 'y.css'; }",
        Some(&url("s.css")),
    );
    assert!(late.imports().is_empty());
}

#[test]
fn parses_flex_properties() {
    let style = style_with(
        "#t { display: -webkit-flex; flex-flow: column wrap-reverse; justify-content: safe space-between;
              align-items: first baseline; align-content: center; gap: 1em 4px }",
        "<div id=t style='font-size: 10px'></div>",
    );
    assert_eq!(style.display, Display::Flex);
    assert!(style.is_flex_container());
    assert_eq!(style.flex_direction, FlexDirection::Column);
    assert_eq!(style.flex_wrap, FlexWrap::WrapReverse);
    assert_eq!(style.justify_content, Align::SpaceBetween);
    assert_eq!(style.align_items, Align::Baseline);
    assert_eq!(style.align_content, Align::Center);
    assert_eq!(style.row_gap, px(10.0));
    assert_eq!(style.column_gap, px(4.0));
    assert_eq!(style.align_self, Align::Auto);

    let flex = |css: &str| {
        let style = style_with(&format!("#t {{ {css} }}"), "<div id=t></div>");
        (style.flex_grow, style.flex_shrink, style.flex_basis)
    };
    let size = |v| FlexBasis::Size(v);
    assert_eq!(flex(""), (0.0, 1.0, size(LengthPercentageAuto::Auto)));
    assert_eq!(
        flex("flex: 1"),
        (1.0, 1.0, size(LengthPercentageAuto::Percent(0.0)))
    );
    assert_eq!(
        flex("flex: none"),
        (0.0, 0.0, size(LengthPercentageAuto::Auto))
    );
    assert_eq!(
        flex("flex: auto"),
        (1.0, 1.0, size(LengthPercentageAuto::Auto))
    );
    assert_eq!(flex("flex: 2 3 10px"), (2.0, 3.0, size(px(10.0))));
    assert_eq!(
        flex("flex: 30% 2"),
        (2.0, 1.0, size(LengthPercentageAuto::Percent(0.3)))
    );
    assert_eq!(flex("-webkit-flex: 1 0 0"), (1.0, 0.0, size(px(0.0))));
    assert_eq!(flex("flex: content"), (1.0, 1.0, FlexBasis::Content));
    assert_eq!(
        flex("flex-grow: 2; flex-shrink: 0; -webkit-flex-basis: 5px"),
        (2.0, 0.0, size(px(5.0)))
    );
    for invalid in [
        "flex: -1",
        "flex: 1 2 3 4",
        "flex-basis: -2px",
        "flex: 1 1 auto auto",
    ] {
        assert_eq!(
            flex(invalid),
            (0.0, 1.0, size(LengthPercentageAuto::Auto)),
            "{invalid}"
        );
    }
    let style = style_with(
        "#t { align-self: self-end; order: -2; justify-content: left }",
        "<div id=t></div>",
    );
    assert_eq!((style.align_self, style.order), (Align::SelfEnd, -2));
    assert_eq!(style.justify_content, Align::Left);
    // Keywords a property doesn't take are invalid.
    let style = style_with(
        "#t { align-items: space-between; justify-content: baseline; align-self: left }",
        "<div id=t></div>",
    );
    assert_eq!(
        (style.align_items, style.justify_content, style.align_self),
        (Align::Normal, Align::Normal, Align::Auto)
    );
}

#[test]
fn flex_items_are_blockified() {
    let document = Document::parse_html(
        "<div id=f style='display: inline-flex'><span id=s>a</span><b id=b style='display: inline-flex; float: left'>b</b></div>\
         <p><span id=plain>c</span></p>",
    );
    let styles = compute_styles(&document);
    let get = |id| &styles[document.element_by_id(id).unwrap()];
    assert_eq!(get("f").display, Display::InlineFlex);
    assert_eq!(get("s").display, Display::Block);
    assert_eq!(get("b").display, Display::Flex);
    assert_eq!(get("b").float, Float::None);
    assert_eq!(get("plain").display, Display::Inline);
}

#[test]
fn parses_text_overflow() {
    let overflow = |css: &str| style_with(css, "<p id=t>x</p>").text_overflow;
    assert_eq!(overflow(""), TextOverflow::Clip);
    assert_eq!(
        overflow("#t { text-overflow: ellipsis }"),
        TextOverflow::Ellipsis
    );
    assert_eq!(
        overflow("#t { text-overflow: clip ellipsis }"),
        TextOverflow::Ellipsis
    );
    assert_eq!(
        overflow("#t { text-overflow: ellipsis clip }"),
        TextOverflow::Clip
    );
    assert_eq!(overflow("#t { text-overflow: fade }"), TextOverflow::Clip);
}
