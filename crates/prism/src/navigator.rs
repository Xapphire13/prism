//! Loads pages for the [`Browser`]: fetches what it asks for in the
//! background, builds each page off the UI thread, and reports back.
//!
//! The shell changes the browser through a [`Navigator`] rather than
//! directly, so every change's loads start and its cancelled loads stop.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Poll, Waker};
use std::time::Duration;

use fernui::TaskHandle;
use fernui::prelude::*;
use prism_css::{Stylesheet, decode_stylesheet};
use prism_dom::{Document, Encoding, QuirksMode};
use prism_net::{Destination, Fetcher, NetError, Request};

use crate::address::Typed;
use crate::browser::{Browser, LoadId, LoadOutcome, LoadRequest, TabId};
use crate::page::{Page, PageImages, PageSheets, image_urls};

/// How long a page's style sheets may hold up showing it. Those still
/// loading then restyle the page when they arrive.
const STYLESHEET_DEADLINE: Duration = Duration::from_secs(2);

/// The browser's state and the loads it has in flight. It's `Copy`, so
/// views and their closures each keep one.
#[derive(Clone, Copy)]
pub struct Navigator {
    pub browser: Signal<Browser>,
    loads: Signal<Loads>,
    /// How far each load has got, from 0 to 1, or `None` while that isn't
    /// known. Apart from `browser`, so progress doesn't re-run everything
    /// that reads it.
    progress: Signal<HashMap<LoadId, Option<f64>>>,
}

struct Loads {
    fetcher: Fetcher,
    /// Each load's task and the task watching its progress.
    tasks: HashMap<LoadId, [TaskHandle; 2]>,
}

impl Navigator {
    /// A browser with one tab going to `to`, fetching with `fetcher`.
    pub fn new(fetcher: Fetcher, to: impl Into<Typed>) -> Self {
        let navigator = Self {
            browser: signal(Browser::new(to)),
            loads: signal(Loads {
                fetcher,
                tasks: HashMap::new(),
            }),
            progress: signal(HashMap::new()),
        };
        navigator.update(|_| {});
        navigator
    }

    /// Changes the browser, then starts the loads it asked for and stops
    /// the ones it cancelled.
    pub fn update(self, change: impl FnOnce(&mut Browser)) {
        let mut work = (Vec::new(), Vec::new());
        self.browser.update(|browser| {
            change(browser);
            work = (browser.take_requests(), browser.take_cancelled());
        });
        let (requests, cancelled) = work;
        for id in cancelled {
            self.forget(id);
        }
        for request in requests {
            self.start(request);
        }
    }

    pub fn navigate(self, to: impl Into<Typed>) {
        self.update(|b| b.navigate(to));
    }

    pub fn open_tab(self, to: impl Into<Typed>) {
        self.update(|b| {
            b.open_tab(to);
        });
    }

    /// Opens a tab going to `to` behind the selected one.
    pub fn open_background_tab(self, to: impl Into<Typed>) {
        self.update(|b| {
            b.open_background_tab(to);
        });
    }

    pub fn close_tab(self, id: TabId) {
        self.update(|b| b.close_tab(id));
    }

    pub fn back(self) {
        self.update(Browser::back);
    }

    pub fn forward(self) {
        self.update(Browser::forward);
    }

    pub fn reload(self) {
        self.update(Browser::reload);
    }

    pub fn stop(self) {
        self.update(Browser::stop);
    }

    /// How far tab `id`'s load has got, if it's loading: from 0 to 1, or
    /// `None` inside while that isn't known. Read reactively.
    pub fn progress(self, id: TabId) -> Option<Option<f64>> {
        let load = self
            .browser
            .with(|b| b.tab(id).and_then(|tab| tab.load_id()))?;
        Some(self.progress.with(|p| p.get(&load).copied().flatten()))
    }

    /// Fetches `request` and builds its page, then shows it.
    fn start(self, request: LoadRequest) {
        let LoadRequest {
            tab,
            id,
            url,
            http_fallback,
        } = request;
        let fetcher = self.loads.with(|loads| loads.fetcher.clone());
        let fetch = fetcher.fetch(Request::new(url.clone()).http_fallback(http_fallback));

        let mut progress = fetch.progress();
        let progress_map = self.progress;
        let watcher = fernui::spawn(async move {
            while progress.changed().await {
                let fraction = progress.fraction();
                progress_map.update(|p| {
                    p.insert(id, fraction);
                });
            }
        });

        let image_fetcher = fetcher.clone();
        let loader = fernui::spawn(async move {
            let mut images = None;
            let outcome = match fetch.await {
                Ok(response) if matches!(response.status, 204 | 205) => LoadOutcome::NoContent,
                Ok(response) => {
                    let url = response.url.clone();
                    let page = match fetcher
                        .run_blocking(move || Page::from_response(response))
                        .await
                    {
                        Ok(page) => page,
                        Err(NetError::Cancelled) => return,
                        Err(err) => Page::load_failed(&url, &err),
                    };
                    images = Some(page.images.clone());
                    // Style sheets load in the background, but the page
                    // waits for them for a while, so it isn't shown
                    // unstyled.
                    let loaded = Rc::new(Latch::default());
                    let sheets = fernui::spawn(load_stylesheets(
                        fetcher.clone(),
                        Arc::clone(&page.document),
                        Arc::clone(&page.sheets),
                        Arc::clone(&page.images),
                        page.encoding,
                        loaded.clone(),
                    ));
                    page.sheets.track(sheets);
                    loaded.wait(STYLESHEET_DEADLINE).await;
                    LoadOutcome::Page {
                        url,
                        page: Box::new(page),
                    }
                }
                Err(NetError::Cancelled) => return,
                Err(err) => LoadOutcome::Page {
                    page: Box::new(Page::load_failed(&url, &err)),
                    url,
                },
            };
            self.browser.update(|b| b.finish(id, outcome));
            self.forget(id);
            self.schedule_refresh(tab);
            if let Some(images) = images {
                load_images(&image_fetcher, &images);
            }
        });

        self.loads.update(|loads| {
            loads.tasks.insert(id, [loader, watcher]);
        });
    }

    /// Follows the refresh tab `tab`'s page asks for, now or after its
    /// delay, if the tab is still showing it then. A refresh to the page
    /// itself without a delay is ignored, as it would reload forever.
    fn schedule_refresh(self, tab: TabId) {
        let Some((page, current)) = self
            .browser
            .with(|b| b.tab(tab).map(|t| (t.page().clone(), t.url().clone())))
        else {
            return;
        };
        let Some(refresh) = page.refresh.clone() else {
            return;
        };
        if refresh.delay <= 0.0 {
            if refresh.url != current {
                self.update(|b| b.follow_refresh(tab, &page));
            }
            return;
        }
        let page = Rc::downgrade(&page);
        // Delays longer than a day are as good as never.
        let delay = Duration::from_secs_f64(refresh.delay.min(86_400.0));
        fernui::spawn(async move {
            fernui::sleep(delay).await;
            if let Some(page) = page.upgrade() {
                self.update(|b| b.follow_refresh(tab, &page));
            }
        });
    }

    /// Stops load `id`'s tasks, if they're still running, and drops its
    /// progress. A task stopping itself is left to return.
    fn forget(self, id: LoadId) {
        let mut tasks = None;
        self.loads.update(|loads| tasks = loads.tasks.remove(&id));
        for task in tasks.into_iter().flatten() {
            task.abort();
        }
        if self.progress.with(|p| p.contains_key(&id)) {
            self.progress.update(|p| {
                p.remove(&id);
            });
        }
    }
}

/// Loads a page's linked style sheets, all at once, then the sheets they
/// `@import`, and so on, restyling the page (off the UI thread) after each
/// round. A sheet that fails to load, or isn't CSS, counts as empty.
/// `loaded` is set when there are none left to load.
async fn load_stylesheets(
    fetcher: Fetcher,
    document: Arc<Document>,
    sheets: Arc<PageSheets>,
    images: Arc<PageImages>,
    encoding: &'static Encoding,
    loaded: Rc<Latch>,
) {
    loop {
        let wanted = sheets.take_wanted();
        if wanted.is_empty() {
            break;
        }
        let fetches: Vec<_> = wanted
            .iter()
            .map(|url| fetcher.fetch(Request::new(url.clone()).destination(Destination::Style)))
            .collect();
        let quirks = document.quirks_mode == QuirksMode::Quirks;
        let mut arrived = Vec::new();
        for (url, fetch) in wanted.into_iter().zip(fetches) {
            let sheet = match fetch.await {
                // Outside quirks mode, a sheet must be served as CSS.
                Ok(response)
                    if response.is_success()
                        && (quirks
                            || response
                                .content_type
                                .as_ref()
                                .is_none_or(|kind| kind.essence == "text/css")) =>
                {
                    fetcher
                        .run_blocking(move || {
                            let charset = response.content_type.and_then(|kind| kind.charset);
                            let css = decode_stylesheet(
                                &response.body,
                                charset.as_deref(),
                                Some(encoding),
                            );
                            // Its URLs are relative to where it ended up.
                            Stylesheet::parse_at(&css, Some(&response.url))
                        })
                        .await
                        .unwrap_or_default()
                }
                Err(NetError::Cancelled) => return,
                _ => Stylesheet::default(),
            };
            arrived.push((url, Arc::new(sheet)));
        }
        sheets.insert(arrived);
        let (doc, page_sheets) = (Arc::clone(&document), Arc::clone(&sheets));
        let Ok(found) = fetcher
            .run_blocking(move || {
                page_sheets.restyle(&doc);
                image_urls(&doc, &page_sheets.styles())
            })
            .await
        else {
            return;
        };
        images.add(found);
        load_images(&fetcher, &images);
        fernui::reactive::request_redraw();
    }
    loaded.set();
}

/// Set once something has finished, waking whoever waits for it.
#[derive(Default)]
struct Latch {
    done: Cell<bool>,
    waker: RefCell<Option<Waker>>,
}

impl Latch {
    fn set(&self) {
        self.done.set(true);
        if let Some(waker) = self.waker.take() {
            waker.wake();
        }
    }

    /// Waits until it's set, or `limit` has passed.
    async fn wait(&self, limit: Duration) {
        let mut timeout = pin!(fernui::sleep(limit));
        std::future::poll_fn(|cx| {
            if self.done.get() || timeout.as_mut().poll(cx).is_ready() {
                return Poll::Ready(());
            }
            *self.waker.borrow_mut() = Some(cx.waker().clone());
            Poll::Pending
        })
        .await;
    }
}

/// Starts loading each of a page's images not already loading, in
/// parallel. Each is fetched,
/// decoded off the UI thread, and added to `images`; the page redraws (and
/// lays out again) as each arrives. An image that fails to load is left
/// out, as if it had no source.
fn load_images(fetcher: &Fetcher, images: &Arc<PageImages>) {
    for url in images.take_unstarted() {
        let fetcher = fetcher.clone();
        let weak = Arc::downgrade(images);
        let task = fernui::spawn(async move {
            let request = Request::new(url.clone()).destination(Destination::Image);
            let Ok(response) = fetcher.fetch(request).await else {
                return;
            };
            if !response.is_success() {
                return;
            }
            let essence = response.content_type.map(|c| c.essence);
            let body = response.body;
            let decoded = fetcher
                .run_blocking(move || prism_image::decode(&body, essence.as_deref()))
                .await;
            if let (Ok(Ok(image)), Some(images)) = (decoded, weak.upgrade()) {
                images.insert(url, image);
                fernui::reactive::request_redraw();
            }
        });
        images.track(task);
    }
}
