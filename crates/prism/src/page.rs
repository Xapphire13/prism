//! Building what a tab shows: a parsed, styled document, from a fetched
//! response, the shell's own pages, or an explanation of what went wrong.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use prism_css::{AuthorSheets, ElementState, Media, Styles, Stylesheet, compute_styles_with};
use prism_dom::{Document, Encoding, NodeId, Refresh, Url, decode_html, parse_refresh};
use prism_image::Image;
use prism_net::{ContentType, Response};

use crate::address::WELCOME;

const WELCOME_HTML: &str = include_str!("../pages/welcome.html");

/// A loaded page: its document and computed styles, ready to lay out.
pub struct Page {
    /// The `<title>`, if it has one.
    pub title: Option<String>,
    /// Shared, so styles can be computed off the UI thread as style
    /// sheets arrive.
    pub document: Arc<Document>,
    /// The encoding the document was decoded from, which its style sheets
    /// fall back to.
    pub encoding: &'static Encoding,
    /// The page's style sheets, which load after it's parsed, and the
    /// styles they give.
    pub sheets: Arc<PageSheets>,
    /// The images the page uses, which load after it's shown.
    pub images: Arc<PageImages>,
    /// Whether loading failed, or what loaded can't be shown, so the
    /// document explains why.
    pub failed: bool,
    /// Where the page asks to go next, and when: from a `Refresh` header,
    /// or else its `<meta http-equiv="refresh">`.
    pub refresh: Option<Refresh>,
}

impl std::fmt::Debug for Page {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Page")
            .field("title", &self.title)
            .field("failed", &self.failed)
            .field("refresh", &self.refresh)
            .finish_non_exhaustive()
    }
}

impl Page {
    /// Parses and styles `html`, fetched from `url` if it was fetched.
    pub fn from_html(html: &str, url: Option<Url>) -> Self {
        Self::from_decoded(html, url, utf8())
    }

    /// Like [`from_html`](Self::from_html), for HTML decoded from
    /// `encoding`.
    pub fn from_decoded(html: &str, url: Option<Url>, encoding: &'static Encoding) -> Self {
        let mut document = Document::parse_html(html);
        document.url = url;
        let sheets = PageSheets::new(&document);
        let images = PageImages::new(image_urls(&document, &sheets.styles()));
        Self {
            title: title(&document),
            refresh: document.refresh(),
            images: Arc::new(images),
            sheets: Arc::new(sheets),
            document: Arc::new(document),
            encoding,
            failed: false,
        }
    }

    /// The page's computed styles, for the default media with nothing
    /// hovered, from the style sheets loaded so far.
    pub fn styles(&self) -> Arc<Styles> {
        self.sheets.styles()
    }

    /// An empty page, e.g. for a tab whose first page is still loading.
    pub fn blank() -> Self {
        Self::from_html("", None)
    }

    /// One of the shell's own pages: `prism://welcome`, `about:blank`, or
    /// an error page for any other.
    pub fn internal(url: &Url) -> Self {
        match url.as_str() {
            WELCOME => Self::from_html(WELCOME_HTML, Some(url.clone())),
            "about:blank" => Self::from_html("", Some(url.clone())),
            _ => Self::error(url, &format!("Prism has no page called {url}.")),
        }
    }

    /// The page a response holds: HTML decoded by its declared encoding,
    /// other text shown as it is, and anything else explained. Responses
    /// without a `Content-Type` are sniffed.
    pub fn from_response(response: Response) -> Self {
        let header = response.header("refresh").map(str::to_owned);
        let mut page = Self::from_response_body(response);
        // The header is seen before the document's own refresh, so wins.
        if let Some(refresh) =
            header.and_then(|value| parse_refresh(&value, page.document.base_url().as_ref()))
            && !page.failed
        {
            page.refresh = Some(refresh);
        }
        page
    }

    fn from_response_body(response: Response) -> Self {
        let content_type = response
            .content_type
            .clone()
            .unwrap_or_else(|| ContentType::sniff(&response.body));
        let charset = content_type.charset.as_deref();
        if content_type.is_html() || content_type.essence == "application/xhtml+xml" {
            let (html, encoding) = decode_html(&response.body, charset);
            Self::from_decoded(&html, Some(response.url), encoding)
        } else if content_type.is_text() {
            let encoding = charset
                .and_then(|label| Encoding::for_label(label.as_bytes()))
                .unwrap_or_else(utf8);
            // `decode` honours a byte order mark over the label.
            let (text, _, _) = encoding.decode(&response.body);
            Self::from_html(&text_document(&text), Some(response.url))
        } else {
            let message = format!("Prism can't show {} files yet.", content_type.essence);
            Self::error(&response.url, &message)
        }
    }

    /// A page explaining why `url` couldn't be shown.
    pub fn error(url: &Url, message: &str) -> Self {
        Self {
            failed: true,
            ..Self::from_html(&error_html(message), Some(url.clone()))
        }
    }

    /// A page explaining that `url` failed to load, and why.
    pub fn load_failed(url: &Url, reason: &dyn std::fmt::Display) -> Self {
        let place = match url.to_file_path() {
            Ok(path) if url.scheme() == "file" => path.display().to_string(),
            _ => url.to_string(),
        };
        Self::error(url, &format!("Couldn't open {place}: {reason}."))
    }
}

fn utf8() -> &'static Encoding {
    Encoding::for_label(b"utf-8").expect("utf-8 is an encoding label")
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// A document showing `text` as it is, wrapping long lines.
fn text_document(text: &str) -> String {
    format!(
        "<!DOCTYPE html><style>pre {{ white-space: pre-wrap; margin: 8px; font-size: 13px }}</style>\
         <pre>{}</pre>",
        escape(text)
    )
}

/// A document explaining why a page couldn't be shown.
fn error_html(message: &str) -> String {
    let message = escape(message);
    format!(
        "<!DOCTYPE html><style>body {{ font-family: system-ui, sans-serif; margin: 48px; color: #555 }} \
         h1 {{ font-size: 22px; color: #222; margin: 0 0 12px }}</style>\
         <h1>This page couldn't be loaded</h1><p>{message}</p>"
    )
}

/// A page's style sheets: its `<style>` elements, and the linked and
/// imported sheets loaded so far, with the styles they give. The page is
/// restyled as each round of sheets arrives.
pub struct PageSheets {
    state: Mutex<SheetState>,
}

struct SheetState {
    /// Linked and imported sheets that have loaded, by URL. One that
    /// failed to load is empty.
    loaded: HashMap<Url, Arc<Stylesheet>>,
    /// Those asked for, loaded or not.
    requested: HashSet<Url>,
    author: AuthorSheets,
    styles: Arc<Styles>,
    /// Bumped whenever the styles change.
    revision: u64,
    /// The task loading sheets, stopped if the page goes away first.
    task: Option<fernui::TaskHandle>,
}

impl PageSheets {
    /// The sheets of `document` before any have loaded, and its styles
    /// from its `<style>` elements alone.
    pub fn new(document: &Document) -> Self {
        let author = AuthorSheets::collect(document, &|_| None);
        let styles = default_styles(document, &author);
        Self {
            state: Mutex::new(SheetState {
                loaded: HashMap::new(),
                requested: HashSet::new(),
                author,
                styles: Arc::new(styles),
                revision: 0,
                task: None,
            }),
        }
    }

    /// The styles for the default media with nothing hovered.
    pub fn styles(&self) -> Arc<Styles> {
        self.lock().styles.clone()
    }

    /// The author sheets, to compute styles for other media and states.
    pub fn author(&self) -> AuthorSheets {
        self.lock().author.clone()
    }

    /// Changes whenever sheets arrive and change the styles.
    pub fn revision(&self) -> u64 {
        self.lock().revision
    }

    /// The linked and imported sheets the page needs that haven't been
    /// asked for yet, now marked as asked for.
    pub fn take_wanted(&self) -> Vec<Url> {
        let mut state = self.lock();
        let wanted: Vec<Url> = state
            .author
            .missing()
            .iter()
            .filter(|url| !state.requested.contains(url))
            .cloned()
            .collect();
        state.requested.extend(wanted.iter().cloned());
        wanted
    }

    /// Adds sheets that have loaded (empty for one that failed).
    pub fn insert(&self, sheets: impl IntoIterator<Item = (Url, Arc<Stylesheet>)>) {
        self.lock().loaded.extend(sheets);
    }

    /// Collects `document`'s author sheets again with those loaded, and
    /// recomputes its styles. It's the full cascade, so call it off the UI
    /// thread.
    pub fn restyle(&self, document: &Document) {
        let loaded = self.lock().loaded.clone();
        let author = AuthorSheets::collect(document, &|url| loaded.get(url).cloned());
        let styles = default_styles(document, &author);
        let mut state = self.lock();
        state.author = author;
        state.styles = Arc::new(styles);
        state.revision += 1;
    }

    /// Keeps `task`, which loads the sheets, to stop it if the page goes
    /// away.
    pub fn track(&self, task: fernui::TaskHandle) {
        self.lock().task = Some(task);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, SheetState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Drop for PageSheets {
    fn drop(&mut self) {
        if let Some(task) = self.lock().task.take() {
            task.abort();
        }
    }
}

fn default_styles(document: &Document, author: &AuthorSheets) -> Styles {
    compute_styles_with(document, author, &Media::default(), ElementState::default())
}

/// The images a page uses, which load in the background once it's shown.
/// Layout and painting use those that have loaded, and the page is laid
/// out again as each arrives.
pub struct PageImages {
    state: Mutex<ImageState>,
}

#[derive(Default)]
struct ImageState {
    /// The images to load, in the order they were found.
    urls: Vec<Url>,
    /// How many of `urls` have started loading.
    started: usize,
    loaded: HashMap<Url, Image>,
    /// Bumped whenever an image arrives.
    revision: u64,
    /// The tasks loading images, stopped if the page goes away first.
    tasks: Vec<fernui::TaskHandle>,
}

impl PageImages {
    pub fn new(urls: Vec<Url>) -> Self {
        Self {
            state: Mutex::new(ImageState {
                urls,
                ..ImageState::default()
            }),
        }
    }

    /// The images to load.
    #[cfg(test)]
    pub fn urls(&self) -> Vec<Url> {
        self.lock().urls.clone()
    }

    /// Adds images the page uses, such as those a style sheet that arrived
    /// late gives elements, if they aren't there already.
    pub fn add(&self, urls: Vec<Url>) {
        let mut state = self.lock();
        for url in urls {
            if !state.urls.contains(&url) {
                state.urls.push(url);
            }
        }
    }

    /// The images not yet started loading, now marked as started.
    pub fn take_unstarted(&self) -> Vec<Url> {
        let mut state = self.lock();
        let start = state.started;
        state.started = state.urls.len();
        state.urls[start..].to_vec()
    }

    /// The decoded image at `url`, if it has loaded.
    pub fn get(&self, url: &Url) -> Option<Image> {
        self.lock().loaded.get(url).cloned()
    }

    /// Adds a loaded image.
    pub fn insert(&self, url: Url, image: Image) {
        let mut state = self.lock();
        state.loaded.insert(url, image);
        state.revision += 1;
    }

    /// Changes whenever an image arrives, so a page laid out at another
    /// revision may need laying out again.
    pub fn revision(&self) -> u64 {
        self.lock().revision
    }

    /// Keeps `task`, which loads an image, to stop it if the page goes
    /// away.
    pub fn track(&self, task: fernui::TaskHandle) {
        self.lock().tasks.push(task);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ImageState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl prism_layout::Images for PageImages {
    fn natural_size(&self, url: &Url) -> Option<(f32, f32)> {
        self.lock()
            .loaded
            .get(url)
            .map(|image| (image.natural_width, image.natural_height))
    }
}

impl Drop for PageImages {
    fn drop(&mut self) {
        for task in self.lock().tasks.drain(..) {
            task.abort();
        }
    }
}

/// The images `document` uses: its `<img>` sources and the background
/// images of elements and pseudo-elements that are shown, resolved, once
/// each.
pub fn image_urls(document: &Document, styles: &Styles) -> Vec<Url> {
    let mut urls: Vec<Url> = Vec::new();
    let mut add = |url: Url| {
        if !urls.contains(&url) {
            urls.push(url);
        }
    };
    for id in document.descendants(NodeId::DOCUMENT) {
        let Some(element) = document.node(id).as_element() else {
            continue;
        };
        if element.is_html("img")
            && let Some(url) = element
                .attr("src")
                .map(str::trim)
                .filter(|src| !src.is_empty())
                .and_then(|src| document.resolve(src))
        {
            add(url);
        }
        // The element's own background images, and its ::before and
        // ::after's.
        let shown = [
            styles.get(id),
            styles.pseudo(id, prism_css::PseudoElement::Before),
            styles.pseudo(id, prism_css::PseudoElement::After),
        ];
        for style in shown
            .into_iter()
            .flatten()
            .filter(|style| style.display != prism_css::Display::None)
        {
            for image in style.background_image.iter() {
                if let Some(url) = image.url() {
                    add(url.clone());
                }
            }
        }
    }
    urls
}

/// The page's `<title>`, trimmed.
fn title(document: &Document) -> Option<String> {
    document
        .descendants(NodeId::DOCUMENT)
        .find(|&id| {
            document
                .node(id)
                .as_element()
                .is_some_and(|e| e.is_html("title"))
        })
        .map(|id| document.text_content(id).trim().to_owned())
        .filter(|title| !title.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::welcome;

    fn response(content_type: Option<&str>, body: &[u8]) -> Response {
        Response {
            url: Url::parse("https://example.com/page").unwrap(),
            redirects: Vec::new(),
            status: 200,
            status_text: "OK".to_owned(),
            headers: Vec::new(),
            content_type: content_type.and_then(ContentType::parse),
            body: body.to_vec(),
        }
    }

    fn body_text(page: &Page) -> String {
        page.document.text_content(page.document.body().unwrap())
    }

    #[test]
    fn welcome_page_has_a_title() {
        let page = Page::internal(&welcome());
        assert_eq!(page.title.as_deref(), Some("Welcome to Prism"));
        assert!(!page.failed);
        assert_eq!(page.document.url, Some(welcome()));
    }

    #[test]
    fn unknown_internal_pages_explain_themselves() {
        let page = Page::internal(&Url::parse("prism://nowhere").unwrap());
        assert!(page.failed);
        assert!(body_text(&page).contains("prism://nowhere"));
        assert!(!Page::internal(&Url::parse("about:blank").unwrap()).failed);
    }

    #[test]
    fn html_responses_decode_by_their_charset() {
        let page = Page::from_response(response(
            Some("text/html; charset=windows-1252"),
            b"<title>Caf\xe9</title>",
        ));
        assert_eq!(page.title.as_deref(), Some("Café"));
        assert_eq!(
            page.document.url.as_ref().unwrap().as_str(),
            "https://example.com/page"
        );

        let page = Page::from_response(response(
            Some("text/html"),
            b"<meta charset=shift_jis><title>\x93\xfa\x96\x7b</title>",
        ));
        assert_eq!(page.title.as_deref(), Some("日本"));
    }

    #[test]
    fn untyped_responses_are_sniffed() {
        let page = Page::from_response(response(None, b"<!doctype html><title>Sniffed</title>"));
        assert_eq!(page.title.as_deref(), Some("Sniffed"));
        let text = Page::from_response(response(None, b"just <words>"));
        assert_eq!(body_text(&text), "just <words>");
    }

    #[test]
    fn text_responses_are_shown_as_text() {
        let page = Page::from_response(response(Some("text/plain"), b"line one\n<b>two</b>"));
        assert!(!page.failed);
        assert_eq!(page.title, None);
        assert_eq!(body_text(&page), "line one\n<b>two</b>");
    }

    #[test]
    fn other_responses_explain_they_cant_be_shown() {
        let page = Page::from_response(response(Some("image/png"), b"\x89PNG"));
        assert!(page.failed);
        assert!(body_text(&page).contains("image/png"));
    }

    #[test]
    fn failed_loads_name_the_file_or_address() {
        let file = Url::from_file_path("/no/such/<page>.html").unwrap();
        let page = Page::load_failed(&file, &"the file doesn't exist");
        assert!(page.failed);
        assert!(body_text(&page).contains("/no/such/<page>.html"));

        let remote = Url::parse("https://example.com/").unwrap();
        let page = Page::load_failed(&remote, &"the server took too long to respond");
        assert!(body_text(&page).contains("https://example.com/"));
    }

    #[test]
    fn pages_ask_to_refresh() {
        let html =
            b"<noscript><meta http-equiv=refresh content='0; url=&quot;/html&quot;'></noscript>";
        let page = Page::from_response(response(Some("text/html"), html));
        let refresh = page.refresh.unwrap();
        assert_eq!(refresh.delay, 0.0);
        assert_eq!(refresh.url.as_str(), "https://example.com/html");
        // A `Refresh` header wins over the document's.
        let mut with_header = response(Some("text/html"), html);
        with_header
            .headers
            .push(("refresh".to_owned(), "5; url=/later".to_owned()));
        let refresh = Page::from_response(with_header).refresh.unwrap();
        assert_eq!(
            (refresh.delay, refresh.url.as_str()),
            (5.0, "https://example.com/later")
        );
        assert_eq!(Page::from_html("<p>x", None).refresh, None);
    }

    #[test]
    fn pages_load_their_pseudo_elements_background_images() {
        let page = Page::from_html(
            "<style>p::after { content: ' '; background-image: url(chevron.png) } \
             p::before { background-image: url(unused.png) }</style><p>x",
            Some(Url::parse("https://example.com/").unwrap()),
        );
        let urls: Vec<String> = page.images.urls().iter().map(Url::to_string).collect();
        // A ::before without content generates nothing, so needs nothing.
        assert_eq!(urls, ["https://example.com/chevron.png"]);
    }
}
