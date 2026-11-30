//! Placing background image layers: sizing each layer's image in the
//! box's padding box, positioning it, and repeating it across the border
//! box, as CSS Backgrounds 3 describes (origin `padding-box`, clip
//! `border-box`, the defaults).

use prism_css::{
    BackgroundPosition, BackgroundRepeat, BackgroundSize, Color, GradientDirection,
    LengthPercentageAuto, LinearGradient, Repeat,
};
use prism_layout::Rect;

/// More tiles than this are left out, so a tiny repeating image can't
/// flood the display list.
const MAX_TILES: usize = 4096;

/// The size a layer's image is drawn at in a positioning area `area` wide
/// and tall, given its natural size (`None` for gradients, which have none).
pub(crate) fn tile_size(
    size: BackgroundSize,
    natural: Option<(f32, f32)>,
    area: (f32, f32),
) -> (f32, f32) {
    let ratio = natural
        .filter(|&(w, h)| w > 0.0 && h > 0.0)
        .map(|(w, h)| w / h);
    match size {
        BackgroundSize::Cover | BackgroundSize::Contain => {
            let Some((w, h)) = natural.filter(|&(w, h)| w > 0.0 && h > 0.0) else {
                return area;
            };
            let scale_x = area.0 / w;
            let scale_y = area.1 / h;
            let scale = if size == BackgroundSize::Cover {
                scale_x.max(scale_y)
            } else {
                scale_x.min(scale_y)
            };
            (w * scale, h * scale)
        }
        BackgroundSize::Explicit { width, height } => {
            let resolve =
                |v: LengthPercentageAuto, basis: f32| v.resolve(basis).map(|v| v.max(0.0));
            match (resolve(width, area.0), resolve(height, area.1)) {
                (Some(w), Some(h)) => (w, h),
                (Some(w), None) => (w, ratio.map_or(natural.map_or(area.1, |n| n.1), |r| w / r)),
                (None, Some(h)) => (ratio.map_or(natural.map_or(area.0, |n| n.0), |r| h * r), h),
                (None, None) => natural.unwrap_or(area),
            }
        }
    }
}

/// The rectangles a layer's image is drawn into: its tiles, from its
/// position in `area` (the padding box) repeated across `clip` (the border
/// box) as `repeat` says.
pub(crate) fn tiles(
    area: Rect,
    clip: Rect,
    tile: (f32, f32),
    position: BackgroundPosition,
    repeat: BackgroundRepeat,
) -> Vec<Rect> {
    let (mut width, mut height) = tile;
    if width <= 0.0 || height <= 0.0 {
        return Vec::new();
    }
    // `round` scales the image so a whole number fits.
    if repeat.x == Repeat::Round {
        width = area.width / (area.width / width).round().max(1.0);
    }
    if repeat.y == Repeat::Round {
        height = area.height / (area.height / height).round().max(1.0);
    }
    let x = area.x + position.x.resolve(area.width - width);
    let y = area.y + position.y.resolve(area.height - height);
    let starts = |start: f32, size: f32, repeat: Repeat, from: f32, to: f32| -> Vec<f32> {
        match repeat {
            Repeat::NoRepeat => vec![start],
            // `space` is drawn as `repeat`.
            Repeat::Repeat | Repeat::Space | Repeat::Round => {
                let first = start - ((start - from) / size).ceil() * size;
                let count = (((to - first) / size).ceil().max(0.0) as usize).min(MAX_TILES);
                (0..count).map(|i| first + i as f32 * size).collect()
            }
        }
    };
    let xs = starts(x, width, repeat.x, clip.x, clip.right());
    let ys = starts(y, height, repeat.y, clip.y, clip.bottom());
    let mut rects = Vec::with_capacity(xs.len() * ys.len());
    for &ty in &ys {
        for &tx in &xs {
            if rects.len() == MAX_TILES {
                return rects;
            }
            let rect = Rect::new(tx, ty, width, height);
            if overlaps(rect, clip) {
                rects.push(rect);
            }
        }
    }
    rects
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

/// A linear gradient laid out across `rect`: its start and end points and
/// its stops, with offsets from 0 at the start to 1 at the end.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GradientLine {
    pub start: (f32, f32),
    pub end: (f32, f32),
    pub stops: Vec<(f32, Color)>,
}

/// Lays out `gradient` across `rect`, as CSS Images 3 says: the gradient
/// line runs through the centre at its angle, long enough that the
/// corners get the first and last colors.
pub(crate) fn gradient_line(gradient: &LinearGradient, rect: Rect) -> GradientLine {
    let (w, h) = (rect.width, rect.height);
    let degrees = match gradient.direction {
        GradientDirection::Angle(degrees) => degrees,
        // Towards a corner: perpendicular to the diagonal between the other
        // two corners.
        GradientDirection::Corner { right, bottom } => {
            let angle = (w / h.max(f32::EPSILON)).atan().to_degrees();
            match (right, bottom) {
                (true, false) => angle,
                (true, true) => 180.0 - angle,
                (false, true) => 180.0 + angle,
                (false, false) => 360.0 - angle,
            }
        }
    };
    let radians = degrees.to_radians();
    let (dx, dy) = (radians.sin(), -radians.cos());
    let length = (w * dx).abs() + (h * dy).abs();
    let center = (rect.x + w / 2.0, rect.y + h / 2.0);
    let half = length / 2.0;
    let start = (center.0 - dx * half, center.1 - dy * half);
    let end = (center.0 + dx * half, center.1 + dy * half);

    // Stop positions as fractions of the line; missing ones are spread
    // evenly between their neighbours, and none goes back before the one
    // before it.
    let count = gradient.stops.len();
    let mut offsets: Vec<Option<f32>> = gradient
        .stops
        .iter()
        .map(|stop| {
            stop.position
                .map(|p| p.resolve(length) / length.max(f32::EPSILON))
        })
        .collect();
    if offsets[0].is_none() {
        offsets[0] = Some(0.0);
    }
    if offsets[count - 1].is_none() {
        offsets[count - 1] = Some(1.0);
    }
    let mut last = f32::NEG_INFINITY;
    for offset in offsets.iter_mut().flatten() {
        *offset = offset.max(last);
        last = *offset;
    }
    let mut i = 0;
    while i < count {
        if offsets[i].is_some() {
            i += 1;
            continue;
        }
        let before = offsets[i - 1].expect("the first stop has a position");
        let next = (i..count)
            .find(|&j| offsets[j].is_some())
            .expect("so does the last");
        let after = offsets[next].expect("found");
        let gaps = (next - i + 1) as f32;
        for (k, offset) in offsets[i..next].iter_mut().enumerate() {
            *offset = Some(before + (after - before) * (k + 1) as f32 / gaps);
        }
        i = next;
    }
    GradientLine {
        start,
        end,
        stops: gradient
            .stops
            .iter()
            .zip(offsets)
            .map(|(stop, offset)| (offset.expect("all filled in"), stop.color))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prism_css::{ColorStop, LengthPercentage};

    const AUTO: BackgroundSize = BackgroundSize::Explicit {
        width: LengthPercentageAuto::Auto,
        height: LengthPercentageAuto::Auto,
    };

    #[test]
    fn sizes_tiles() {
        let natural = Some((40.0, 20.0));
        assert_eq!(tile_size(AUTO, natural, (100.0, 100.0)), (40.0, 20.0));
        assert_eq!(tile_size(AUTO, None, (100.0, 50.0)), (100.0, 50.0));
        assert_eq!(
            tile_size(BackgroundSize::Cover, natural, (100.0, 100.0)),
            (200.0, 100.0)
        );
        assert_eq!(
            tile_size(BackgroundSize::Contain, natural, (100.0, 100.0)),
            (100.0, 50.0)
        );
        let width_only = BackgroundSize::Explicit {
            width: LengthPercentageAuto::Px(10.0),
            height: LengthPercentageAuto::Auto,
        };
        assert_eq!(tile_size(width_only, natural, (100.0, 100.0)), (10.0, 5.0));
        let percent = BackgroundSize::Explicit {
            width: LengthPercentageAuto::Percent(1.0),
            height: LengthPercentageAuto::Auto,
        };
        assert_eq!(tile_size(percent, natural, (150.0, 100.0)), (150.0, 75.0));
    }

    fn position(x: LengthPercentage, y: LengthPercentage) -> BackgroundPosition {
        BackgroundPosition { x, y }
    }

    #[test]
    fn positions_and_repeats_tiles() {
        let area = Rect::new(10.0, 10.0, 100.0, 50.0);
        let clip = Rect::new(0.0, 0.0, 120.0, 70.0);
        let no_repeat = BackgroundRepeat {
            x: Repeat::NoRepeat,
            y: Repeat::NoRepeat,
        };
        // A sprite: an offset into a tall image, not repeated.
        let sprite = tiles(
            area,
            clip,
            (20.0, 200.0),
            position(LengthPercentage::Px(0.0), LengthPercentage::Px(-126.0)),
            no_repeat,
        );
        assert_eq!(sprite, [Rect::new(10.0, -116.0, 20.0, 200.0)]);
        // Centred.
        let centred = tiles(
            area,
            clip,
            (20.0, 10.0),
            position(
                LengthPercentage::Percent(0.5),
                LengthPercentage::Percent(0.5),
            ),
            no_repeat,
        );
        assert_eq!(centred, [Rect::new(50.0, 30.0, 20.0, 10.0)]);
        // Repeated across the whole border box, starting before it.
        let repeated = tiles(
            area,
            clip,
            (50.0, 40.0),
            position(LengthPercentage::Px(0.0), LengthPercentage::Px(0.0)),
            BackgroundRepeat::default(),
        );
        // Columns at -40, 10, 60 and 110; rows at -30, 10 and 50.
        assert_eq!(repeated.len(), 4 * 3);
        assert_eq!(repeated[0], Rect::new(-40.0, -30.0, 50.0, 40.0));
    }

    #[test]
    fn lays_out_gradients() {
        let stop = |color, position| ColorStop { color, position };
        let gradient = LinearGradient {
            direction: GradientDirection::Angle(180.0),
            stops: vec![
                stop(Color::BLACK, None),
                stop(Color::TRANSPARENT, None),
                stop(Color::BLACK, Some(LengthPercentage::Px(30.0))),
                stop(Color::BLACK, None),
            ],
        };
        let line = gradient_line(&gradient, Rect::new(0.0, 0.0, 100.0, 40.0));
        let near =
            |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3;
        assert!(near(line.start, (50.0, 0.0)), "{:?}", line.start);
        assert!(near(line.end, (50.0, 40.0)), "{:?}", line.end);
        let offsets: Vec<f32> = line.stops.iter().map(|(o, _)| *o).collect();
        for (offset, expected) in offsets.iter().zip([0.0, 0.375, 0.75, 1.0]) {
            assert!((offset - expected).abs() < 1e-5, "{offsets:?}");
        }
    }
}
