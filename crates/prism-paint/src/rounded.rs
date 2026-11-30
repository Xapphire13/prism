//! Outlines of boxes with rounded corners.

use fernui_core::vello::kurbo::{BezPath, Point};
use prism_css::Edges;
use prism_layout::{Radii, Rect};

/// How far along a quarter ellipse's tangents a cubic Bézier's control
/// points go to approximate it closely.
const KAPPA: f64 = 0.552_284_749_8;

/// The outline of `rect` with corners of `radii`, clockwise from the top
/// left corner.
pub(crate) fn rounded_rect(rect: Rect, radii: Radii) -> BezPath {
    let mut path = BezPath::new();
    append_rounded_rect(&mut path, rect, radii);
    path
}

/// Adds the outline of `rect` with corners of `radii` to `path`, as a
/// closed subpath.
pub(crate) fn append_rounded_rect(path: &mut BezPath, rect: Rect, radii: Radii) {
    let (x0, y0) = (f64::from(rect.x), f64::from(rect.y));
    let (x1, y1) = (f64::from(rect.right()), f64::from(rect.bottom()));
    let r = radii.0.map(|(x, y)| (f64::from(x), f64::from(y)));
    let [tl, tr, br, bl] = r;
    path.move_to(Point::new(x0 + tl.0, y0));
    path.line_to(Point::new(x1 - tr.0, y0));
    path.curve_to(
        Point::new(x1 - tr.0 * (1.0 - KAPPA), y0),
        Point::new(x1, y0 + tr.1 * (1.0 - KAPPA)),
        Point::new(x1, y0 + tr.1),
    );
    path.line_to(Point::new(x1, y1 - br.1));
    path.curve_to(
        Point::new(x1, y1 - br.1 * (1.0 - KAPPA)),
        Point::new(x1 - br.0 * (1.0 - KAPPA), y1),
        Point::new(x1 - br.0, y1),
    );
    path.line_to(Point::new(x0 + bl.0, y1));
    path.curve_to(
        Point::new(x0 + bl.0 * (1.0 - KAPPA), y1),
        Point::new(x0, y1 - bl.1 * (1.0 - KAPPA)),
        Point::new(x0, y1 - bl.1),
    );
    path.line_to(Point::new(x0, y0 + tl.1));
    path.curve_to(
        Point::new(x0, y0 + tl.1 * (1.0 - KAPPA)),
        Point::new(x0 + tl.0 * (1.0 - KAPPA), y0),
        Point::new(x0 + tl.0, y0),
    );
    path.close_path();
}

/// The area between the border box `rect`, with corners of `radii`, and
/// the padding box `widths` inside it, whose corners follow: a ring to
/// fill with the even-odd rule.
pub(crate) fn border_ring(rect: Rect, radii: Radii, widths: Edges<f32>) -> BezPath {
    let mut path = rounded_rect(rect, radii);
    append_rounded_rect(&mut path, rect.inset(widths), radii.shrink(widths));
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use fernui_core::vello::kurbo::Shape;

    #[test]
    fn outlines_rounded_rects() {
        let rect = Rect::new(0.0, 0.0, 100.0, 50.0);
        let square = rounded_rect(rect, Radii::default());
        assert_eq!(square.bounding_box(), vello_rect(0.0, 0.0, 100.0, 50.0));
        assert!((square.area() - 5000.0).abs() < 1e-6);
        // Circular corners of 10px take away 4 × (100 − 25π) px².
        let round = rounded_rect(rect, Radii([(10.0, 10.0); 4]));
        let expected = 5000.0 - 4.0 * (100.0 - 25.0 * std::f64::consts::PI);
        assert!((round.area() - expected).abs() < 0.5, "{}", round.area());
        assert!(round.contains(Point::new(50.0, 25.0)));
        assert!(!round.contains(Point::new(1.0, 1.0)));
    }

    #[test]
    fn rings_follow_both_curves() {
        let rect = Rect::new(0.0, 0.0, 100.0, 50.0);
        let widths = Edges {
            top: 5.0,
            right: 5.0,
            bottom: 5.0,
            left: 5.0,
        };
        let ring = border_ring(rect, Radii([(10.0, 10.0); 4]), widths);
        let inside = |x, y| ring.winding(Point::new(x, y)) % 2 != 0;
        assert!(inside(50.0, 2.0));
        assert!(!inside(50.0, 25.0));
        assert!(!inside(0.5, 0.5));
        // Inside the padding box's square corner, but outside its curve.
        assert!(inside(5.5, 5.5));
    }

    fn vello_rect(x0: f64, y0: f64, x1: f64, y1: f64) -> fernui_core::vello::kurbo::Rect {
        fernui_core::vello::kurbo::Rect::new(x0, y0, x1, y1)
    }
}
