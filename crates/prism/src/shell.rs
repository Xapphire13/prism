//! The browser window: a toolbar across the top beside the traffic lights,
//! vertical tabs in a sidebar below it, and the page as a card inset from
//! the window's edges, all on one material with no hairlines between them.

mod address_field;
mod focus_target;
mod page_view;
mod shortcuts;
mod sidebar;
mod toolbar;

use fernui::prelude::*;
use fernui::{FocusHandle, Insets};

use crate::navigator::Navigator;

pub use self::page_view::page_snapshot;
pub use self::toolbar::Lights;

/// The toolbar's height, with the traffic lights centred in it.
pub const TOOLBAR_HEIGHT: f64 = 52.0;
/// Where the window's traffic lights sit, centring the 14-point buttons in
/// the toolbar.
pub const BUTTON_TOP: f64 = (TOOLBAR_HEIGHT - 14.0) / 2.0;
/// The margin between the page card and the window's edges.
const CARD_INSET: f64 = 10.0;

pub fn shell(navigator: Navigator, lights: Lights) -> impl View {
    let sidebar_visible = signal(true);
    // Takes focus from the address field once an address is submitted.
    let page_focus = FocusHandle::new();
    let content = hstack((
        show(
            move || sidebar_visible.get(),
            move || sidebar::sidebar(navigator),
        ),
        focus_target::focus_target(page_focus, page_view::page_view(navigator)).padding_with(
            move || {
                let leading = if sidebar_visible.get() {
                    0.0
                } else {
                    CARD_INSET
                };
                Insets::new(leading, 0.0, CARD_INSET, CARD_INSET)
            },
        ),
    ))
    .spacing(0.0)
    .fill();
    shortcuts::shortcuts(
        navigator,
        vstack((
            toolbar::toolbar(navigator, sidebar_visible, lights, page_focus),
            content,
        ))
        .spacing(0.0)
        .fill(),
    )
}

#[cfg(test)]
mod tests;
