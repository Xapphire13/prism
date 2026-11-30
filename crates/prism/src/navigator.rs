//! Loads pages for the [`Browser`]: fetches what it asks for in the
//! background, builds each page off the UI thread, and reports back.
//!
//! The shell changes the browser through a [`Navigator`] rather than
//! directly, so every change's loads start and its cancelled loads stop.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use fernui::TaskHandle;
use fernui::prelude::*;
use prism_net::{Destination, Fetcher, NetError, Request};

use crate::address::Typed;
use crate::browser::{Browser, LoadId, LoadOutcome, LoadRequest, TabId};
use crate::page::{Page, PageImages};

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

/// Starts loading each of a page's images, in parallel. Each is fetched,
/// decoded off the UI thread, and added to `images`; the page redraws (and
/// lays out again) as each arrives. An image that fails to load is left
/// out, as if it had no source.
fn load_images(fetcher: &Fetcher, images: &Arc<PageImages>) {
    for url in images.urls().to_vec() {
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
