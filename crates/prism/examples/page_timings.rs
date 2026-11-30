//! Times each stage of showing a saved HTML file: decoding, parsing, the
//! cascade, a hovered restyle, layout, building the display list and
//! painting it into a Vello scene.
//!
//! Run with `cargo run --release -p prism --example page_timings --
//! page.html [width]`.

use std::time::{Duration, Instant};

use fernui::parley::FontContext;
use fernui::vello::Scene;
use fernui::vello::kurbo::Affine;
use prism_css::{ElementState, Stylesheet, compute_styles, compute_styles_with_state};
use prism_dom::{Document, NodeId, decode_html};
use prism_layout::LayoutEngine;
use prism_paint::DisplayList;

fn time<T>(name: &str, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let value = f();
    report(name, start.elapsed());
    value
}

fn report(name: &str, elapsed: Duration) {
    println!("{name:>16}: {:>9.2} ms", elapsed.as_secs_f64() * 1000.0);
}

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: page_timings page.html [width]");
    let width: f32 = args.next().map_or(1000.0, |w| w.parse().expect("width"));
    let bytes = std::fs::read(&path).expect("read the page");
    println!("{path}: {} bytes, {width}px wide", bytes.len());

    let (html, _) = time("decode", || decode_html(&bytes, None));
    let document = time("parse", || Document::parse_html(&html));
    println!(
        "{:>16}: {}",
        "nodes",
        document.descendants(NodeId::DOCUMENT).count()
    );
    let sheets: Vec<String> = document
        .descendants(NodeId::DOCUMENT)
        .filter(|&id| {
            document
                .node(id)
                .as_element()
                .is_some_and(|e| e.is_html("style"))
        })
        .map(|id| document.text_content(id))
        .collect();
    let rules: usize = time("parse sheets", || {
        sheets.iter().map(|css| Stylesheet::parse(css).len()).sum()
    });
    println!("{:>16}: {rules} in {} sheets", "author rules", sheets.len());
    let styles = time("cascade", || compute_styles(&document));
    let hovered = document
        .body()
        .and_then(|body| document.children(body).last());
    let state = ElementState {
        hovered,
        active: None,
    };
    time("hover restyle", || {
        compute_styles_with_state(&document, state)
    });

    let mut font_cx = FontContext::new();
    let mut engine = LayoutEngine::new();
    let layout = time("layout (cold)", || {
        engine.layout(&mut font_cx, &document, &styles, width, 800.0)
    });
    time("layout (warm)", || {
        engine.layout(&mut font_cx, &document, &styles, width, 800.0)
    });
    println!("{:>16}: {:.0} px", "height", layout.height);
    let list = time("display list", || DisplayList::build(&layout));
    println!("{:>16}: {}", "items", list.items.len());
    let mut scene = Scene::new();
    time("paint", || list.paint(&mut scene, Affine::IDENTITY));
    // Scrolling: paint an 800px viewport at every 100px down the page.
    let (mut worst, mut total, mut frames) = (Duration::ZERO, Duration::ZERO, 0);
    let mut most_paths = 0;
    let mut most_glyphs = 0;
    let mut top = 0.0;
    while top < layout.height {
        let mut scene = Scene::new();
        let viewport = prism_layout::Rect::new(0.0, top, width, 800.0);
        let start = Instant::now();
        list.paint_within(&mut scene, Affine::IDENTITY, viewport);
        let elapsed = start.elapsed();
        worst = worst.max(elapsed);
        total += elapsed;
        frames += 1;
        most_paths = most_paths.max(scene.encoding().n_paths);
        most_glyphs = most_glyphs.max(scene.encoding().resources.glyphs.len());
        top += 100.0;
    }
    report("scroll avg", total / frames);
    report("scroll worst", worst);
    println!(
        "{:>16}: {most_paths} paths, {most_glyphs} glyphs",
        "busiest frame"
    );
    let start = Instant::now();
    for _ in 0..100 {
        let _ = layout.hit_test(width / 2.0, layout.height / 2.0);
    }
    report("hit test (avg)", start.elapsed() / 100);
}
