//! The browser's state: its tabs, each with a history and a loaded page.

use std::rc::Rc;

use fernui::FocusHandle;

use crate::location::Location;
use crate::page::Page;

/// Identifies a tab for as long as it's open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TabId(u64);

/// The locations a tab has visited, and where it is among them.
#[derive(Clone, Debug)]
struct History {
    entries: Vec<Location>,
    index: usize,
}

impl History {
    fn new(location: Location) -> Self {
        Self {
            entries: vec![location],
            index: 0,
        }
    }

    fn current(&self) -> &Location {
        &self.entries[self.index]
    }

    /// Visits `location`, dropping anything forward of the current entry.
    fn push(&mut self, location: Location) {
        self.entries.truncate(self.index + 1);
        self.entries.push(location);
        self.index += 1;
    }

    fn can_go_back(&self) -> bool {
        self.index > 0
    }

    fn can_go_forward(&self) -> bool {
        self.index + 1 < self.entries.len()
    }
}

#[derive(Clone, Debug)]
pub struct Tab {
    pub id: TabId,
    /// Focuses this tab's address field, e.g. for ⌘L, or as soon as a new
    /// tab's field is built.
    pub address_focus: FocusHandle,
    history: History,
    page: Rc<Page>,
}

impl Tab {
    fn new(id: TabId, location: Location) -> Self {
        let page = Rc::new(Page::load(&location));
        Self {
            id,
            address_focus: FocusHandle::new(),
            history: History::new(location),
            page,
        }
    }

    pub fn location(&self) -> &Location {
        self.history.current()
    }

    pub fn page(&self) -> &Rc<Page> {
        &self.page
    }

    /// What the window's title shows while this tab is selected: the page's
    /// title, or the app's name without one.
    pub fn window_title(&self) -> String {
        self.page
            .title
            .clone()
            .unwrap_or_else(|| "Prism".to_owned())
    }

    /// The page's title, or the location's name without one.
    pub fn title(&self) -> String {
        self.page
            .title
            .clone()
            .unwrap_or_else(|| self.location().short_name())
    }

    pub fn can_go_back(&self) -> bool {
        self.history.can_go_back()
    }

    pub fn can_go_forward(&self) -> bool {
        self.history.can_go_forward()
    }

    fn load(&mut self) {
        self.page = Rc::new(Page::load(self.location()));
    }
}

/// Every open tab, in sidebar order, and which one is showing.
#[derive(Clone, Debug)]
pub struct Browser {
    tabs: Vec<Tab>,
    selected: TabId,
    next_id: u64,
}

impl Browser {
    /// A browser with one tab showing `location`.
    pub fn new(location: Location) -> Self {
        let id = TabId(0);
        Self {
            tabs: vec![Tab::new(id, location)],
            selected: id,
            next_id: 1,
        }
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

    fn selected_tab_mut(&mut self) -> &mut Tab {
        let selected = self.selected;
        self.tabs
            .iter_mut()
            .find(|tab| tab.id == selected)
            .expect("the selected tab is always open")
    }

    /// Opens a tab at the end of the list and shows it.
    pub fn open_tab(&mut self, location: Location) -> TabId {
        let id = TabId(self.next_id);
        self.next_id += 1;
        self.tabs.push(Tab::new(id, location));
        self.selected = id;
        id
    }

    /// Closes a tab. Closing the one showing shows the tab that takes its
    /// place in the list, or the one before it at the end; closing the last
    /// tab opens a welcome tab, so there's always one.
    pub fn close_tab(&mut self, id: TabId) {
        let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.open_tab(Location::Welcome);
        } else if self.selected == id {
            self.selected = self.tabs[index.min(self.tabs.len() - 1)].id;
        }
    }

    pub fn select(&mut self, id: TabId) {
        if self.tab(id).is_some() {
            self.selected = id;
        }
    }

    /// Shows `location` in the selected tab. Going to where the tab already
    /// is reloads it instead of adding to its history.
    pub fn navigate(&mut self, location: Location) {
        let tab = self.selected_tab_mut();
        if *tab.location() != location {
            tab.history.push(location);
        }
        tab.load();
    }

    pub fn back(&mut self) {
        let tab = self.selected_tab_mut();
        if tab.history.can_go_back() {
            tab.history.index -= 1;
            tab.load();
        }
    }

    pub fn forward(&mut self) {
        let tab = self.selected_tab_mut();
        if tab.history.can_go_forward() {
            tab.history.index += 1;
            tab.load();
        }
    }

    pub fn reload(&mut self) {
        self.selected_tab_mut().load();
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn file(name: &str) -> Location {
        Location::File(PathBuf::from(format!("/no/such/{name}")))
    }

    #[test]
    fn back_and_forward_walk_the_history() {
        let mut browser = Browser::new(Location::Welcome);
        browser.navigate(file("a.html"));
        browser.navigate(file("b.html"));
        let tab = browser.selected_tab();
        assert!(tab.can_go_back() && !tab.can_go_forward());

        browser.back();
        assert_eq!(*browser.selected_tab().location(), file("a.html"));
        browser.back();
        assert_eq!(*browser.selected_tab().location(), Location::Welcome);
        assert!(!browser.selected_tab().can_go_back());
        browser.back();
        assert_eq!(*browser.selected_tab().location(), Location::Welcome);

        browser.forward();
        assert_eq!(*browser.selected_tab().location(), file("a.html"));
        assert!(browser.selected_tab().can_go_forward());
    }

    #[test]
    fn navigating_after_going_back_drops_forward_entries() {
        let mut browser = Browser::new(Location::Welcome);
        browser.navigate(file("a.html"));
        browser.back();
        browser.navigate(file("c.html"));
        assert!(!browser.selected_tab().can_go_forward());
        browser.back();
        assert_eq!(*browser.selected_tab().location(), Location::Welcome);
    }

    #[test]
    fn navigating_to_the_current_location_reloads() {
        let mut browser = Browser::new(Location::Welcome);
        browser.navigate(Location::Welcome);
        assert!(!browser.selected_tab().can_go_back());
    }

    #[test]
    fn tabs_keep_their_own_history() {
        let mut browser = Browser::new(Location::Welcome);
        let first = browser.selected();
        browser.navigate(file("a.html"));
        let second = browser.open_tab(Location::Welcome);
        assert_eq!(browser.selected(), second);
        assert!(!browser.selected_tab().can_go_back());

        browser.select(first);
        assert_eq!(*browser.selected_tab().location(), file("a.html"));
    }

    #[test]
    fn closing_the_selected_tab_selects_its_neighbour() {
        let mut browser = Browser::new(Location::Welcome);
        let a = browser.selected();
        let b = browser.open_tab(file("b.html"));
        let c = browser.open_tab(file("c.html"));

        browser.select(b);
        browser.close_tab(b);
        assert_eq!(browser.selected(), c);

        browser.close_tab(c);
        assert_eq!(browser.selected(), a);

        browser.open_tab(file("d.html"));
        browser.close_tab(a);
        assert_eq!(browser.tabs().len(), 1);
        assert_ne!(browser.selected(), a);
    }

    #[test]
    fn closing_the_last_tab_opens_a_welcome_tab() {
        let mut browser = Browser::new(file("a.html"));
        browser.close_tab(browser.selected());
        assert_eq!(browser.tabs().len(), 1);
        assert_eq!(*browser.selected_tab().location(), Location::Welcome);
    }
}
