//! A large, encyclopedia-shaped page through the whole engine: parsing,
//! the cascade, a hovered restyle, layout, the display list and painting
//! what's in view, with each stage timed.
//!
//! It's ignored by default, since it's slow in debug builds. Run it with
//! `cargo test --release -p prism-paint --test large_page -- --ignored
//! --nocapture`. In release builds each stage must stay within a budget
//! several times what it takes on a recent laptop, which catches a stage
//! turning quadratic or matching every rule against every element again.

use std::fmt::Write;
use std::time::{Duration, Instant};

use fernui_core::vello::Scene;
use fernui_core::vello::kurbo::Affine;
use prism_css::{ElementState, compute_styles, compute_styles_with_state};
use prism_dom::{Document, NodeId};
use prism_layout::parley::FontContext;
use prism_layout::{LayoutEngine, Rect};
use prism_paint::DisplayList;

/// Style rules shaped like an encyclopedia's: classes under a content
/// root, descendant chains, ids and type selectors.
fn style_sheet() -> String {
    let mut css = String::from(
        "body { margin: 0; font: 14px sans-serif } \
         .content a { color: #36c } .content a:hover { text-decoration: underline } \
         #nav li { margin: 0 } .infobox td { padding: 2px } \
         .content .reflist li { font-size: 12px } h2 { border-bottom: 1px solid #aaa } ",
    );
    for i in 0..300 {
        let _ = write!(
            css,
            ".content .box-{i} .item-{i} {{ margin-left: {i}px }} \
             .nav-{i} > li {{ color: rgb({i}, 0, 0) }} #section-{i} p {{ line-height: 1.6 }} "
        );
    }
    css
}

/// A page of about 14,000 elements: a navigation sidebar, then sections of
/// paragraphs dense with links, an infobox table and a reference list.
fn large_page() -> String {
    let mut html = format!("<!DOCTYPE html><style>{}</style><body>", style_sheet());
    html.push_str("<ul id=nav>");
    for i in 0..200 {
        let _ = write!(
            html,
            "<li class='nav-{i}'><a href='/wiki/{i}'>Link {i}</a></li>"
        );
    }
    html.push_str("</ul><div class=content>");
    for section in 0..60 {
        let _ = write!(
            html,
            "<h2 id='section-{section}'>Section {section}</h2>\
             <table class=infobox><tr><td>Key</td><td>Value {section}</td></tr></table>"
        );
        for paragraph in 0..12 {
            let _ = write!(html, "<p class='box-{paragraph}'>");
            for word in 0..12 {
                let _ = write!(
                    html,
                    "The frame {section}.{paragraph}.{word} ended with a \
                     <a class='item-{word}' href='/wiki/Shot_{word}'>long pot</a> \
                     into the <b>corner</b> pocket. "
                );
            }
            html.push_str("</p>");
        }
        html.push_str("<ol class=reflist>");
        for reference in 0..5 {
            let _ = write!(html, "<li><cite>Reference {reference}</cite></li>");
        }
        html.push_str("</ol>");
    }
    html.push_str("</div>");
    html
}

/// Times `f`, reports it, and checks it against `budget` in release
/// builds.
fn stage<T>(name: &str, budget: Duration, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let value = f();
    let elapsed = start.elapsed();
    println!("{name:>14}: {:>8.2} ms", elapsed.as_secs_f64() * 1000.0);
    if !cfg!(debug_assertions) {
        assert!(elapsed < budget, "{name} took {elapsed:?}, over {budget:?}");
    }
    value
}

#[test]
#[ignore = "slow in debug builds; run with --release -- --ignored"]
fn a_large_page_stays_fast_at_every_stage() {
    let ms = Duration::from_millis;
    let html = large_page();
    let document = stage("parse", ms(150), || Document::parse_html(&html));
    let elements = document
        .descendants(NodeId::DOCUMENT)
        .filter(|&id| document.node(id).as_element().is_some())
        .count();
    println!("{:>14}: {elements}", "elements");
    assert!(elements > 12_000, "only {elements} elements");

    let styles = stage("cascade", ms(100), || compute_styles(&document));
    let hovered = document
        .body()
        .and_then(|body| document.children(body).last());
    let state = ElementState {
        hovered,
        active: None,
    };
    stage("hover restyle", ms(100), || {
        compute_styles_with_state(&document, state)
    });

    let mut font_cx = FontContext::new();
    let mut engine = LayoutEngine::new();
    let layout = stage("layout", ms(500), || {
        engine.layout(&mut font_cx, &document, &styles, 1000.0, 800.0)
    });
    println!("{:>14}: {:.0} px", "height", layout.height);
    assert!(layout.height > 20_000.0);

    let list = stage("display list", ms(50), || DisplayList::build(&layout));
    let mut scene = Scene::new();
    let viewport = Rect::new(0.0, layout.height / 2.0, 1000.0, 800.0);
    stage("paint in view", ms(10), || {
        list.paint_within(&mut scene, Affine::IDENTITY, viewport);
    });
}
