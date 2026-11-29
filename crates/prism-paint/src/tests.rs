use prism_css::compute_styles;
use prism_dom::Document;
use prism_layout::LayoutEngine;
use prism_layout::parley::FontContext;

use super::*;

fn list(html: &str) -> DisplayList {
    let document = Document::parse_html(html);
    let styles = compute_styles(&document);
    let layout = LayoutEngine::new().layout(&mut FontContext::new(), &document, &styles, 400.0);
    DisplayList::build(&layout)
}

#[test]
fn boxes_paint_backgrounds_then_borders_then_text() {
    let list = list(
        "<body style='background: #eee'><div style='background: red; border: 2px solid blue'>Hi</div>\
         <ul><li>item</li></ul>",
    );
    assert_eq!(list.canvas_background, Color::rgb(0xee, 0xee, 0xee));
    let kinds: Vec<&str> = list
        .items
        .iter()
        .map(|item| match item {
            DisplayItem::FillRect { .. } => "fill",
            DisplayItem::Border { .. } => "border",
            DisplayItem::Glyphs(_) => "glyphs",
            DisplayItem::Ellipse { .. } => "ellipse",
        })
        .collect();
    assert_eq!(kinds, ["fill", "border", "glyphs", "ellipse", "glyphs"]);
    let DisplayItem::FillRect { rect, color } = &list.items[0] else {
        unreachable!()
    };
    assert_eq!(*color, Color::rgb(255, 0, 0));
    assert_eq!(rect.width, 400.0 - 16.0);
}

#[test]
fn paints_into_a_scene() {
    let list = list("<p style='border: 3px dotted; border-left-style: double'>x");
    let mut scene = Scene::new();
    list.paint(&mut scene, Affine::scale(2.0));
}
