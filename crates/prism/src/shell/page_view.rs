//! The page card: the selected tab's page, laid out and painted by the
//! engine, scrolling vertically. Pages respond to the pointer: hovering
//! restyles `:hover` rules, pressing restyles `:active` ones, clicking a
//! link follows it (⌘-click opens it in a background tab), and a status
//! line at the bottom left shows where a hovered link goes.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fernui::prelude::*;
use fernui::reactive::request_redraw;
use fernui::request_pointer_move;
use fernui::vello::kurbo::{Affine, Rect};
use fernui::vello::peniko::Fill;
use fernui::{
    Appearance, Constraints, CursorIcon, Event, EventCx, Insets, LayoutCx, Modifiers, Node,
    PaintCx, Point, Role, Size, Widget,
};
use prism_css::{ColorScheme, Cursor, ElementState, Media, Styles, compute_styles_with};
use prism_dom::{Document, NodeId, Url};
use prism_layout::{Fragment, LayoutEngine, PageLayout};
use prism_paint::{DisplayList, to_vello};

use crate::navigator::Navigator;
use crate::page::Page;

pub fn page_view(navigator: Navigator) -> impl View {
    let browser = navigator.browser;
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

    let interaction = Interaction {
        navigator,
        offset,
        hovered_link: signal(None),
        cursor: signal(Cursor::Auto),
    };
    let hovered_link = interaction.hovered_link;
    // Pages are white, whatever the window's appearance, so the scroll
    // indicator over them takes the light one, as a dark one over a
    // white page would vanish.
    scroll_view(PageCanvas::new(page).interactive(interaction))
        .offset(offset)
        .appearance(Appearance::Light)
        .fill()
        .overlay(
            Alignment::BOTTOM_LEADING,
            // The pointer passes through to the page, so a link under the
            // line stays hovered and can be clicked.
            show(
                move || hovered_link.with(Option::is_some),
                move || status_line(hovered_link),
            )
            .ignores_pointer(),
        )
        .clip_rounded(10.0)
        // An edge for the white page on a light window, and a shadow to
        // lift it off the material.
        .border(1.0, ThemeColor::Separator)
        .shadow(Shadow::CARD)
}

/// Where the hovered link goes, in a small bubble over the page's bottom
/// left corner, as Safari and Firefox show it.
fn status_line(link: Signal<Option<Url>>) -> impl View {
    text(move || link.with(|link| link.as_ref().map(Url::to_string).unwrap_or_default()))
        .font(Font::new(11.0, 400.0))
        .color(ThemeColor::SecondaryText)
        .line_limit(1)
        .truncation(Truncation::Middle)
        .padding(Insets::new(7.0, 3.0, 7.0, 4.0))
        .background(ThemeColor::Surface)
        .clip_rounded(5.0)
        .border(1.0, ThemeColor::Separator)
        .max_width(560.0)
        .padding(6.0)
}

/// What an interactive page canvas reports and changes as the pointer
/// moves over it and clicks.
#[derive(Clone, Copy)]
pub struct Interaction {
    /// Follows links.
    pub navigator: Navigator,
    /// The enclosing scroll view's offset, set to scroll to a fragment.
    pub offset: Signal<f64>,
    /// Where the hovered link goes, if the pointer is over one.
    pub hovered_link: Signal<Option<Url>>,
    /// The cursor the page asks for under the pointer, with `auto`
    /// resolved to `text` over text and `default` elsewhere. The canvas
    /// shows it as the pointer moves.
    pub cursor: Signal<Cursor>,
}

/// A page rendered by the engine, as wide as it's offered and as tall as
/// its content (or the viewport, if that's taller).
pub struct PageCanvas<F> {
    page: F,
    interaction: Option<Interaction>,
}

impl<F: Fn() -> Rc<Page> + 'static> PageCanvas<F> {
    pub fn new(page: F) -> Self {
        Self {
            page,
            interaction: None,
        }
    }

    /// Follows links and reports what's hovered through `interaction`.
    /// Without it, the page still restyles as it's hovered and pressed.
    pub fn interactive(mut self, interaction: Interaction) -> Self {
        self.interaction = Some(interaction);
        self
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
            viewport_height: 0.0,
            interaction: self.interaction,
            pointer: PointerState::default(),
            scrolling: Rc::default(),
            shown_on: Shown::default(),
        })
    }
}

/// The page's layout and display list, for the page, width and element
/// state it was laid out for.
struct Rendered {
    page: Rc<Page>,
    width: f32,
    height: f32,
    /// The element state the styles are for. They may have been computed
    /// for another that gives the same styles.
    state: ElementState,
    /// The media the styles are for, likewise.
    media: Media,
    /// The revision of the page's images it was laid out with.
    images: u64,
    /// The revision of the page's style sheets it was styled with.
    sheets: u64,
    /// The page's styles, or the page restyled for `state` and `media`.
    styles: Arc<Styles>,
    layout: PageLayout,
    list: DisplayList,
}

impl Rendered {
    fn styles(&self) -> &Styles {
        &self.styles
    }

    /// Whether the styles are also those for `state` and `media`, so
    /// changing to them needs no restyle.
    fn holds_for(&self, state: ElementState, media: &Media) -> bool {
        let styles = self.styles();
        styles.hold_for_state(&self.page.document, self.state, state)
            && styles.hold_for_media(media)
    }
}

/// What the pointer is doing to the page. Node ids are the shown page's,
/// so this is reset whenever another page is shown.
#[derive(Default)]
struct PointerState {
    /// The page this state is for.
    page: Option<*const Page>,
    elements: ElementState,
    /// Where the pointer is in the viewport (the page point less the
    /// scroll offset), so hover follows the page as it scrolls under a
    /// still pointer.
    viewport: Option<Point>,
    /// The page point last hit-tested.
    tested: Option<Point>,
    /// The cursor asked for there, with `auto` resolved.
    cursor: Cursor,
    press: Option<Press>,
}

/// A press on the page that hasn't been released yet.
struct Press {
    /// The link pressed, if any. Releasing over the same link follows it.
    link: Option<NodeId>,
    modifiers: Modifiers,
}

struct PageCanvasWidget {
    current: Rc<RefCell<Rc<Page>>>,
    rendered: Option<Rendered>,
    engine: LayoutEngine,
    size: Size,
    /// The height of the scroll view's viewport, which it offers as the
    /// canvas's least height; 0 if it offers none.
    viewport_height: f64,
    interaction: Option<Interaction>,
    pointer: PointerState,
    scrolling: Rc<Scrolling>,
    shown_on: Shown,
}

/// What the page was last painted for, which only painting learns: the
/// window's appearance and scale. Layout styles the page for them, so a
/// change takes effect from the frame after it's seen.
#[derive(Clone, Copy)]
struct Shown {
    color_scheme: ColorScheme,
    resolution: f32,
}

impl Default for Shown {
    fn default() -> Self {
        let media = Media::default();
        Self {
            color_scheme: media.color_scheme,
            resolution: media.resolution,
        }
    }
}

/// How long the page must stay still under the pointer before what's
/// under it is hovered.
pub(crate) const HOVER_DELAY: Duration = Duration::from_millis(100);

/// Tracks the page scrolling under a still pointer, to hover what's under
/// it once it settles.
#[derive(Default)]
struct Scrolling {
    /// The page point under the pointer as of the last move it caused.
    point: Cell<Option<Point>>,
    /// When that point last changed, by [`fernui::now`].
    moved: Cell<Option<Instant>>,
    /// Whether a task is waiting to redraw once scrolling settles.
    waiting: Cell<bool>,
}

impl Scrolling {
    /// Whether the page has been still under the pointer, at `point`, for
    /// [`HOVER_DELAY`]. If it hasn't, a pointer move comes once it has.
    fn settled(self: &Rc<Self>, point: Point) -> bool {
        let now = fernui::now();
        if self.point.replace(Some(point)) != Some(point) {
            self.moved.set(Some(now));
        }
        let Some(moved) = self.moved.get() else {
            return true;
        };
        if now.duration_since(moved) >= HOVER_DELAY {
            return true;
        }
        if !self.waiting.replace(true) {
            let this = self.clone();
            fernui::spawn(async move {
                // Each scroll pushes the deadline back.
                while let Some(moved) = this.moved.get()
                    && fernui::now() < moved + HOVER_DELAY
                {
                    fernui::sleep_until(moved + HOVER_DELAY).await;
                }
                this.waiting.set(false);
                request_pointer_move();
                request_redraw();
            });
        }
        false
    }
}

impl PageCanvasWidget {
    /// The rendering of the page now shown, if it's been laid out.
    fn live(&self) -> Option<&Rendered> {
        let current = self.current.borrow();
        self.rendered
            .as_ref()
            .filter(|rendered| Rc::ptr_eq(&rendered.page, &current))
    }

    /// The scroll offset, or 0 for a canvas that isn't interactive.
    fn offset(&self) -> f64 {
        self.interaction.map_or(0.0, |i| i.offset.get())
    }

    /// Hit-tests the page at `point` and updates what's hovered: the
    /// element state, the hovered link and the cursor. Returns the link
    /// under the point.
    fn pointer_at(&mut self, point: Point) -> Option<NodeId> {
        self.pointer.viewport = Some(Point::new(point.x, point.y - self.offset()));
        self.pointer.tested = Some(point);
        let rendered = self.live()?;
        let document = &rendered.page.document;
        let hit = rendered.layout.hit_test(point.x as f32, point.y as f32);
        let node = hit.map(|hit| hit.node);
        let link = node.and_then(|node| link_at(document, node));
        let cursor = match node.and_then(|node| rendered.styles().get(node)) {
            Some(style) if style.cursor != Cursor::Auto => style.cursor,
            _ if hit.is_some_and(|hit| hit.text_offset.is_some()) => Cursor::Text,
            _ => Cursor::Default,
        };
        let url = link.and_then(|link| link_url(document, link));
        self.pointer.cursor = cursor;
        if let Some(interaction) = self.interaction {
            set_if_changed(interaction.hovered_link, url);
            set_if_changed(interaction.cursor, cursor);
        }
        self.set_elements(ElementState {
            hovered: node,
            ..self.pointer.elements
        });
        link
    }

    /// Forgets the pointer, as when it leaves the page.
    fn pointer_left(&mut self) {
        self.pointer.viewport = None;
        self.pointer.tested = None;
        self.pointer.cursor = Cursor::Auto;
        if let Some(interaction) = self.interaction {
            set_if_changed(interaction.hovered_link, None);
            set_if_changed(interaction.cursor, Cursor::Auto);
        }
        self.set_elements(ElementState {
            hovered: None,
            ..self.pointer.elements
        });
    }

    /// Handles the pointer moving to page point `point`, or, for a
    /// `synthetic` move, the page moving under a still pointer. A page
    /// scrolled under the pointer is hovered only once it settles:
    /// hovering each element that passes under the pointer would restyle
    /// the page for every one, so browsers wait too. A new page showing
    /// under the pointer is hovered at once.
    fn pointer_moved(&mut self, point: Point, synthetic: bool) {
        let scrolled = synthetic
            && self.pointer.tested.is_some_and(|tested| tested != point)
            && self.pointer.press.is_none();
        if scrolled && !self.scrolling.settled(point) {
            return;
        }
        self.pointer_at(point);
    }

    /// Changes the element state, redrawing (and so restyling) if that
    /// could change how the page looks.
    fn set_elements(&mut self, elements: ElementState) {
        if elements == self.pointer.elements {
            return;
        }
        self.pointer.elements = elements;
        if self
            .live()
            .is_some_and(|r| !r.holds_for(elements, &r.media))
        {
            request_redraw();
        }
    }

    /// Follows `link`, a link on the shown page.
    fn follow(&self, link: NodeId, modifiers: Modifiers) {
        let (Some(interaction), Some(rendered)) = (self.interaction, self.live()) else {
            return;
        };
        let document = &rendered.page.document;
        let Some(url) = link_url(document, link) else {
            return;
        };
        if modifiers.command() {
            interaction.navigator.open_background_tab(url);
            return;
        }
        if let Some(fragment) = same_document_fragment(document, &url) {
            // Scrolls without loading or adding to the history.
            if let Some(y) = fragment_top(&rendered.layout, document, &fragment) {
                interaction.offset.set(f64::from(y));
            }
            return;
        }
        interaction.navigator.navigate(url);
    }
}

impl Widget for PageCanvasWidget {
    fn layout(&mut self, cx: &mut LayoutCx, constraints: Constraints) -> Size {
        let width = if constraints.max.width.is_finite() {
            constraints.max.width as f32
        } else {
            800.0
        };
        let page = self.current.borrow().clone();
        if self.pointer.page != Some(Rc::as_ptr(&page)) {
            self.pointer = PointerState {
                page: Some(Rc::as_ptr(&page)),
                viewport: self.pointer.viewport,
                ..PointerState::default()
            };
            // Hover what's under the pointer on the new page.
            if self.pointer.viewport.is_some() {
                request_pointer_move();
            }
        }
        let state = self.pointer.elements;
        let media = Media {
            width,
            height: if constraints.min.height > 0.0 {
                constraints.min.height as f32
            } else {
                Media::default().height
            },
            color_scheme: self.shown_on.color_scheme,
            resolution: self.shown_on.resolution,
        };
        let images = page.images.revision();
        let sheets = page.sheets.revision();
        let stale = self.rendered.as_ref().is_none_or(|r| {
            !Rc::ptr_eq(&r.page, &page)
                || r.width != width
                || r.images != images
                || r.sheets != sheets
                || !r.holds_for(state, &media)
        });
        if let Some(rendered) = &mut self.rendered
            && !stale
        {
            rendered.state = state;
            rendered.media = media;
        }
        if stale {
            // Only a state change that changes how selectors match gets
            // here, such as hovering a link with an `a:hover` rule, but it
            // restyles and lays out the whole page, which big pages feel.
            // The page's own styles are for the default media and no state.
            let own = page.styles();
            let unchanged = own.hold_for_state(&page.document, ElementState::default(), state)
                && own.hold_for_media(&media);
            let styles = if unchanged {
                own
            } else {
                Arc::new(compute_styles_with(
                    &page.document,
                    &page.sheets.author(),
                    &media,
                    state,
                ))
            };
            let layout = self.engine.layout_with_images(
                &mut cx.font_cx,
                &page.document,
                &styles,
                width,
                media.height,
                &*page.images,
            );
            self.rendered = Some(Rendered {
                width,
                height: layout.height,
                list: DisplayList::build_with_images(&layout, &|url| page.images.get(url)),
                layout,
                state,
                media,
                images,
                sheets,
                styles,
                page,
            });
        }
        let height = self.rendered.as_ref().map_or(0.0, |r| f64::from(r.height));
        self.viewport_height = constraints.min.height;
        self.size = Size::new(f64::from(width), height.max(constraints.min.height));
        self.size
    }

    fn paint(&mut self, cx: &mut PaintCx, origin: Point) {
        let shown_on = Shown {
            color_scheme: match cx.appearance {
                Appearance::Light => ColorScheme::Light,
                Appearance::Dark => ColorScheme::Dark,
            },
            resolution: cx.transform.as_coeffs()[0] as f32,
        };
        if (shown_on.color_scheme, shown_on.resolution)
            != (self.shown_on.color_scheme, self.shown_on.resolution)
        {
            // Lay out again for them, if they change the styles.
            self.shown_on = shown_on;
            request_redraw();
        }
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
        // Only what's in view is painted: a long page's whole display list
        // can be more than Vello takes in a frame, which then draws
        // nothing.
        let transform = cx.transform * Affine::translate(origin.to_vec2());
        if self.viewport_height > 0.0 {
            let visible = prism_layout::Rect::new(
                0.0,
                self.offset() as f32,
                self.size.width as f32,
                self.viewport_height as f32,
            );
            rendered.list.paint_within(cx.scene, transform, visible);
        } else {
            rendered.list.paint(cx.scene, transform);
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) {
        match *event {
            Event::PointerMove {
                position,
                synthetic,
            } => {
                self.pointer_moved(position, synthetic);
                // Asked on every move, or the window shows the arrow.
                cx.set_cursor(pointer_cursor(self.pointer.cursor));
            }
            Event::PointerLeave => self.pointer_left(),
            Event::PointerDown {
                position,
                modifiers,
                ..
            } => {
                let link = self.pointer_at(position);
                self.pointer.press = Some(Press { link, modifiers });
                self.set_elements(ElementState {
                    active: self.pointer.elements.hovered,
                    ..self.pointer.elements
                });
            }
            Event::PointerUp(point) => {
                let Some(press) = self.pointer.press.take() else {
                    return;
                };
                self.set_elements(ElementState {
                    active: None,
                    ..self.pointer.elements
                });
                let link = self.pointer_at(point);
                if let Some(link) = link
                    && press.link == Some(link)
                {
                    self.follow(link, press.modifiers);
                }
            }
            Event::Scroll { .. } | Event::KeyDown { .. } => {}
        }
    }

    /// The page as a group labelled "Page", whose bounds show how far it's
    /// scrolled.
    fn semantics(&self, origin: Point) -> Option<Node> {
        Some(Node::new(Role::Group, Rect::from_origin_size(origin, self.size)).label("Page"))
    }
}

/// What the pointer shows for a CSS `cursor`: `none` hides it. `auto`
/// should have been resolved already; it gets the arrow.
///
/// `Cursor` here is the CSS keyword, `prism_css::Cursor`, which this
/// module imports over the FernUI prelude's; FernUI's is named in full.
fn pointer_cursor(cursor: Cursor) -> fernui::Cursor {
    let icon = match cursor {
        Cursor::None => return fernui::Cursor::Hidden,
        Cursor::Auto | Cursor::Default => CursorIcon::Default,
        Cursor::ContextMenu => CursorIcon::ContextMenu,
        Cursor::Help => CursorIcon::Help,
        Cursor::Pointer => CursorIcon::Pointer,
        Cursor::Progress => CursorIcon::Progress,
        Cursor::Wait => CursorIcon::Wait,
        Cursor::Cell => CursorIcon::Cell,
        Cursor::Crosshair => CursorIcon::Crosshair,
        Cursor::Text => CursorIcon::Text,
        Cursor::VerticalText => CursorIcon::VerticalText,
        Cursor::Alias => CursorIcon::Alias,
        Cursor::Copy => CursorIcon::Copy,
        Cursor::Move => CursorIcon::Move,
        Cursor::NoDrop => CursorIcon::NoDrop,
        Cursor::NotAllowed => CursorIcon::NotAllowed,
        Cursor::Grab => CursorIcon::Grab,
        Cursor::Grabbing => CursorIcon::Grabbing,
        Cursor::EResize => CursorIcon::EResize,
        Cursor::NResize => CursorIcon::NResize,
        Cursor::NeResize => CursorIcon::NeResize,
        Cursor::NwResize => CursorIcon::NwResize,
        Cursor::SResize => CursorIcon::SResize,
        Cursor::SeResize => CursorIcon::SeResize,
        Cursor::SwResize => CursorIcon::SwResize,
        Cursor::WResize => CursorIcon::WResize,
        Cursor::EwResize => CursorIcon::EwResize,
        Cursor::NsResize => CursorIcon::NsResize,
        Cursor::NeswResize => CursorIcon::NeswResize,
        Cursor::NwseResize => CursorIcon::NwseResize,
        Cursor::ColResize => CursorIcon::ColResize,
        Cursor::RowResize => CursorIcon::RowResize,
        Cursor::AllScroll => CursorIcon::AllScroll,
        Cursor::ZoomIn => CursorIcon::ZoomIn,
        Cursor::ZoomOut => CursorIcon::ZoomOut,
    };
    fernui::Cursor::Icon(icon)
}

/// Sets `signal` to `value` unless it already holds it, so readers don't
/// re-run for nothing.
fn set_if_changed<T: PartialEq + 'static>(signal: Signal<T>, value: T) {
    if signal.with(|current| *current != value) {
        signal.set(value);
    }
}

/// The link `node` is in: the nearest `<a>` or `<area>` with an `href`,
/// from `node` up.
fn link_at(document: &Document, node: NodeId) -> Option<NodeId> {
    let mut current = Some(node);
    while let Some(id) = current {
        if let Some(element) = document.node(id).as_element()
            && (element.is_html("a") || element.is_html("area"))
            && element.attr("href").is_some()
        {
            return Some(id);
        }
        current = document.node(id).parent();
    }
    None
}

/// Where `link` goes: its `href` resolved against the document's base
/// URL. `None` for `javascript:` URLs, which are ignored without
/// scripting, and for hrefs that don't resolve.
fn link_url(document: &Document, link: NodeId) -> Option<Url> {
    let href = document.node(link).as_element()?.attr("href")?;
    let href = href.trim_matches(|c: char| c.is_ascii_whitespace());
    let url = document.resolve(href)?;
    (url.scheme() != "javascript").then_some(url)
}

/// The fragment `url` points to, if it's the document's own URL apart
/// from the fragment.
fn same_document_fragment(document: &Document, url: &Url) -> Option<String> {
    let fragment = url.fragment()?;
    let mut here = document.url.clone()?;
    here.set_fragment(None);
    let mut there = url.clone();
    there.set_fragment(None);
    (here == there).then(|| fragment.to_owned())
}

/// Where the page scrolls to for `fragment`: the top for an empty one or
/// `top`, or else the top of the box of the element with that id (or of
/// the `<a>` with that name), or of the nearest element around it with a
/// box of its own.
fn fragment_top(layout: &PageLayout, document: &Document, fragment: &str) -> Option<f32> {
    let decoded = percent_decode(fragment);
    if decoded.is_empty() || decoded.eq_ignore_ascii_case("top") {
        return Some(0.0);
    }
    let target = document.element_by_id(&decoded).or_else(|| {
        document.descendants(NodeId::DOCUMENT).find(|&id| {
            document
                .node(id)
                .as_element()
                .is_some_and(|e| e.is_html("a") && e.attr("name") == Some(&decoded))
        })
    })?;
    let mut current = Some(target);
    while let Some(id) = current {
        if let Some(top) = box_top(layout, id) {
            return Some(top);
        }
        current = document.node(id).parent();
    }
    None
}

/// The top of `node`'s block box, or of the first piece of its inline
/// box, if it has one that draws.
fn box_top(layout: &PageLayout, node: NodeId) -> Option<f32> {
    let root = layout.root.as_ref()?;
    if root.node == Some(node) {
        return Some(root.border_rect.y);
    }
    layout.fragments().find_map(|fragment| match fragment {
        Fragment::Box(fragment) => (fragment.node == Some(node)).then_some(fragment.border_rect.y),
        Fragment::Text(text) => text
            .inlines
            .iter()
            .find(|inline| inline.node == node)
            .and_then(|inline| inline.rects.first())
            .map(|piece| piece.rect.y),
        Fragment::Marker(_) => None,
    })
}

/// `text` with `%xx` escapes decoded as UTF-8, as fragments are matched.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| char::from(b).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(&hi), Some(&lo)) = (bytes.get(i + 1), bytes.get(i + 2))
            && let (Some(hi), Some(lo)) = (hex(hi), hex(lo))
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A snapshot of `page` alone, `width` wide and as tall as it lays out in
/// a window with `appearance` (up to 8192 px), for comparing pages with
/// other browsers'. With a `viewport_height`, the page is laid out in a
/// viewport that tall, and the snapshot is at least that tall.
pub fn page_snapshot(
    page: Rc<Page>,
    width: f64,
    viewport_height: Option<f64>,
    appearance: Appearance,
) -> fernui::Snapshot {
    let default_height = f64::from(Media::default().height);
    let media = Media {
        width: width as f32,
        height: viewport_height.unwrap_or(default_height) as f32,
        color_scheme: match appearance {
            Appearance::Light => ColorScheme::Light,
            Appearance::Dark => ColorScheme::Dark,
        },
        ..Media::default()
    };
    let styles = compute_styles_with(
        &page.document,
        &page.sheets.author(),
        &media,
        ElementState::default(),
    );
    let height = LayoutEngine::new()
        .layout_with_images(
            &mut fernui::parley::FontContext::new(),
            &page.document,
            &styles,
            width as f32,
            media.height,
            &*page.images,
        )
        .height;
    let mut snapshot = fernui::Snapshot::new(
        // Filling the snapshot gives the page its viewport height, as the
        // scroll view does in a window.
        PageCanvas::new(move || page.clone()).fill(),
        width,
        // GPUs take textures up to 8192 px; longer pages are cut off.
        f64::from(height)
            .ceil()
            .max(viewport_height.unwrap_or(0.0))
            .clamp(100.0, 8192.0),
        1.0,
    )
    .appearance(appearance);
    // The page learns the appearance as it's painted, and restyles for it
    // on the next frame.
    snapshot.frame();
    snapshot
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    const WIDTH: f64 = 800.0;

    fn repo() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// Renders `test-pages/<name>.html` at its full height to
    /// `target/snapshots/pages/<name>.png`, and returns the RGBA pixels.
    fn render(name: &str) -> (Vec<u8>, u32, u32) {
        render_in(name, Appearance::Light, name)
    }

    /// Like [`render`], in a window with `appearance`, saved as
    /// `<out>.png`.
    fn render_in(name: &str, appearance: Appearance, out: &str) -> (Vec<u8>, u32, u32) {
        let path = repo().join(format!("test-pages/{name}.html"));
        let html = std::fs::read_to_string(&path).unwrap();
        let url = prism_net::Url::from_file_path(&path).unwrap();
        let page = Rc::new(Page::from_html(&html, Some(url)));
        assert!(!page.failed, "{name} didn't load");
        // Load the page's images from disk, as the navigator would.
        for url in page.images.urls().to_vec() {
            if let Ok(bytes) = url
                .to_file_path()
                .and_then(|p| std::fs::read(p).map_err(drop))
                && let Ok(image) = prism_image::decode(&bytes, None)
            {
                page.images.insert(url, image);
            }
        }
        let mut snapshot = page_snapshot(page, WIDTH, None, appearance);
        let png = snapshot.render_png().expect("render failed");
        let dir = repo().join("target/snapshots/pages");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{out}.png")), &png).unwrap();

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
    fn custom_properties_page_is_all_green() {
        // The last bar is transparent over a green box, so it counts too.
        assert_bars_green("custom-properties", 12);
    }

    #[test]
    fn media_queries_page_is_all_green() {
        assert_bars_green("media-queries", 13);
    }

    #[test]
    fn media_queries_follow_the_appearance() {
        const AMBER: [u8; 3] = [0xff, 0xf8, 0xe1];
        const NAVY: [u8; 3] = [0x1a, 0x23, 0x7e];
        let (light, ..) = render_in("media-queries", Appearance::Light, "media-queries");
        let (dark, ..) = render_in("media-queries", Appearance::Dark, "media-queries-dark");
        assert!(count(&light, AMBER) > 10_000 && count(&light, NAVY) == 0);
        assert!(count(&dark, NAVY) > 10_000 && count(&dark, AMBER) == 0);
    }

    #[test]
    fn positioning_page_is_all_green() {
        assert_bars_green("positioning", 11);
    }

    #[test]
    fn sizing_page_is_all_green() {
        assert_bars_green("sizing", 9);
    }

    #[test]
    fn images_page_draws_its_images() {
        const BADGE: [u8; 3] = [0x6a, 0x1b, 0x9a];
        const CHECKER: [u8; 3] = [0x2e, 0x7d, 0x32];
        let (pixels, ..) = render("images");
        // Four badges, one of them squashed, and a 64px checker half green.
        assert!(count(&pixels, BADGE) > 4_000, "{}", count(&pixels, BADGE));
        // Scaling up smooths the checker, leaving few pixels exactly green.
        assert!(count(&pixels, CHECKER) > 100, "{}", count(&pixels, CHECKER));
    }

    #[test]
    fn backgrounds_page_draws_sprites_and_gradients() {
        const SPRITE_BLUE: [u8; 3] = [0x15, 0x65, 0xc0];
        let (pixels, ..) = render("backgrounds");
        // The sprite's blue circle, and the first gradient's blue end.
        assert!(
            count(&pixels, SPRITE_BLUE) > 800,
            "{}",
            count(&pixels, SPRITE_BLUE)
        );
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
            "links",
            "inline-block",
            "form-controls",
            "floats",
            "generated-content",
            "columns",
        ] {
            let (pixels, width, height) = render(name);
            assert!(height > 300, "{name} is only {height}px tall");
            // Something other than the white canvas was drawn.
            let white = count(&pixels, [255, 255, 255]);
            assert!(white < (width * height) as usize, "{name} is blank");
        }
    }
}
