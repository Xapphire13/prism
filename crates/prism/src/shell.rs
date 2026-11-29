//! The browser window: a toolbar across the top beside the traffic lights,
//! vertical tabs in a sidebar below it, and the page as a card inset from
//! the window's edges, all on one material with no hairlines between them.

mod address_field;
mod page_view;
mod shortcuts;
mod sidebar;
mod toolbar;

use fernui::Insets;
use fernui::prelude::*;

use crate::browser::Browser;

pub use self::toolbar::Lights;

/// The toolbar's height, with the traffic lights centred in it.
pub const TOOLBAR_HEIGHT: f64 = 52.0;
/// Where the window's traffic lights sit, centring the 14-point buttons in
/// the toolbar.
pub const BUTTON_TOP: f64 = (TOOLBAR_HEIGHT - 14.0) / 2.0;
/// The margin between the page card and the window's edges.
const CARD_INSET: f64 = 10.0;

pub fn shell(browser: Signal<Browser>, lights: Lights) -> impl View {
    let sidebar_visible = signal(true);
    let content = hstack((
        show(
            move || sidebar_visible.get(),
            move || sidebar::sidebar(browser),
        ),
        page_view::page_view(browser).padding_with(move || {
            let leading = if sidebar_visible.get() {
                0.0
            } else {
                CARD_INSET
            };
            Insets::new(leading, 0.0, CARD_INSET, CARD_INSET)
        }),
    ))
    .spacing(0.0)
    .fill();
    shortcuts::shortcuts(
        browser,
        vstack((toolbar::toolbar(browser, sidebar_visible, lights), content))
            .spacing(0.0)
            .fill(),
    )
}

#[cfg(test)]
mod tests {
    use fernui::{Key, Modifiers, Snapshot};

    use super::*;
    use crate::location::Location;

    /// Points in the 1280 × 800 window, in logical coordinates.
    const ADDRESS: (f64, f64) = (600.0, 26.0);
    const BACK: (f64, f64) = (127.0, 26.0);
    /// The second sidebar row: a second tab, or New Tab after one tab.
    const SECOND_ROW: (f64, f64) = (70.0, 102.0);
    const SECOND_CLOSE: (f64, f64) = (215.0, 102.0);

    fn command() -> Modifiers {
        if cfg!(target_os = "macos") {
            Modifiers {
                meta: true,
                ..Modifiers::default()
            }
        } else {
            Modifiers {
                control: true,
                ..Modifiers::default()
            }
        }
    }

    fn window(browser: Signal<Browser>) -> Snapshot {
        Snapshot::new(shell(browser, Lights::Fake), 1280.0, 800.0, 1.0)
    }

    #[test]
    fn typing_an_address_and_going_back() {
        let dir = std::env::temp_dir().join(format!("prism-shell-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test page.html");
        std::fs::write(&path, "<title>Test Page</title><p>Hello").unwrap();

        let browser = signal(Browser::new(Location::Welcome));
        let mut window = window(browser);
        window.click(ADDRESS.0, ADDRESS.1);
        window.key(Key::Character("a".to_owned()), command());
        window.type_text(&format!("{}\n", path.display()));
        browser.with(|b| {
            let tab = b.selected_tab();
            assert_eq!(*tab.location(), Location::File(path.clone()));
            assert_eq!(tab.title(), "Test Page");
            assert!(tab.can_go_back());
        });

        window.click(BACK.0, BACK.1);
        browser.with(|b| assert_eq!(*b.selected_tab().location(), Location::Welcome));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn opening_and_closing_tabs() {
        let browser = signal(Browser::new(Location::Welcome));
        let mut window = window(browser);
        window.click(SECOND_ROW.0, SECOND_ROW.1);
        browser.with(|b| {
            assert_eq!(b.tabs().len(), 2);
            assert_eq!(b.selected(), b.tabs()[1].id);
        });

        window.click(SECOND_CLOSE.0, SECOND_CLOSE.1);
        browser.with(|b| assert_eq!(b.tabs().len(), 1));

        window.key(Key::Character("t".to_owned()), command());
        browser.with(|b| assert_eq!(b.tabs().len(), 2));
        window.key(Key::Character("w".to_owned()), command());
        browser.with(|b| assert_eq!(b.tabs().len(), 1));
    }
}
