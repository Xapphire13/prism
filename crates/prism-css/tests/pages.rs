//! Loads the pages in `test-pages/` and checks computed styles on key
//! elements, picked by id.

use prism_css::*;
use prism_dom::Document;

struct Page {
    document: Document,
    styles: Styles,
}

impl Page {
    fn load(name: &str) -> Self {
        let path = format!("{}/../../test-pages/{name}", env!("CARGO_MANIFEST_DIR"));
        let html = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let document = Document::parse_html(&html);
        let styles = compute_styles(&document);
        Self { document, styles }
    }

    fn get(&self, id: &str) -> &ComputedStyle {
        let node = self
            .document
            .element_by_id(id)
            .unwrap_or_else(|| panic!("no element #{id}"));
        &self.styles[node]
    }

    fn ids_with_class(&self, class: &str) -> Vec<String> {
        self.document
            .descendants(prism_dom::NodeId::DOCUMENT)
            .filter_map(|id| self.document.node(id).as_element())
            .filter(|element| element.classes().any(|c| c == class))
            .map(|element| element.id().expect("checks have ids").to_owned())
            .collect()
    }
}

const GREEN: Color = Color::rgb(0x2e, 0x7d, 0x32);
const RED: Color = Color::rgb(0xc6, 0x28, 0x28);

fn px(value: f32) -> LengthPercentageAuto {
    LengthPercentageAuto::Px(value)
}

fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// Pages where every `.check` bar must come out green.
fn assert_all_checks_green(page: &Page) {
    let checks = page.ids_with_class("check");
    assert!(!checks.is_empty());
    for id in checks {
        assert_eq!(page.get(&id).background_color, GREEN, "#{id} isn't green");
    }
}

#[test]
fn selectors() {
    let page = Page::load("selectors.html");
    assert_all_checks_green(&page);
    assert_eq!(page.get("t-type").color, Color::rgb(0x22, 0x22, 0x22));
    assert_eq!(
        page.get("t-universal").border.top.color,
        Color::rgb(0x88, 0x88, 0x88)
    );
    assert_eq!(page.get("t-descendant").color, GREEN);
    assert_eq!(page.get("t-child").color, GREEN);
    assert_eq!(page.get("t-grandchild").color, RED);
    assert_eq!(page.get("t-marker").background_color, Color::TRANSPARENT);
}

#[test]
fn robustness() {
    let page = Page::load("robustness.html");
    assert_all_checks_green(&page);
    assert_eq!(
        page.get("t-bad-value").padding.top,
        LengthPercentage::Px(6.0)
    );
    assert_eq!(page.get("t-bad-unit").margin.left, px(0.0));
}

#[test]
fn inheritance() {
    let page = Page::load("inheritance.html");
    let teal = Color::rgb(0x00, 0x69, 0x5c);
    let mono = [
        FontFamily::Named("Courier New".into()),
        FontFamily::Generic(GenericFontFamily::Monospace),
    ];

    let inherits = page.get("inherits");
    assert_eq!(inherits.color, teal);
    assert_eq!(&*inherits.font_family, mono);
    assert_eq!(inherits.font_style, FontStyle::Italic);
    assert_eq!(inherits.font_weight, FontWeight::BOLD);
    assert_eq!(inherits.line_height, LineHeight::Px(24.0));
    assert_eq!(inherits.text_align, TextAlign::Center);
    assert_eq!(inherits.border.top.width, 0.0);
    assert_eq!(inherits.background_color, Color::TRANSPARENT);
    assert_eq!(inherits.width, LengthPercentageAuto::Auto);
    assert_eq!(inherits.padding.top, LengthPercentage::Px(0.0));

    assert_eq!(page.get("initial-color").color, Color::BLACK);

    let plain = page.get("plain");
    assert_eq!(plain.font_style, FontStyle::Normal);
    assert_eq!(plain.font_weight, FontWeight::NORMAL);
    assert_eq!(plain.text_align, TextAlign::Left);
    assert_eq!(plain.color, teal);

    let forced = page.get("inherit-border");
    assert_eq!(
        forced.border.left,
        BorderSide {
            width: 3.0,
            style: BorderStyle::Solid,
            color: teal
        }
    );
    assert_eq!(forced.background_color, Color::rgb(0xe0, 0xf2, 0xf1));

    assert_eq!(&*page.get("deep").font_family, mono);

    let outside = page.get("outside");
    assert_eq!(outside.color, Color::rgb(0x1a, 0x23, 0x7e));
    assert_eq!(outside.font_style, FontStyle::Normal);
    assert_eq!(outside.text_align, TextAlign::Left);
}

#[test]
fn box_model() {
    let page = Page::load("box-model.html");
    assert_eq!(
        page.get("margins").margin,
        Edges {
            top: px(10.0),
            right: px(20.0),
            bottom: px(30.0),
            left: px(40.0)
        }
    );
    let lp = LengthPercentage::Px;
    assert_eq!(
        page.get("padding").padding,
        Edges {
            top: lp(5.0),
            right: lp(15.0),
            bottom: lp(5.0),
            left: lp(15.0)
        }
    );
    assert_eq!(page.get("padding-one").padding, Edges::all(lp(12.0)));
    assert_eq!(page.get("padding-three").padding.left, lp(8.0));
    assert_eq!(page.get("padding-three").padding.bottom, lp(16.0));

    let sides = page.get("sides").border;
    assert_eq!(
        sides.top,
        BorderSide {
            width: 4.0,
            style: BorderStyle::Solid,
            color: Color::rgb(0xe6, 0x51, 0x00)
        }
    );
    assert_eq!(sides.right.style, BorderStyle::Dashed);
    assert_eq!(sides.bottom.style, BorderStyle::Double);
    assert_eq!(sides.bottom.width, 6.0);
    assert_eq!(sides.left.style, BorderStyle::Dotted);
    assert_eq!(sides.left.width, 8.0);

    let longhands = page.get("longhands").border;
    assert_eq!(
        Side::ALL.map(|s| longhands.get(s).width),
        [1.0, 2.0, 3.0, 4.0]
    );
    assert_eq!(longhands.left.color, Color::rgb(255, 165, 0));

    assert_eq!(
        page.get("no-style").border,
        Edges::all(BorderSide {
            width: 0.0,
            style: BorderStyle::None,
            color: Color::BLACK,
        })
    );
    assert_eq!(page.get("thick").border.top.width, 5.0);

    let fixed = page.get("fixed");
    assert_eq!((fixed.width, fixed.height), (px(200.0), px(60.0)));
    assert_eq!(
        page.get("percent").width,
        LengthPercentageAuto::Percent(0.5)
    );
    let centered = page.get("auto-margin").margin;
    assert!(centered.left.is_auto() && centered.right.is_auto());
    assert_eq!(
        page.get("nest-3").background_color,
        Color::rgb(0xb0, 0xbe, 0xc5)
    );
    assert_eq!(page.get("nest-3").border.top.width, 1.0);
}

#[test]
fn typography() {
    let page = Page::load("typography.html");
    let size = |id| page.get(id).font_size;
    assert_eq!(size("title"), 32.0);
    assert_eq!(size("px"), 20.0);
    assert_eq!(size("em"), 24.0);
    assert_eq!(size("rem"), 20.0);
    assert_eq!(size("percent"), 12.0);
    assert_eq!(size("kw-small"), 13.0);
    assert_eq!(size("kw-large"), 24.0);
    assert!(approx(size("kw-larger"), 19.2));
    assert!(approx(size("compound"), 27.648));

    assert_eq!(page.get("bold").font_weight, FontWeight::BOLD);
    assert_eq!(page.get("w300").font_weight, FontWeight(300));
    assert_eq!(page.get("w900").font_weight, FontWeight(900));
    assert_eq!(page.get("bolder").font_weight, FontWeight(900));
    assert_eq!(page.get("italic").font_style, FontStyle::Italic);
    assert_eq!(page.get("oblique").font_style, FontStyle::Oblique);

    assert_eq!(
        &*page.get("mono").font_family,
        [
            FontFamily::Named("Menlo".into()),
            FontFamily::Named("Consolas".into()),
            FontFamily::Generic(GenericFontFamily::Monospace),
        ]
    );

    assert_eq!(page.get("lh-number").line_height, LineHeight::Number(2.0));
    assert_eq!(page.get("lh-px").line_height, LineHeight::Px(30.0));
    assert_eq!(page.get("lh-em").line_height, LineHeight::Px(30.0));
    assert_eq!(page.get("lh-percent").line_height, LineHeight::Px(24.0));
    assert_eq!(page.get("lh-normal").line_height, LineHeight::Normal);
    // The body's unitless 1.4 flows down as a number.
    assert_eq!(page.get("px").line_height, LineHeight::Number(1.4));

    assert_eq!(page.get("center").text_align, TextAlign::Center);
    assert_eq!(page.get("right").text_align, TextAlign::Right);
    assert_eq!(page.get("justify").text_align, TextAlign::Justify);
    assert_eq!(page.get("pre").white_space, WhiteSpace::Pre);
    assert_eq!(page.get("nowrap").white_space, WhiteSpace::Nowrap);
}

#[test]
fn colors() {
    let page = Page::load("colors.html");
    let background = |id| page.get(id).background_color;
    assert_eq!(background("named"), Color::rgb(0x66, 0x33, 0x99));
    assert_eq!(background("named-caps"), Color::rgb(100, 149, 237));
    assert_eq!(background("hex3"), Color::rgb(0xff, 0x88, 0x00));
    assert_eq!(background("hex4"), Color::rgba(0xff, 0x88, 0x00, 0x88));
    assert_eq!(background("hex6"), Color::rgb(0x00, 0x89, 0x7b));
    assert_eq!(background("hex8"), Color::rgba(0x00, 0x89, 0x7b, 0x80));
    assert_eq!(background("rgb"), Color::rgb(255, 193, 7));
    assert_eq!(background("rgb-percent"), Color::rgb(255, 128, 0));
    assert_eq!(background("rgba"), Color::rgba(233, 30, 99, 128));
    assert_eq!(background("rgb-slash"), Color::rgba(33, 150, 243, 64));
    assert_eq!(background("transparent"), Color::TRANSPARENT);
    assert_eq!(page.get("hex6").color, Color::WHITE);

    let orange = Color::rgb(0xd8, 0x43, 0x15);
    assert_eq!(page.get("current").border.top.color, orange);
    assert_eq!(background("current-bg"), Color::rgb(0x6a, 0x1b, 0x9a));
    let green = page.get("current-inherited");
    assert_eq!(green.border.right.color, Color::rgb(0x2e, 0x7d, 0x32));
    assert_eq!(green.border.right.width, 3.0);
}

#[test]
fn user_agent_defaults() {
    let page = Page::load("ua-defaults.html");
    let sizes = ["h1", "h2", "h3", "h4", "h5", "h6"].map(|id| page.get(id).font_size);
    let expected = [32.0, 24.0, 18.72, 16.0, 13.28, 10.72];
    for (size, expected) in sizes.iter().zip(expected) {
        assert!(approx(*size, expected), "{sizes:?}");
    }
    let h1 = page.get("h1");
    assert_eq!(h1.font_weight, FontWeight::BOLD);
    assert_eq!(h1.display, Display::Block);
    assert!(approx(h1.margin.top.resolve(0.0).unwrap(), 21.44));
    assert_eq!(h1.margin.left, px(0.0));

    let body = page.get("body");
    assert_eq!(body.margin, Edges::all(px(8.0)));
    assert_eq!(body.color, Color::BLACK);
    assert_eq!(body.font_size, 16.0);
    assert_eq!(
        &*body.font_family,
        [FontFamily::Generic(GenericFontFamily::Serif)]
    );

    let p = page.get("p");
    assert_eq!((p.margin.top, p.margin.bottom), (px(16.0), px(16.0)));
    assert_eq!(p.display, Display::Block);

    for id in ["b", "strong"] {
        assert_eq!(page.get(id).font_weight, FontWeight::BOLD, "{id}");
        assert_eq!(page.get(id).display, Display::Inline, "{id}");
    }
    for id in ["i", "em"] {
        assert_eq!(page.get(id).font_style, FontStyle::Italic, "{id}");
    }
    let monospace = [FontFamily::Generic(GenericFontFamily::Monospace)];
    assert_eq!(&*page.get("code").font_family, monospace);
    assert_eq!(page.get("a").color, Color::rgb(0, 0, 0xee));

    let pre = page.get("pre");
    assert_eq!(&*pre.font_family, monospace);
    assert_eq!(pre.white_space, WhiteSpace::Pre);

    let ul = page.get("ul");
    assert_eq!(ul.padding.left, LengthPercentage::Px(40.0));
    assert_eq!(ul.list_style_type, ListStyleType::Disc);
    assert_eq!(page.get("li").display, Display::ListItem);
    assert_eq!(page.get("li").list_style_type, ListStyleType::Disc);
    assert_eq!(page.get("nested-ul").list_style_type, ListStyleType::Circle);
    assert_eq!(page.get("ol").list_style_type, ListStyleType::Decimal);
    let quote = page.get("blockquote").margin;
    assert_eq!((quote.left, quote.right), (px(40.0), px(40.0)));

    assert_eq!(page.get("hidden").display, Display::None);
    for tag in ["head", "style", "script", "title", "meta"] {
        let hidden = page
            .document
            .descendants(prism_dom::NodeId::DOCUMENT)
            .filter(|&id| {
                page.document
                    .node(id)
                    .as_element()
                    .is_some_and(|e| e.is_html(tag))
            })
            .collect::<Vec<_>>();
        assert!(!hidden.is_empty(), "{tag}");
        for id in hidden {
            assert_eq!(page.styles[id].display, Display::None, "{tag}");
        }
    }
}

#[test]
fn kitchen_sink() {
    let page = Page::load("kitchen-sink.html");
    let navy = Color::rgb(0x1f, 0x3a, 0x4d);
    let masthead = page.get("masthead");
    assert_eq!(masthead.background_color, navy);
    assert_eq!(masthead.border.bottom.width, 4.0);
    assert_eq!(masthead.display, Display::Block);

    let article = page.get("article");
    assert_eq!(article.width, px(640.0));
    assert!(article.margin.left.is_auto());
    assert_eq!(article.margin.top, px(32.0));

    assert_eq!(page.get("headline").font_size, 36.0);
    assert_eq!(page.get("headline").color, navy);
    assert_eq!(page.get("headline").line_height, LineHeight::Number(1.15));
    assert!(approx(page.get("byline").font_size, 14.4));
    assert_eq!(page.get("kicker").font_weight, FontWeight::BOLD);

    let lede = page.get("lede");
    assert!(approx(lede.font_size, 19.2));
    assert_eq!(lede.text_align, TextAlign::Left);
    assert_eq!(page.get("body-para").text_align, TextAlign::Justify);
    assert!(approx(page.get("inline-code").font_size, 14.4));
    assert_eq!(
        page.get("inline-code").background_color,
        Color::rgb(0xef, 0xe9, 0xda)
    );

    let pull = page.get("pull");
    assert_eq!(pull.margin.left, px(-20.0));
    assert_eq!(pull.border.left.width, 6.0);
    assert_eq!(pull.border.top.width, 0.0);
    assert_eq!(pull.background_color, Color::rgba(201, 162, 39, 31));
    assert_eq!(pull.font_style, FontStyle::Italic);

    assert_eq!(page.get("section-head").font_size, 22.4);
    assert_eq!(page.get("facts").border.top.style, BorderStyle::Dashed);
    assert_eq!(page.get("log").list_style_type, ListStyleType::UpperRoman);

    let logbook = page.get("logbook");
    assert_eq!(logbook.white_space, WhiteSpace::Pre);
    assert_eq!(logbook.font_size, 13.0);
    assert_eq!(logbook.color, Color::rgb(0xd6, 0xe2, 0xc8));

    let note = page.get("note");
    assert_eq!(note.display, Display::Block);
    assert_eq!(note.border.top.width, 2.0);

    assert_eq!(page.get("footer").text_align, TextAlign::Center);
}

#[test]
fn custom_properties() {
    let page = Page::load("custom-properties.html");
    for id in page.ids_with_class("check") {
        let expected = if id == "invalid" {
            Color::TRANSPARENT
        } else {
            GREEN
        };
        assert_eq!(page.get(&id).background_color, expected, "#{id}");
    }
    let border = page.get("shorthand").border;
    assert_eq!(
        (border.top.width, border.top.color),
        (3.0, Color::rgb(255, 255, 255))
    );
    assert_eq!(page.get("direct").padding.left, LengthPercentage::Px(10.0));
}
