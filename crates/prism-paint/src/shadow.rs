//! Box shadows (CSS Backgrounds 3 § 6): a copy of the box's shape, moved,
//! grown and blurred, drawn outside the box or, inset, inside it.

use fernui_core::vello::Scene;
use fernui_core::vello::kurbo::Affine;
use fernui_core::vello::peniko::Fill;
use prism_css::BoxShadow;
use prism_layout::{Clip, Radii, Rect};

use crate::rounded::{append_rounded_rect, rounded_rect};
use crate::{kurbo_rect, outset, to_vello};

/// How far past its shape a shadow blurred by `blur` visibly reaches.
/// The blur radius is twice the Gaussian's standard deviation, and the
/// Gaussian is negligible beyond 2.5 standard deviations.
pub(crate) fn blur_extent(blur: f32) -> f32 {
    blur * 1.25
}

/// The radii of a shadow's shape, `spread` outside (or, negative, inside)
/// the box's: each rounded corner's radii grow by the spread. Square
/// corners stay square.
fn spread_radii(radii: Radii, spread: f32) -> Radii {
    Radii(radii.0.map(|(x, y)| {
        if x > 0.0 && y > 0.0 {
            ((x + spread).max(0.0), (y + spread).max(0.0))
        } else {
            (0.0, 0.0)
        }
    }))
}

/// One radius for Vello's blurred rounded rectangles, which round every
/// corner alike: the largest corner's.
fn uniform_radius(radii: Radii) -> f64 {
    let largest = radii
        .0
        .iter()
        .map(|&(x, y)| x.min(y))
        .fold(0.0f32, f32::max);
    f64::from(largest)
}

/// Draws `shadow` for the box `clip` gives: for an outer shadow, its
/// border box, which the shadow isn't drawn under; for an inset one, its
/// padding box, which the shadow is drawn within.
pub(crate) fn paint(scene: &mut Scene, transform: Affine, clip: Clip, shadow: &BoxShadow) {
    let color = to_vello(shadow.color);
    let std_dev = f64::from(shadow.blur / 2.0);
    let moved = clip.rect.translate(shadow.offset_x, shadow.offset_y);
    if !shadow.inset {
        let shape = outset_signed(moved, shadow.spread);
        let radii = spread_radii(clip.radii, shadow.spread);
        // Everything the shadow reaches, less the box.
        let reach = union(outset(shape, blur_extent(shadow.blur) + 1.0), clip.rect);
        let mut outside = rounded_rect(reach, Radii::default());
        append_rounded_rect(&mut outside, clip.rect, clip.radii);
        scene.push_clip_layer(Fill::EvenOdd, transform, &outside);
        if shadow.blur > 0.0 {
            scene.draw_blurred_rounded_rect(
                transform,
                kurbo_rect(shape),
                color,
                uniform_radius(radii),
                std_dev,
            );
        } else {
            scene.fill(
                Fill::NonZero,
                transform,
                color,
                None,
                &rounded_rect(shape, radii),
            );
        }
        scene.pop_layer();
        return;
    }
    // Inset: the padding box darkened everywhere but a hole the box's shape
    // moved and shrunk by the spread, blurred at its edges.
    let hole = outset_signed(moved, -shadow.spread);
    let radii = spread_radii(clip.radii, -shadow.spread);
    let inside = rounded_rect(clip.rect, clip.radii);
    scene.push_clip_layer(Fill::NonZero, transform, &inside);
    if shadow.blur > 0.0 {
        scene.draw_blurred_rounded_rect_in(
            &kurbo_rect(outset(clip.rect, 1.0)),
            transform,
            kurbo_rect(hole),
            color,
            uniform_radius(radii),
            std_dev,
            true,
        );
    } else {
        let mut ring = rounded_rect(outset(clip.rect, 1.0), Radii::default());
        if hole.width > 0.0 && hole.height > 0.0 {
            append_rounded_rect(&mut ring, hole, radii);
        }
        scene.fill(Fill::EvenOdd, transform, color, None, &ring);
    }
    scene.pop_layer();
}

/// `rect` grown by `by` on every side, or shrunk if `by` is negative,
/// down to nothing.
fn outset_signed(rect: Rect, by: f32) -> Rect {
    let width = (rect.width + by * 2.0).max(0.0);
    let height = (rect.height + by * 2.0).max(0.0);
    Rect::new(
        rect.x + (rect.width - width) / 2.0,
        rect.y + (rect.height - height) / 2.0,
        width,
        height,
    )
}

/// The smallest rectangle around both `a` and `b`.
fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(
        x,
        y,
        a.right().max(b.right()) - x,
        a.bottom().max(b.bottom()) - y,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreads_shapes_and_radii() {
        let rect = Rect::new(10.0, 10.0, 20.0, 10.0);
        assert_eq!(outset_signed(rect, 2.0), Rect::new(8.0, 8.0, 24.0, 14.0));
        // Shrinking past nothing leaves an empty rectangle at the centre.
        assert_eq!(outset_signed(rect, -6.0), Rect::new(16.0, 15.0, 8.0, 0.0));
        let radii = Radii([(4.0, 4.0), (0.0, 0.0), (4.0, 2.0), (1.0, 1.0)]);
        assert_eq!(
            spread_radii(radii, 2.0),
            Radii([(6.0, 6.0), (0.0, 0.0), (6.0, 4.0), (3.0, 3.0)])
        );
        assert_eq!(
            spread_radii(radii, -3.0),
            Radii([(1.0, 1.0), (0.0, 0.0), (1.0, 0.0), (0.0, 0.0)])
        );
        assert_eq!(uniform_radius(radii), 4.0);
    }
}
