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
    use std::path::{Path, PathBuf};

    use fernui::{Key, Modifiers, Node, Role, Snapshot};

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

    fn key(window: &mut Snapshot, key: &str) {
        window.key(Key::Character(key.to_owned()), command());
    }

    fn address_field(window: &Snapshot) -> Node {
        window
            .tree()
            .find(&|n| n.role == Role::TextInput)
            .expect("an address field")
            .clone()
    }

    fn address(window: &Snapshot) -> String {
        address_field(window).value.unwrap_or_default()
    }

    /// A page in a fresh temporary folder, removed when it's dropped.
    struct TempPage {
        dir: PathBuf,
        path: PathBuf,
    }

    impl TempPage {
        fn new(name: &str, html: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("prism-shell-test-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join(format!("{name}.html"));
            std::fs::write(&path, html).unwrap();
            Self { dir, path }
        }
    }

    impl Drop for TempPage {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn typing_an_address_and_going_back() {
        let page = TempPage::new("test page", "<title>Test Page</title><p>Hello");
        let path = page.path.clone();

        let browser = signal(Browser::new(Location::Welcome));
        let mut window = window(browser);
        window.click(ADDRESS.0, ADDRESS.1);
        key(&mut window, "a");
        window.type_text(&format!("{}\n", path.display()));
        browser.with(|b| {
            let tab = b.selected_tab();
            assert_eq!(*tab.location(), Location::File(path.clone()));
            assert_eq!(tab.title(), "Test Page");
            assert!(tab.can_go_back());
        });
        assert_eq!(address(&window), Location::File(path).to_string());

        window.click(BACK.0, BACK.1);
        browser.with(|b| assert_eq!(*b.selected_tab().location(), Location::Welcome));
        assert_eq!(address(&window), Location::Welcome.to_string());
    }

    #[test]
    fn escape_reverts_to_the_current_location() {
        let browser = signal(Browser::new(Location::Welcome));
        let mut window = window(browser);
        window.click(ADDRESS.0, ADDRESS.1);
        key(&mut window, "a");
        window.type_text("somewhere else");
        assert_eq!(address(&window), "somewhere else");

        window.key(Key::Escape, Modifiers::default());
        assert_eq!(address(&window), Location::Welcome.to_string());
        assert!(address_field(&window).focused, "the field keeps focus");
        // The reverted address is selected, so typing replaces it.
        window.type_text("x");
        assert_eq!(address(&window), "x");
        browser.with(|b| {
            assert_eq!(*b.selected_tab().location(), Location::Welcome);
            assert!(!b.selected_tab().can_go_back());
        });
    }

    #[test]
    fn escape_clears_an_address_that_could_not_be_opened() {
        let browser = signal(Browser::new(Location::Welcome));
        let mut window = window(browser);
        window.click(ADDRESS.0, ADDRESS.1);
        key(&mut window, "a");
        window.type_text("ftp://example.com\n");
        assert_eq!(address(&window), "ftp://example.com");
        let error_shown = |window: &Snapshot| {
            window
                .tree()
                .find(&|n| {
                    n.role == Role::Text && n.label.as_deref().is_some_and(|l| l.contains("ftp"))
                })
                .is_some()
        };
        assert!(error_shown(&window), "the error is shown");

        window.key(Key::Escape, Modifiers::default());
        assert_eq!(address(&window), Location::Welcome.to_string());
        assert!(!error_shown(&window), "Escape clears the error");
    }

    #[test]
    fn long_addresses_stay_on_one_line() {
        let browser = signal(Browser::new(Location::Welcome));
        let mut window = window(browser);
        window.click(ADDRESS.0, ADDRESS.1);
        let one_line = address_field(&window).bounds.height();
        let long = format!("file:///{}", "a-very-long-folder-name/".repeat(20));
        key(&mut window, "a");
        window.type_text(&long);
        assert_eq!(address(&window), long);
        assert_eq!(address_field(&window).bounds.height(), one_line);
    }

    #[test]
    fn command_l_focuses_the_address_and_selects_it() {
        let browser = signal(Browser::new(Location::Welcome));
        let mut window = window(browser);
        assert!(!address_field(&window).focused);

        key(&mut window, "l");
        assert!(address_field(&window).focused);
        // Typing replaces the selected address.
        window.type_text("x");
        assert_eq!(address(&window), "x");

        // Again with the caret already in the field.
        window.type_text("yz");
        key(&mut window, "l");
        window.type_text("w");
        assert_eq!(address(&window), "w");
    }

    #[test]
    fn command_t_opens_a_tab_with_its_address_focused() {
        let page = TempPage::new("first", "<title>First</title>");
        let browser = signal(Browser::new(Location::File(page.path.clone())));
        let mut window = window(browser);
        assert!(!address_field(&window).focused);

        key(&mut window, "t");
        browser.with(|b| assert_eq!(b.tabs().len(), 2));
        let field = address_field(&window);
        assert!(field.focused);
        assert_eq!(
            field.value.as_deref(),
            Some(&*Location::Welcome.to_string())
        );
        window.type_text("x");
        assert_eq!(address(&window), "x");

        // Going back to the first tab shows its own address, unedited.
        window.click(70.0, 70.0);
        browser.with(|b| {
            assert_eq!(
                *b.selected_tab().location(),
                Location::File(page.path.clone())
            )
        });
        assert_eq!(
            address(&window),
            Location::File(page.path.clone()).to_string()
        );
    }

    #[test]
    fn window_title_follows_the_selected_tab() {
        let titled = TempPage::new("titled", "<title>Titled</title>");
        let untitled = TempPage::new("untitled", "<p>No title");
        let title = |browser: &Browser| browser.selected_tab().window_title();

        let mut browser = Browser::new(Location::Welcome);
        let welcome = title(&browser);
        assert_ne!(welcome, "Prism", "the welcome page has a title");

        let first = browser.selected();
        browser.navigate(Location::File(titled.path.clone()));
        assert_eq!(title(&browser), "Titled");
        browser.navigate(Location::File(untitled.path.clone()));
        assert_eq!(title(&browser), "Prism");
        browser.back();
        assert_eq!(title(&browser), "Titled");

        browser.open_tab(Location::Welcome);
        assert_eq!(title(&browser), welcome);
        browser.select(first);
        assert_eq!(title(&browser), "Titled");
    }

    /// Renders the window in both appearances to
    /// `target/snapshots/shell/<name>-<appearance>.png`, after `setup`.
    fn save_snapshots(name: &str, window_active: bool, setup: impl Fn(&mut Snapshot)) {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/snapshots/shell");
        std::fs::create_dir_all(&dir).unwrap();
        for (appearance, suffix) in [(Appearance::Light, "light"), (Appearance::Dark, "dark")] {
            let browser = signal(Browser::new(Location::Welcome));
            let mut window = Snapshot::new(shell(browser, Lights::Fake), 1280.0, 800.0, 2.0)
                .appearance(appearance)
                .window_active(window_active);
            setup(&mut window);
            window
                .save_png(dir.join(format!("{name}-{suffix}.png")))
                .unwrap();
        }
    }

    #[test]
    fn snapshots_of_the_address_field() {
        save_snapshots("unfocused", true, |_| {});
        save_snapshots("focused-selected", true, |window| key(window, "l"));
        save_snapshots("focused-selected-inactive", false, |window| {
            key(window, "l")
        });
        save_snapshots("focused-long", true, |window| {
            key(window, "l");
            window.type_text(&format!(
                "file:///{}page.html",
                "a-very-long-folder-name/".repeat(8)
            ));
        });
        save_snapshots("unfocused-long", true, |window| {
            key(window, "l");
            window.type_text(&format!(
                "file:///{}page.html",
                "a-very-long-folder-name/".repeat(8)
            ));
            window.click(700.0, 400.0);
        });
    }

    /// How many pixels in the row through the address field's top edge
    /// are the focus ring's blue, at 2× scale.
    fn ring_pixels(window: &mut Snapshot) -> usize {
        let png = window.render_png().expect("render failed");
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        // The 32-point field is centred in the toolbar, so its top edge
        // is at 10 points; the ring is its outermost 2.
        let top = (TOOLBAR_HEIGHT - 32.0) / 2.0 + 1.0;
        let row = (top * 2.0) as usize * info.width as usize * 4;
        pixels[row..row + info.width as usize * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[2] > p[0].saturating_add(60))
            .count()
    }

    #[test]
    fn focus_ring_shows_only_while_focused_in_the_active_window() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let snapshot = |active: bool| {
                let browser = signal(Browser::new(Location::Welcome));
                Snapshot::new(shell(browser, Lights::Fake), 1280.0, 800.0, 2.0)
                    .appearance(appearance)
                    .window_active(active)
            };
            let mut unfocused = snapshot(true);
            assert_eq!(ring_pixels(&mut unfocused), 0, "no ring without focus");

            let mut active = snapshot(true);
            key(&mut active, "l");
            assert!(address_field(&active).focused);
            assert!(ring_pixels(&mut active) > 1000, "a ring while focused");

            let mut inactive = snapshot(false);
            key(&mut inactive, "l");
            assert!(address_field(&inactive).focused);
            assert_eq!(ring_pixels(&mut inactive), 0, "no ring while inactive");
        }
    }

    #[test]
    fn toolbar_starts_at_the_margin_without_traffic_lights() {
        // Snapshots have no window controls, as in full screen.
        let browser = signal(Browser::new(Location::Welcome));
        let window = Snapshot::new(shell(browser, Lights::System), 1280.0, 800.0, 1.0);
        let toggle = window
            .tree()
            .find(&|n| n.label.as_deref() == Some("Toggle sidebar"))
            .expect("a sidebar button")
            .bounds;
        // The button's hover area starts 6 points before its icon.
        assert_eq!(toggle.x0 - 6.0, CARD_INSET);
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
