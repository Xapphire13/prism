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
            DisplayItem::TextDecoration { .. } => "decoration",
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

fn decorations(list: &DisplayList) -> Vec<(usize, Rect, Color, TextDecorationStyle)> {
    list.items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| match item {
            DisplayItem::TextDecoration { rect, color, style } => {
                Some((index, *rect, *color, *style))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn links_are_underlined_below_the_baseline_and_under_the_text() {
    let list = list("<p style='font: 20px/30px sans-serif; margin: 0'><a href=x>link</a>");
    let found = decorations(&list);
    assert_eq!(found.len(), 1);
    let (index, rect, color, style) = found[0];
    assert_eq!(color, Color::rgb(0, 0, 0xee));
    assert_eq!(style, TextDecorationStyle::Solid);
    // Painted before the glyphs.
    assert!(matches!(list.items[index + 1], DisplayItem::Glyphs(_)));
    // Below the baseline of a 30px line whose text is about 20px tall,
    // after the body's 8px margin, and at least a pixel thick.
    assert!(
        rect.y > 8.0 + 18.0 && rect.bottom() < 8.0 + 30.0,
        "{rect:?}"
    );
    assert!(rect.height >= 1.0);
    assert!(rect.width > 20.0);
}

#[test]
fn line_through_paints_over_the_text_and_overline_above_it() {
    let list = list(
        "<p style='font: 20px/30px sans-serif; margin: 0; \
         text-decoration: line-through overline wavy green'>struck",
    );
    let found = decorations(&list);
    assert_eq!(found.len(), 2);
    let (over_index, over, ..) = found[0];
    let (through_index, through, color, style) = found[1];
    assert_eq!(color, Color::rgb(0, 128, 0));
    assert_eq!(style, TextDecorationStyle::Wavy);
    assert!(over_index < through_index);
    assert!(matches!(
        list.items[through_index - 1],
        DisplayItem::Glyphs(_)
    ));
    assert!(over.y < through.y);
    let mut scene = Scene::new();
    list.paint(&mut scene, Affine::IDENTITY);
}

#[test]
fn paints_every_decoration_style() {
    for style in ["solid", "double", "dotted", "dashed", "wavy"] {
        let list = list(&format!("<p style='text-decoration: underline {style}'>x"));
        assert_eq!(decorations(&list).len(), 1, "{style}");
        list.paint(&mut Scene::new(), Affine::IDENTITY);
    }
}
