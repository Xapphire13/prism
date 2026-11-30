//! Floats: where they go in a block formatting context, and the space
//! they leave beside them for lines and for boxes that start their own
//! formatting context (CSS 2.2 § 9.5).
//!
//! Coordinates are in the formatting context's own space: its root's
//! border box has its top-left at (0, 0).

use prism_css::{Clear, Float};

use crate::fragment::Rect;

/// A float placed in a formatting context: its margin box.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placed {
    side: Float,
    rect: Rect,
}

/// The floats placed in one block formatting context so far.
#[derive(Debug, Default)]
pub(crate) struct Floats {
    placed: Vec<Placed>,
}

impl Floats {
    pub(crate) fn is_empty(&self) -> bool {
        self.placed.is_empty()
    }

    /// The part of `left..right` free of floats across the band from `y`
    /// down `height` (at least the line at `y`).
    pub(crate) fn band(&self, y: f32, height: f32, left: f32, right: f32) -> (f32, f32) {
        let bottom = y + height.max(f32::EPSILON);
        let (mut start, mut end) = (left, right);
        for float in &self.placed {
            if float.rect.y >= bottom || float.rect.bottom() <= y {
                continue;
            }
            match float.side {
                Float::Left => start = start.max(float.rect.right()),
                Float::Right => end = end.min(float.rect.x),
                Float::None => {}
            }
        }
        (start, end.max(start))
    }

    /// The next place below `y` where a float ends, and so where the space
    /// beside floats may widen.
    pub(crate) fn next_edge_below(&self, y: f32) -> Option<f32> {
        self.placed
            .iter()
            .map(|float| float.rect.bottom())
            .filter(|&bottom| bottom > y)
            .min_by(f32::total_cmp)
    }

    /// The bottom of the floats `clear` moves a box below, or `None` if
    /// there are none.
    pub(crate) fn clearance(&self, clear: Clear) -> Option<f32> {
        self.placed
            .iter()
            .filter(|float| clear.clears(float.side))
            .map(|float| float.rect.bottom())
            .max_by(f32::total_cmp)
    }

    /// The bottom of every float, for a formatting context's root to
    /// contain them.
    pub(crate) fn bottom(&self) -> Option<f32> {
        self.placed
            .iter()
            .map(|float| float.rect.bottom())
            .max_by(f32::total_cmp)
    }

    /// Places a float whose margin box is `width` by `height` on `side` of
    /// `left..right`, as high as it can go at or below `y`: no higher than
    /// an earlier float, and where it fits beside the floats already there
    /// (or below them all, if it never fits), and below the floats `clear`
    /// says. Returns its top-left.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn place(
        &mut self,
        side: Float,
        clear: Clear,
        width: f32,
        height: f32,
        y: f32,
        left: f32,
        right: f32,
    ) -> (f32, f32) {
        // A float's top is no higher than any earlier float's.
        let mut y = self
            .placed
            .iter()
            .map(|float| float.rect.y)
            .fold(y, f32::max);
        if let Some(bottom) = self.clearance(clear) {
            y = y.max(bottom);
        }
        loop {
            let (start, end) = self.band(y, height, left, right);
            // It fits, or nothing narrows the line here.
            if end - start >= width - 0.01 || (start == left && end == right) {
                let x = match side {
                    Float::Right => end - width,
                    _ => start,
                };
                self.placed.push(Placed {
                    side,
                    rect: Rect::new(x, y, width, height),
                });
                return (x, y);
            }
            match self.next_edge_below(y) {
                Some(next) => y = next,
                None => {
                    let x = match side {
                        Float::Right => right - width,
                        _ => left,
                    };
                    self.placed.push(Placed {
                        side,
                        rect: Rect::new(x, y, width, height),
                    });
                    return (x, y);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_stack_beside_each_other_then_wrap() {
        let mut floats = Floats::default();
        assert_eq!(
            floats.place(Float::Left, Clear::None, 40.0, 10.0, 0.0, 0.0, 100.0),
            (0.0, 0.0)
        );
        assert_eq!(
            floats.place(Float::Left, Clear::None, 40.0, 20.0, 0.0, 0.0, 100.0),
            (40.0, 0.0)
        );
        // No room beside them: below both, as a left float can't go left
        // of an earlier left float it's level with.
        assert_eq!(
            floats.place(Float::Left, Clear::None, 40.0, 10.0, 0.0, 0.0, 100.0),
            (0.0, 20.0)
        );
        // No higher than the floats before it.
        assert_eq!(
            floats.place(Float::Right, Clear::None, 10.0, 5.0, 0.0, 0.0, 100.0),
            (90.0, 20.0)
        );
        assert_eq!(floats.band(0.0, 5.0, 0.0, 100.0), (80.0, 100.0));
        assert_eq!(floats.band(12.0, 1.0, 0.0, 100.0), (80.0, 100.0));
        assert_eq!(floats.band(22.0, 1.0, 0.0, 100.0), (40.0, 90.0));
        assert_eq!(floats.band(30.0, 1.0, 0.0, 100.0), (0.0, 100.0));
        assert_eq!(floats.clearance(Clear::Left), Some(30.0));
        assert_eq!(floats.clearance(Clear::Right), Some(25.0));
        assert_eq!(floats.next_edge_below(0.0), Some(10.0));
        assert_eq!(floats.bottom(), Some(30.0));
    }

    #[test]
    fn a_float_wider_than_the_space_goes_below_others() {
        let mut floats = Floats::default();
        floats.place(Float::Left, Clear::None, 60.0, 10.0, 0.0, 0.0, 100.0);
        assert_eq!(
            floats.place(Float::Right, Clear::None, 80.0, 10.0, 0.0, 0.0, 100.0),
            (20.0, 10.0)
        );
        // Wider than the container: placed anyway, at the start.
        assert_eq!(
            floats.place(Float::Left, Clear::None, 200.0, 10.0, 0.0, 0.0, 100.0),
            (0.0, 20.0)
        );
        // A float that clears goes below the floats it clears.
        assert_eq!(
            floats.place(Float::Right, Clear::Left, 10.0, 10.0, 0.0, 0.0, 100.0),
            (90.0, 30.0)
        );
    }
}
