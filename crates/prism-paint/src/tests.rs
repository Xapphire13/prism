use prism_css::compute_styles;
use prism_dom::Document;
use prism_layout::LayoutEngine;
use prism_layout::parley::FontContext;

use super::*;

fn list(html: &str) -> DisplayList {
    let document = Document::parse_html(html);
    let styles = compute_styles(&document);
    let layout =
        LayoutEngine::new().layout(&mut FontContext::new(), &document, &styles, 400.0, 600.0);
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
            DisplayItem::FillRect { .. } | DisplayItem::FillRounded { .. } => "fill",
            DisplayItem::Border { .. } => "border",
            DisplayItem::Shadow { .. } => "shadow",
            DisplayItem::Glyphs(_) => "glyphs",
            DisplayItem::Ellipse { .. } => "ellipse",
            DisplayItem::TextDecoration { .. } => "decoration",
            DisplayItem::PushClip(_)
            | DisplayItem::PushOpacity(_)
            | DisplayItem::Filter(_)
            | DisplayItem::Pop => "layer",
            DisplayItem::Image { .. } => "image",
            DisplayItem::Gradient { .. } => "gradient",
            DisplayItem::Polyline { .. } => "polyline",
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

#[test]
fn item_bounds_cover_what_they_draw() {
    let list = list("<p style='font: 20px/30px sans-serif; margin: 0'><u>tall</u>");
    let glyphs = list
        .items
        .iter()
        .find_map(|item| match item {
            DisplayItem::Glyphs(run) => Some(run),
            _ => None,
        })
        .unwrap();
    // The first glyph's origin, on the baseline, and an em above and
    // below it.
    let first = glyphs.glyphs[0];
    assert!(glyphs.bounds.x <= first.x && glyphs.bounds.y <= first.y - 15.0);
    assert!(glyphs.bounds.bottom() >= first.y + 4.0);
    for item in &list.items {
        if let DisplayItem::TextDecoration { rect, .. } = item {
            let bounds = item.bounds();
            assert!(bounds.y < rect.y && bounds.bottom() > rect.bottom());
        }
    }
}

#[test]
fn painting_within_an_area_leaves_out_what_falls_outside_it() {
    let html = (0..100)
        .map(|i| format!("<p style='margin: 0; height: 100px; background: red'>{i}</p>"))
        .collect::<String>();
    let list = list(&format!("<body style='margin: 0'>{html}"));
    let in_view = |area: Rect| {
        list.items
            .iter()
            .filter(|item| overlaps(item.bounds(), area))
            .count()
    };
    // A viewport over paragraphs 50 and 51: their backgrounds and glyphs,
    // and whatever of the neighbours' glyph bounds reaches in.
    let visible = Rect::new(0.0, 5010.0, 400.0, 150.0);
    let count = in_view(visible);
    assert!((4..=8).contains(&count), "{count} items in view");
    assert!(list.items.len() > 150);

    let mut all = Scene::new();
    list.paint(&mut all, Affine::IDENTITY);
    let mut some = Scene::new();
    list.paint_within(&mut some, Affine::IDENTITY, visible);
    assert!(some.encoding().n_paths * 10 < all.encoding().n_paths);
    assert!(some.encoding().n_paths > 0);
}

#[test]
fn rounded_boxes_fill_and_clip_their_curves() {
    let list = list(
        "<div style='background: red; border: 2px solid blue; border-radius: 6px; \
         background-image: linear-gradient(red, blue)'>x</div>\
         <div style='border-radius: 4px; border: 1px solid; overflow: hidden'>y</div>",
    );
    let DisplayItem::FillRounded { radii, .. } = &list.items[0] else {
        panic!("{:?}", list.items[0]);
    };
    assert_eq!(*radii, Radii([(6.0, 6.0); 4]));
    // The gradient is clipped to the rounded border box.
    let DisplayItem::PushClip(clip) = &list.items[1] else {
        panic!("{:?}", list.items[1]);
    };
    assert_eq!(clip.radii, Radii([(6.0, 6.0); 4]));
    // The gradient repeats across the borders, around the padding box.
    let gradients = list.items[2..]
        .iter()
        .take_while(|item| matches!(item, DisplayItem::Gradient { .. }))
        .count();
    assert!(gradients >= 1);
    assert!(matches!(list.items[2 + gradients], DisplayItem::Pop));
    assert!(matches!(
        list.items[3 + gradients],
        DisplayItem::Border { radii, .. } if radii == Radii([(6.0, 6.0); 4])
    ));
    // Overflow is clipped to the padding box's curve.
    let clip = list
        .items
        .iter()
        .find_map(|item| match item {
            DisplayItem::PushClip(clip) if clip.radii != Radii([(6.0, 6.0); 4]) => Some(*clip),
            _ => None,
        })
        .unwrap();
    assert_eq!(clip.radii, Radii([(3.0, 3.0); 4]));
    let mut scene = Scene::new();
    list.paint(&mut scene, Affine::IDENTITY);
}

#[test]
fn shadows_go_under_and_inside_boxes() {
    let list = list(
        "<div style='background: white; border: 2px solid; padding: 3px; \
         box-shadow: 0 1px 2px red, inset 0 0 0 1px blue, 0 0 0 4px green'>x</div>",
    );
    let shadows: Vec<(usize, bool, Color, Rect)> = list
        .items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| match item {
            DisplayItem::Shadow { clip, shadow } => {
                Some((index, shadow.inset, shadow.color, clip.rect))
            }
            _ => None,
        })
        .collect();
    let background = list
        .items
        .iter()
        .position(|item| matches!(item, DisplayItem::FillRect { .. }))
        .unwrap();
    let border = list
        .items
        .iter()
        .position(|item| matches!(item, DisplayItem::Border { .. }))
        .unwrap();
    // Outer shadows, the last listed first, under the background; the inset
    // one between the background and the border, within the padding box.
    assert_eq!(shadows.len(), 3);
    assert_eq!(shadows[0].2, Color::rgb(0, 128, 0));
    assert_eq!(shadows[1].2, Color::rgb(255, 0, 0));
    assert!(shadows[1].0 < background);
    let (index, inset, _, rect) = shadows[2];
    assert!(inset && background < index && index < border);
    assert_eq!(rect.x, 8.0 + 2.0);
    let DisplayItem::Shadow { clip, .. } = &list.items[shadows[1].0] else {
        unreachable!()
    };
    assert!(list.items[shadows[1].0].bounds().bottom() > clip.rect.bottom() + 1.0);
    let mut scene = Scene::new();
    list.paint(&mut scene, Affine::IDENTITY);
}

#[test]
fn filters_apply_to_a_group() {
    let list = list(
        "<p>before</p><div style='filter: invert(1) opacity(0.5); opacity: 0.8'>x</div><p>after</p>",
    );
    let push = list
        .items
        .iter()
        .position(|item| matches!(item, DisplayItem::PushOpacity(_)))
        .unwrap();
    // The group fades by opacity and the filter's opacity() together.
    let DisplayItem::PushOpacity(alpha) = list.items[push] else {
        unreachable!()
    };
    assert!((alpha - 0.4).abs() < 1e-6);
    // The filter applies to the group's content, then the group closes.
    let filter = list
        .items
        .iter()
        .position(|item| matches!(item, DisplayItem::Filter(_)))
        .unwrap();
    assert!(push < filter);
    assert!(matches!(list.items[push + 1], DisplayItem::Glyphs(_)));
    assert!(matches!(list.items[filter + 1], DisplayItem::Pop));
    let mut scene = Scene::new();
    list.paint(&mut scene, Affine::IDENTITY);
}

#[test]
fn ellipses_replace_the_glyphs_that_overflow() {
    let glyphs = |list: &DisplayList| -> Vec<(usize, f32)> {
        list.items
            .iter()
            .filter_map(|item| match item {
                DisplayItem::Glyphs(run) => Some((
                    run.glyphs.len(),
                    run.glyphs.iter().map(|g| g.x).fold(0.0, f32::max),
                )),
                _ => None,
            })
            .collect()
    };
    let css = "p { width: 60px; white-space: nowrap; overflow: hidden; font-size: 10px; text-decoration: underline }";
    let clipped = list(&format!(
        "<style>{css}</style><p>a line much too long to fit</p>"
    ));
    let ellipsis = list(&format!(
        "<style>{css} p {{ text-overflow: ellipsis }}</style><p>a line much too long to fit</p>"
    ));
    let (all, _) = glyphs(&clipped)[0];
    let cut = glyphs(&ellipsis);
    // Fewer glyphs, all before the end, then the "…" itself.
    assert_eq!(cut.len(), 2, "{cut:?}");
    assert!(cut[0].0 < all);
    assert_eq!(cut[1].0, 1);
    assert!(cut[1].1 < 8.0 + 60.0 && cut[1].1 > cut[0].1);
    // The underline stops where the text does.
    let underline = ellipsis
        .items
        .iter()
        .find_map(|item| match item {
            DisplayItem::TextDecoration { rect, .. } => Some(*rect),
            _ => None,
        })
        .unwrap();
    assert!(underline.right() <= cut[1].1 + 0.5);
}
