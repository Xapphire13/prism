//! The browser's state: its tabs, each with a history, a page, and maybe
//! a page loading.
//!
//! It does no loading itself, so it can be tested without threads: going
//! somewhere queues a [`LoadRequest`], which the
//! [`Navigator`](crate::navigator::Navigator) fetches and reports back with
//! [`Browser::finish`]. The shell's own pages load at once.

use std::rc::Rc;

use fernui::FocusHandle;
use prism_net::Url;

use crate::address::{self, Typed};
use crate::page::Page;

/// Identifies a tab for as long as it's open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TabId(u64);

/// Identifies one load, so a result that arrives after the tab has moved
/// on is ignored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LoadId(u64);

/// A page for the [`Navigator`](crate::navigator::Navigator) to fetch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadRequest {
    pub tab: TabId,
    pub id: LoadId,
    pub url: Url,
    /// Whether to try `http` if `https` can't be reached: only for a host
    /// typed without a scheme, never for reloading, going back or forward.
    pub http_fallback: bool,
}

/// How a load ended.
#[derive(Debug)]
pub enum LoadOutcome {
    /// A page to show, at its final URL after any redirects. A page that
    /// failed to load explains why, at the URL requested.
    Page { url: Url, page: Box<Page> },
    /// The server had nothing to show (204 or 205): keep the current page.
    NoContent,
}

/// The URLs a tab has visited, and where it is among them.
#[derive(Clone, Debug)]
struct History {
    entries: Vec<Url>,
    index: usize,
}

impl History {
    fn current(&self) -> &Url {
        &self.entries[self.index]
    }

    fn can_go_back(&self) -> bool {
        self.index > 0
    }

    fn can_go_forward(&self) -> bool {
        self.index + 1 < self.entries.len()
    }
}

/// Where a load's page goes in the history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    /// After the current entry, dropping any forward of it.
    New,
    /// Replacing an existing entry, for reloading, going back or forward,
    /// and a tab's first page.
    Entry(usize),
}

#[derive(Clone, Debug)]
struct Loading {
    id: LoadId,
    url: Url,
    target: Target,
}

#[derive(Clone, Debug)]
pub struct Tab {
    pub id: TabId,
    /// Focuses this tab's address field, e.g. for ⌘L, or as soon as a new
    /// tab's field is built.
    pub address_focus: FocusHandle,
    history: History,
    page: Rc<Page>,
    loading: Option<Loading>,
}

impl Tab {
    /// The URL of the page showing.
    pub fn url(&self) -> &Url {
        self.history.current()
    }

    /// What the address field shows: where the tab is going while a page
    /// loads, and where it is otherwise.
    pub fn address(&self) -> &Url {
        self.loading.as_ref().map_or(self.url(), |l| &l.url)
    }

    pub fn page(&self) -> &Rc<Page> {
        &self.page
    }

    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
    }

    /// The load in progress, if any.
    pub fn load_id(&self) -> Option<LoadId> {
        self.loading.as_ref().map(|l| l.id)
    }

    /// What the window's title shows while this tab is selected: the page's
    /// title, or the app's name without one.
    pub fn window_title(&self) -> String {
        self.page
            .title
            .clone()
            .unwrap_or_else(|| "Prism".to_owned())
    }

    /// The page's title, or a short name for its address without one.
    pub fn title(&self) -> String {
        self.page
            .title
            .clone()
            .unwrap_or_else(|| address::short_name(self.address()))
    }

    pub fn can_go_back(&self) -> bool {
        self.history.can_go_back()
    }

    pub fn can_go_forward(&self) -> bool {
        self.history.can_go_forward()
    }
}

/// Every open tab, in sidebar order, which one is showing, and the loads
/// started and cancelled since the [`Navigator`](crate::navigator::Navigator)
/// last took them.
#[derive(Clone, Debug)]
pub struct Browser {
    tabs: Vec<Tab>,
    selected: TabId,
    next_tab: u64,
    next_load: u64,
    requests: Vec<LoadRequest>,
    cancelled: Vec<LoadId>,
}

impl Browser {
    /// A browser with one tab going to `to`.
    pub fn new(to: impl Into<Typed>) -> Self {
        let mut browser = Self {
            tabs: Vec::new(),
            selected: TabId(0),
            next_tab: 0,
            next_load: 0,
            requests: Vec::new(),
            cancelled: Vec::new(),
        };
        browser.open_tab(to);
        browser
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub fn selected(&self) -> TabId {
        self.selected
    }

    pub fn selected_tab(&self) -> &Tab {
        self.tab(self.selected)
            .expect("the selected tab is always open")
    }

    /// Opens a tab at the end of the list going to `to`, and shows it.
    pub fn open_tab(&mut self, to: impl Into<Typed>) -> TabId {
        let id = self.open_background_tab(to);
        self.selected = id;
        id
    }

    /// Opens a tab at the end of the list going to `to`, leaving the
    /// selected tab showing, as for a link opened in a new tab.
    pub fn open_background_tab(&mut self, to: impl Into<Typed>) -> TabId {
        let Typed { url, https_guessed } = to.into();
        let id = TabId(self.next_tab);
        self.next_tab += 1;
        self.tabs.push(Tab {
            id,
            address_focus: FocusHandle::new(),
            history: History {
                entries: vec![url.clone()],
                index: 0,
            },
            page: Rc::new(Page::blank()),
            loading: None,
        });
        self.start(id, url, Target::Entry(0), https_guessed);
        id
    }

    /// Closes a tab, cancelling its load. Closing the one showing shows the
    /// tab that takes its place in the list, or the one before it at the
    /// end; closing the last tab opens a welcome tab, so there's always one.
    pub fn close_tab(&mut self, id: TabId) {
        let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        let tab = self.tabs.remove(index);
        if let Some(loading) = tab.loading {
            self.cancelled.push(loading.id);
        }
        if self.tabs.is_empty() {
            self.open_tab(address::welcome());
        } else if self.selected == id {
            self.selected = self.tabs[index.min(self.tabs.len() - 1)].id;
        }
    }

    pub fn select(&mut self, id: TabId) {
        if self.tab(id).is_some() {
            self.selected = id;
        }
    }

    /// Goes to `to` in the selected tab. Going to where the tab already
    /// is reloads it instead of adding to its history.
    pub fn navigate(&mut self, to: impl Into<Typed>) {
        let Typed { url, https_guessed } = to.into();
        let tab = self.selected_tab();
        let target = if *tab.url() == url {
            Target::Entry(tab.history.index)
        } else {
            Target::New
        };
        self.start(self.selected, url, target, https_guessed);
    }

    pub fn back(&mut self) {
        self.go_to_entry(|history| history.index.checked_sub(1));
    }

    pub fn forward(&mut self) {
        self.go_to_entry(|history| Some(history.index + 1).filter(|&i| i < history.entries.len()));
    }

    pub fn reload(&mut self) {
        self.go_to_entry(|history| Some(history.index));
    }

    fn go_to_entry(&mut self, entry: impl FnOnce(&History) -> Option<usize>) {
        let history = &self.selected_tab().history;
        if let Some(index) = entry(history) {
            let url = history.entries[index].clone();
            // The entry's URL is where it ended up, so never guessed.
            self.start(self.selected, url, Target::Entry(index), false);
        }
    }

    /// Follows `page`'s refresh in tab `id`, if the tab is still showing
    /// that page and isn't loading another: loads the refresh's URL in
    /// place of the page, replacing its history entry.
    pub fn follow_refresh(&mut self, id: TabId, page: &Rc<Page>) {
        let Some(tab) = self.tab(id) else {
            return;
        };
        let Some(refresh) = &page.refresh else {
            return;
        };
        if !Rc::ptr_eq(&tab.page, page) || tab.loading.is_some() {
            return;
        }
        let index = tab.history.index;
        self.start(id, refresh.url.clone(), Target::Entry(index), false);
    }

    /// Stops the selected tab's load, leaving the page it was showing.
    pub fn stop(&mut self) {
        if let Some(loading) = self.tab_mut(self.selected).and_then(|t| t.loading.take()) {
            self.cancelled.push(loading.id);
        }
    }

    /// Starts loading `url` in tab `id`, cancelling any load already going.
    /// The shell's own pages show at once; others are queued for the
    /// navigator, with `http_fallback` if `https` was guessed.
    fn start(&mut self, id: TabId, url: Url, target: Target, http_fallback: bool) {
        let load = LoadId(self.next_load);
        self.next_load += 1;
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        if let Some(previous) = tab.loading.take() {
            self.cancelled.push(previous.id);
        }
        if address::is_internal(&url) {
            let page = Page::internal(&url);
            commit(tab, target, url, page);
            return;
        }
        tab.loading = Some(Loading {
            id: load,
            url: url.clone(),
            target,
        });
        self.requests.push(LoadRequest {
            tab: id,
            id: load,
            url,
            http_fallback,
        });
    }

    /// Shows what load `id` produced, unless its tab has closed or moved
    /// on since.
    pub fn finish(&mut self, id: LoadId, outcome: LoadOutcome) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.load_id() == Some(id)) else {
            return;
        };
        let loading = tab.loading.take().expect("the tab is loading");
        if let LoadOutcome::Page { url, page } = outcome {
            commit(tab, loading.target, url, *page);
        }
    }

    /// The loads started since the last call, for the navigator to fetch.
    pub fn take_requests(&mut self) -> Vec<LoadRequest> {
        std::mem::take(&mut self.requests)
    }

    /// The loads cancelled since the last call, for the navigator to stop.
    pub fn take_cancelled(&mut self) -> Vec<LoadId> {
        std::mem::take(&mut self.cancelled)
    }

    fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }
}

/// Shows `page`, from `url`, in `tab`, putting it in the history at `target`.
fn commit(tab: &mut Tab, target: Target, url: Url, page: Page) {
    let history = &mut tab.history;
    match target {
        Target::New => {
            history.entries.truncate(history.index + 1);
            history.entries.push(url);
            history.index += 1;
        }
        Target::Entry(index) => {
            history.entries[index] = url;
            history.index = index;
        }
    }
    tab.page = Rc::new(page);
    tab.loading = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::welcome;

    fn url(name: &str) -> Url {
        Url::parse(&format!("https://example.com/{name}")).unwrap()
    }

    fn page(title: &str) -> Page {
        Page::from_html(&format!("<title>{title}</title>"), None)
    }

    /// Finishes the selected tab's only pending load with a page titled
    /// `title`, at `at` (the requested URL without one).
    fn arrive(browser: &mut Browser, title: &str, at: Option<Url>) {
        let requests = browser.take_requests();
        let [request] = requests.as_slice() else {
            panic!("expected one request, got {requests:?}");
        };
        let url = at.unwrap_or_else(|| request.url.clone());
        browser.finish(
            request.id,
            LoadOutcome::Page {
                url,
                page: Box::new(page(title)),
            },
        );
    }

    fn visit(browser: &mut Browser, name: &str) {
        browser.navigate(url(name));
        arrive(browser, name, None);
    }

    fn current(browser: &Browser) -> &str {
        browser.selected_tab().url().path()
    }

    fn guessed(name: &str) -> Typed {
        Typed {
            url: url(name),
            https_guessed: true,
        }
    }

    fn fallback_allowed(browser: &mut Browser) -> bool {
        let requests = browser.take_requests();
        let [request] = requests.as_slice() else {
            panic!("expected one request, got {requests:?}");
        };
        request.http_fallback
    }

    #[test]
    fn only_typed_hosts_may_fall_back_to_http() {
        let mut browser = Browser::new(guessed("first"));
        assert!(fallback_allowed(&mut browser), "a new tab's typed host");
        browser.navigate(guessed("a"));
        assert!(fallback_allowed(&mut browser));
        browser.navigate(url("a"));
        assert!(!fallback_allowed(&mut browser), "a URL with its scheme");
        browser.open_tab(guessed("b"));
        assert!(fallback_allowed(&mut browser));
        browser.open_tab(url("c"));
        assert!(!fallback_allowed(&mut browser));
    }

    #[test]
    fn reloading_and_history_never_fall_back() {
        let mut browser = Browser::new(welcome());
        browser.navigate(guessed("a"));
        arrive(&mut browser, "A", None);
        browser.navigate(guessed("b"));
        arrive(&mut browser, "B", None);
        browser.reload();
        assert!(!fallback_allowed(&mut browser));
        browser.back();
        assert!(!fallback_allowed(&mut browser));
        browser.stop();
        browser.back();
        arrive(&mut browser, "A", None);
        browser.forward();
        assert!(!fallback_allowed(&mut browser));
    }

    #[test]
    fn internal_pages_show_at_once() {
        let mut browser = Browser::new(welcome());
        assert!(browser.take_requests().is_empty());
        let tab = browser.selected_tab();
        assert!(!tab.is_loading());
        assert_eq!(tab.title(), "Welcome to Prism");
    }

    #[test]
    fn loading_keeps_the_old_page_until_the_new_one_arrives() {
        let mut browser = Browser::new(welcome());
        browser.navigate(url("a"));
        let tab = browser.selected_tab();
        assert!(tab.is_loading());
        assert_eq!(tab.address(), &url("a"));
        assert_eq!(*tab.url(), welcome());
        assert_eq!(tab.title(), "Welcome to Prism");
        assert!(!tab.can_go_back());

        arrive(&mut browser, "A", None);
        let tab = browser.selected_tab();
        assert!(!tab.is_loading());
        assert_eq!((tab.url(), tab.title().as_str()), (&url("a"), "A"));
        assert!(tab.can_go_back());
    }

    #[test]
    fn redirected_pages_are_remembered_at_their_final_url() {
        let mut browser = Browser::new(welcome());
        browser.navigate(url("old"));
        arrive(&mut browser, "New", Some(url("new")));
        assert_eq!(current(&browser), "/new");
        browser.back();
        browser.forward();
        assert_eq!(browser.take_requests()[0].url, url("new"));
    }

    #[test]
    fn a_new_tab_shows_its_address_while_its_first_page_loads() {
        let mut browser = Browser::new(url("first"));
        let tab = browser.selected_tab();
        assert!(tab.is_loading());
        assert_eq!(tab.title(), "example.com");
        arrive(&mut browser, "First", None);
        let tab = browser.selected_tab();
        assert_eq!(tab.title(), "First");
        assert!(!tab.can_go_back(), "the first page replaces the blank one");
    }

    #[test]
    fn back_and_forward_walk_the_history() {
        let mut browser = Browser::new(welcome());
        visit(&mut browser, "a");
        visit(&mut browser, "b");
        let tab = browser.selected_tab();
        assert!(tab.can_go_back() && !tab.can_go_forward());

        browser.back();
        arrive(&mut browser, "a", None);
        assert_eq!(current(&browser), "/a");
        // Back to the welcome page, which shows at once.
        browser.back();
        assert_eq!(*browser.selected_tab().url(), welcome());
        assert!(!browser.selected_tab().can_go_back());
        browser.back();
        assert!(browser.take_requests().is_empty());

        browser.forward();
        arrive(&mut browser, "a", None);
        assert_eq!(current(&browser), "/a");
        assert!(browser.selected_tab().can_go_forward());
    }

    #[test]
    fn going_back_moves_only_once_the_page_arrives() {
        let mut browser = Browser::new(welcome());
        visit(&mut browser, "a");
        visit(&mut browser, "b");
        browser.back();
        let tab = browser.selected_tab();
        assert_eq!(tab.address(), &url("a"));
        assert_eq!(tab.url(), &url("b"));
        browser.stop();
        assert_eq!(browser.selected_tab().address(), &url("b"));
        assert!(!browser.selected_tab().can_go_forward());
    }

    #[test]
    fn navigating_after_going_back_drops_forward_entries() {
        let mut browser = Browser::new(welcome());
        visit(&mut browser, "a");
        browser.back();
        visit(&mut browser, "c");
        assert!(!browser.selected_tab().can_go_forward());
        browser.back();
        assert_eq!(*browser.selected_tab().url(), welcome());
    }

    #[test]
    fn navigating_to_the_current_url_reloads() {
        let mut browser = Browser::new(welcome());
        visit(&mut browser, "a");
        visit(&mut browser, "a");
        browser.back();
        assert_eq!(*browser.selected_tab().url(), welcome());

        visit(&mut browser, "a");
        browser.reload();
        arrive(&mut browser, "A again", None);
        let tab = browser.selected_tab();
        assert_eq!(tab.title(), "A again");
        assert!(!tab.can_go_forward());
    }

    #[test]
    fn a_new_load_cancels_the_one_before_and_late_results_are_ignored() {
        let mut browser = Browser::new(welcome());
        browser.navigate(url("slow"));
        let slow = browser.take_requests()[0].id;
        browser.navigate(url("fast"));
        assert_eq!(browser.take_cancelled(), [slow]);
        arrive(&mut browser, "Fast", None);
        browser.finish(
            slow,
            LoadOutcome::Page {
                url: url("slow"),
                page: Box::new(page("Slow")),
            },
        );
        assert_eq!(browser.selected_tab().title(), "Fast");
    }

    #[test]
    fn stopping_keeps_the_page_and_cancels_the_load() {
        let mut browser = Browser::new(welcome());
        browser.navigate(url("a"));
        let load = browser.take_requests()[0].id;
        browser.stop();
        assert_eq!(browser.take_cancelled(), [load]);
        let tab = browser.selected_tab();
        assert!(!tab.is_loading());
        assert_eq!(*tab.address(), welcome());
        browser.stop();
        assert!(browser.take_cancelled().is_empty());
    }

    #[test]
    fn no_content_keeps_the_current_page() {
        let mut browser = Browser::new(welcome());
        browser.navigate(url("empty"));
        let load = browser.take_requests()[0].id;
        browser.finish(load, LoadOutcome::NoContent);
        let tab = browser.selected_tab();
        assert!(!tab.is_loading());
        assert_eq!(*tab.url(), welcome());
        assert!(!tab.can_go_back());
    }

    #[test]
    fn closing_a_loading_tab_cancels_its_load() {
        let mut browser = Browser::new(welcome());
        let first = browser.selected();
        browser.open_tab(url("x"));
        let load = browser.take_requests()[0].id;
        browser.close_tab(browser.selected());
        assert_eq!(browser.take_cancelled(), [load]);
        assert_eq!(browser.selected(), first);
    }

    #[test]
    fn tabs_keep_their_own_history() {
        let mut browser = Browser::new(welcome());
        let first = browser.selected();
        visit(&mut browser, "a");
        let second = browser.open_tab(welcome());
        assert_eq!(browser.selected(), second);
        assert!(!browser.selected_tab().can_go_back());

        browser.select(first);
        assert_eq!(current(&browser), "/a");
    }

    #[test]
    fn background_tabs_load_without_being_shown() {
        let mut browser = Browser::new(welcome());
        let first = browser.selected();
        let tab = browser.open_background_tab(url("x"));
        assert_eq!(browser.selected(), first);
        assert_eq!(browser.tabs().len(), 2);
        let requests = browser.take_requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].tab, tab);
    }

    #[test]
    fn closing_the_selected_tab_selects_its_neighbour() {
        let mut browser = Browser::new(welcome());
        let a = browser.selected();
        let b = browser.open_tab(welcome());
        let c = browser.open_tab(welcome());

        browser.select(b);
        browser.close_tab(b);
        assert_eq!(browser.selected(), c);

        browser.close_tab(c);
        assert_eq!(browser.selected(), a);

        browser.open_tab(welcome());
        browser.close_tab(a);
        assert_eq!(browser.tabs().len(), 1);
        assert_ne!(browser.selected(), a);
    }

    #[test]
    fn closing_the_last_tab_opens_a_welcome_tab() {
        let mut browser = Browser::new(url("a"));
        browser.close_tab(browser.selected());
        assert_eq!(browser.tabs().len(), 1);
        assert_eq!(*browser.selected_tab().url(), welcome());
    }

    #[test]
    fn refreshes_replace_the_page_they_came_from() {
        let mut browser = Browser::new(url("start"));
        arrive(&mut browser, "start", None);
        browser.navigate(url("old"));
        let requests = browser.take_requests();
        let mut page = page("old");
        page.refresh = Some(prism_dom::Refresh {
            delay: 0.0,
            url: url("new"),
        });
        browser.finish(
            requests[0].id,
            LoadOutcome::Page {
                url: url("old"),
                page: Box::new(page),
            },
        );
        let tab = browser.selected();
        let shown = browser.selected_tab().page().clone();

        // A page that has gone doesn't refresh.
        browser.follow_refresh(tab, &Rc::new(self::page("other")));
        assert!(browser.take_requests().is_empty());

        browser.follow_refresh(tab, &shown);
        arrive(&mut browser, "new", None);
        assert_eq!(current(&browser), "/new");
        // It took the old page's place in the history.
        browser.back();
        arrive(&mut browser, "start", None);
        assert_eq!(current(&browser), "/start");
        assert!(!browser.selected_tab().can_go_back());
    }
}
