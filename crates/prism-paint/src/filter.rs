//! CSS filter functions, drawn with blend modes over a group already
//! painted into its own layer.
//!
//! Each function is a layer over the group that mixes a flat color into
//! it and composites `source-atop`, so it changes only what the group
//! drew and keeps its transparency. The layer's alpha is the function's
//! amount, blending between the group as it was and fully filtered.

use fernui_core::vello::Scene;
use fernui_core::vello::kurbo::{Affine, Rect};
use fernui_core::vello::peniko::{self, BlendMode, Compose, Fill, Mix};
use prism_css::FilterFunction;

/// Covers anything a group can draw.
const EVERYWHERE: Rect = Rect::new(-1e7, -1e7, 1e7, 1e7);

/// Applies `functions`, in order, to the open layer.
pub(crate) fn paint(scene: &mut Scene, transform: Affine, functions: &[FilterFunction]) {
    for function in functions {
        if let Some((mix, gray, amount)) = blend_of(*function) {
            scene.push_layer(
                Fill::NonZero,
                BlendMode::new(mix, Compose::SrcAtop),
                amount,
                transform,
                &EVERYWHERE,
            );
            let color = peniko::Color::new([gray, gray, gray, 1.0]);
            scene.fill(Fill::NonZero, transform, color, None, &EVERYWHERE);
            scene.pop_layer();
        }
    }
}

/// How a function is drawn: the mix of a gray of the given level into
/// the group, at an amount from 0 to 1. `None` for functions that change
/// nothing, or that Prism doesn't draw.
fn blend_of(function: FilterFunction) -> Option<(Mix, f32, f32)> {
    use FilterFunction as F;
    match function {
        // |1 − c| inverts each channel.
        F::Invert(amount) if amount > 0.0 => Some((Mix::Difference, 1.0, amount)),
        // The backdrop's luminance with a gray's saturation.
        F::Grayscale(amount) if amount > 0.0 => Some((Mix::Saturation, 0.5, amount)),
        F::Saturate(amount) if amount < 1.0 => Some((Mix::Saturation, 0.5, 1.0 - amount)),
        // c × b: multiplying by a gray darkens; dodging with a gray g
        // gives c / (1 − g), so g = 1 − 1/b brightens by b.
        F::Brightness(amount) if amount < 1.0 => Some((Mix::Multiply, amount, 1.0)),
        F::Brightness(amount) if amount > 1.0 => Some((Mix::ColorDodge, 1.0 - 1.0 / amount, 1.0)),
        // Opacity fades the group as it's composited; contrast, sepia,
        // hue rotation, blurs and shadows aren't drawn.
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use FilterFunction as F;

    #[test]
    fn chooses_blends() {
        assert_eq!(blend_of(F::Invert(1.0)), Some((Mix::Difference, 1.0, 1.0)));
        assert_eq!(blend_of(F::Invert(0.0)), None);
        assert_eq!(
            blend_of(F::Brightness(0.25)),
            Some((Mix::Multiply, 0.25, 1.0))
        );
        assert_eq!(
            blend_of(F::Brightness(2.0)),
            Some((Mix::ColorDodge, 0.5, 1.0))
        );
        assert_eq!(blend_of(F::Brightness(1.0)), None);
        assert_eq!(
            blend_of(F::Saturate(0.25)),
            Some((Mix::Saturation, 0.5, 0.75))
        );
        assert_eq!(blend_of(F::Opacity(0.5)), None);
        assert_eq!(blend_of(F::Unsupported), None);
    }
}
