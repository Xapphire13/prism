//! The toolbar: room for the traffic lights, then hide sidebar, back,
//! forward, reload and the address field.

use fernui::Insets;
use fernui::prelude::*;

use super::address_field::address_field;
use super::{BUTTON_TOP, CARD_INSET, TOOLBAR_HEIGHT};
use crate::browser::Browser;

/// Between the toolbar's buttons.
const SPACING: f64 = 4.0;
/// After the traffic lights, which, with the spacing, matches the margin
/// after the toolbar's last item.
const LIGHTS_GAP: f64 = CARD_INSET - SPACING;

/// Whether the system draws the traffic lights, or the shell draws stand-ins
/// for snapshots, which don't get the system's.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lights {
    System,
    Fake,
}

fn traffic_light(color: Color) -> impl View {
    text("")
        .size(12.0, 12.0)
        .background(color)
        .clip_rounded(6.0)
}

/// Room for the traffic lights, or stand-ins, then the gap before the first
/// button.
fn traffic_lights(lights: Lights) -> impl View {
    let insets = fernui::window_insets();
    show(
        move || lights == Lights::Fake,
        || {
            hstack((
                traffic_light(Color::from_rgb8(0xff, 0x5f, 0x57)),
                traffic_light(Color::from_rgb8(0xfe, 0xbc, 0x2e)),
                traffic_light(Color::from_rgb8(0x28, 0xc8, 0x40)),
            ))
            .spacing(8.0)
            .padding(Insets::new(BUTTON_TOP, 0.0, LIGHTS_GAP, 0.0))
        },
    )
    .otherwise(move || {
        // `x0` is the zoom button's right edge plus the close button's left
        // margin, so take that margin back off.
        text("").padding_with(move || {
            let x0 = insets.get().x0;
            let lights_end = if x0 > 0.0 { x0 - BUTTON_TOP } else { 0.0 };
            Insets::new(lights_end + LIGHTS_GAP, 0.0, 0.0, 0.0)
        })
    })
}

/// An icon button that dims and ignores clicks while `enabled` is false.
fn toolbar_button(
    icon: fn() -> lucide::Icon,
    label: &'static str,
    enabled: impl Fn() -> bool + Copy + 'static,
    on_click: impl Fn() + 'static,
) -> impl View {
    let hovered = signal(false);
    show(enabled, move || {
        icon().label(label).color(ThemeColor::Text).size(16.0, 16.0)
    })
    .otherwise(move || {
        icon()
            .label(label)
            .color(ThemeColor::SecondaryText)
            .size(16.0, 16.0)
    })
    .padding(6.0)
    .background_with(move || {
        if enabled() && hovered.get() {
            ThemeColor::Separator.into()
        } else {
            Color::TRANSPARENT.into()
        }
    })
    .clip_rounded(6.0)
    .on_hover(move |hovering| hovered.set(hovering))
    .on_click(move || {
        if enabled() {
            on_click();
        }
    })
}

pub fn toolbar(
    browser: Signal<Browser>,
    sidebar_visible: Signal<bool>,
    lights: Lights,
) -> impl View {
    let can_go_back = move || browser.with(|b| b.selected_tab().can_go_back());
    let can_go_forward = move || browser.with(|b| b.selected_tab().can_go_forward());
    hstack((
        traffic_lights(lights),
        toolbar_button(
            lucide::panel_left,
            "Toggle sidebar",
            || true,
            move || sidebar_visible.update(|v| *v = !*v),
        ),
        toolbar_button(lucide::arrow_left, "Back", can_go_back, move || {
            browser.update(Browser::back)
        }),
        toolbar_button(lucide::arrow_right, "Forward", can_go_forward, move || {
            browser.update(Browser::forward)
        }),
        toolbar_button(
            lucide::rotate_cw,
            "Reload",
            || true,
            move || browser.update(Browser::reload),
        ),
        address_field(browser).padding(Insets::new(8.0, 0.0, 0.0, 0.0)),
    ))
    .spacing(SPACING)
    .padding(Insets::new(0.0, 0.0, CARD_INSET, 0.0))
    .height(TOOLBAR_HEIGHT)
    .fill_width()
    .window_drag_area()
}
