//! The page card: the selected tab's page, laid out and painted by the
//! engine, scrolling vertically.

use std::cell::RefCell;
use std::rc::Rc;

use fernui::prelude::*;
use fernui::reactive::request_redraw;
use fernui::vello::kurbo::{Affine, Rect};
use fernui::vello::peniko::Fill;
use fernui::{Constraints, LayoutCx, PaintCx, Point, Size, Widget};
use prism_layout::LayoutEngine;
use prism_paint::{DisplayList, to_vello};

use crate::browser::Browser;
use crate::page::Page;

pub fn page_view(browser: Signal<Browser>) -> impl View {
    let page = move || browser.with(|b| b.selected_tab().page().clone());

    // Start each page, and each tab, at the top, but leave the scroll
    // alone for other changes, such as a load starting.
    let offset = signal(0.0);
    let shown = RefCell::new(None);
    effect(move || {
        let now = browser.with(|b| (b.selected(), Rc::as_ptr(b.selected_tab().page())));
        if shown.replace(Some(now)) != Some(now) {
            offset.set(0.0);
        }
    });

    scroll_view(PageCanvas::new(page))
        .offset(offset)
        .fill()
        .clip_rounded(10.0)
        // An edge for the white page on a light window, and a shadow to
        // lift it off the material.
        .border(1.0, ThemeColor::Separator)
        .shadow(Shadow::CARD)
}

/// A page rendered by the engine, as wide as it's offered and as tall as
/// its content (or the viewport, if that's taller).
pub struct PageCanvas<F> {
    page: F,
}

impl<F: Fn() -> Rc<Page> + 'static> PageCanvas<F> {
    pub fn new(page: F) -> Self {
        Self { page }
    }
}

impl<F: Fn() -> Rc<Page> + 'static> View for PageCanvas<F> {
    fn build(self) -> Box<dyn Widget> {
        let current = Rc::new(RefCell::new((self.page)()));
        let shared = current.clone();
        let page = self.page;
        effect(move || {
            *shared.borrow_mut() = page();
            request_redraw();
        });
        Box::new(PageCanvasWidget {
            current,
            rendered: None,
            engine: LayoutEngine::new(),
            size: Size::ZERO,
        })
    }
}

/// The page's display list, for the page and width it was laid out for.
struct Rendered {
    page: Rc<Page>,
    width: f32,
    height: f32,
    list: DisplayList,
}

struct PageCanvasWidget {
    current: Rc<RefCell<Rc<Page>>>,
    rendered: Option<Rendered>,
    engine: LayoutEngine,
    size: Size,
}

impl Widget for PageCanvasWidget {
    fn layout(&mut self, cx: &mut LayoutCx, constraints: Constraints) -> Size {
        let width = if constraints.max.width.is_finite() {
            constraints.max.width as f32
        } else {
            800.0
        };
        let page = self.current.borrow().clone();
        let stale = self
            .rendered
            .as_ref()
            .is_none_or(|r| !Rc::ptr_eq(&r.page, &page) || r.width != width);
        if stale {
            let layout = self
                .engine
                .layout(&mut cx.font_cx, &page.document, &page.styles, width);
            self.rendered = Some(Rendered {
                width,
                height: layout.height,
                list: DisplayList::build(&layout),
                page,
            });
        }
        let height = self.rendered.as_ref().map_or(0.0, |r| f64::from(r.height));
        self.size = Size::new(f64::from(width), height.max(constraints.min.height));
        self.size
    }

    fn paint(&mut self, cx: &mut PaintCx, origin: Point) {
        let Some(rendered) = &self.rendered else {
            return;
        };
        // Pages default to white, whatever the window's appearance.
        let canvas = Rect::from_origin_size(origin, self.size);
        cx.scene
            .fill(Fill::NonZero, cx.transform, Color::WHITE, None, &canvas);
        if !rendered.list.canvas_background.is_transparent() {
            let background = to_vello(rendered.list.canvas_background);
            cx.scene
                .fill(Fill::NonZero, cx.transform, background, None, &canvas);
        }
        rendered
            .list
            .paint(cx.scene, cx.transform * Affine::translate(origin.to_vec2()));
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use fernui::Snapshot;
    use fernui::parley::FontContext;

    use super::*;

    const WIDTH: f64 = 800.0;

    fn repo() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// Renders `test-pages/<name>.html` at its full height to
    /// `target/snapshots/pages/<name>.png`, and returns the RGBA pixels.
    fn render(name: &str) -> (Vec<u8>, u32, u32) {
        let path = repo().join(format!("test-pages/{name}.html"));
        let html = std::fs::read_to_string(&path).unwrap();
        let url = prism_net::Url::from_file_path(&path).unwrap();
        let page = Rc::new(Page::from_html(&html, Some(url)));
        assert!(!page.failed, "{name} didn't load");
        let height = LayoutEngine::new()
            .layout(
                &mut FontContext::new(),
                &page.document,
                &page.styles,
                WIDTH as f32,
            )
            .height;
        let canvas = PageCanvas::new(move || page.clone());
        let png = Snapshot::new(canvas, WIDTH, f64::from(height).ceil().max(100.0), 1.0)
            .render_png()
            .expect("render failed");
        let dir = repo().join("target/snapshots/pages");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{name}.png")), &png).unwrap();

        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        (pixels, info.width, info.height)
    }

    /// How many pixels are close to `rgb`.
    fn count(pixels: &[u8], rgb: [u8; 3]) -> usize {
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| (0..3).all(|i| p[i].abs_diff(rgb[i]) < 12))
            .count()
    }

    const RED: [u8; 3] = [0xc6, 0x28, 0x28];
    const GREEN: [u8; 3] = [0x2e, 0x7d, 0x32];
    const BLACK: [u8; 3] = [0, 0, 0];

    /// Pages whose `.check` bars must all be green: a failing bar is a
    /// solid block of red (or black) thousands of pixels big, while text in
    /// those colours stays far smaller.
    fn assert_bars_green(name: &str, bars: usize) {
        let (pixels, width, _) = render(name);
        let bar = (width as usize / 2) * 20;
        assert!(count(&pixels, RED) < bar / 2, "{name} has a red bar");
        assert!(count(&pixels, BLACK) < bar / 2, "{name} has a black bar");
        assert!(
            count(&pixels, GREEN) > bars * bar,
            "{name} lacks green bars"
        );
    }

    #[test]
    fn selectors_page_is_all_green() {
        assert_bars_green("selectors", 9);
    }

    #[test]
    fn robustness_page_is_all_green() {
        assert_bars_green("robustness", 11);
    }

    #[test]
    fn renders_every_test_page() {
        for name in [
            "inheritance",
            "box-model",
            "typography",
            "colors",
            "ua-defaults",
            "kitchen-sink",
        ] {
            let (pixels, width, height) = render(name);
            assert!(height > 300, "{name} is only {height}px tall");
            // Something other than the white canvas was drawn.
            let white = count(&pixels, [255, 255, 255]);
            assert!(white < (width * height) as usize, "{name} is blank");
        }
    }
}
