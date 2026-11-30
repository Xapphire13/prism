//! Finding what's under a point on a laid-out page.

use parley::{Cursor, PositionedLayoutItem};
use prism_dom::NodeId;

use crate::fragment::{PageLayout, TextFragment};
use crate::paint_order::PaintStep;

/// What's under a point on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HitResult {
    /// The deepest element under the point: the innermost inline element
    /// whose text or box is there, or else the block whose box is.
    pub node: NodeId,
    /// For a point over text, the byte offset of the nearest caret
    /// position, in the text of the inline formatting context it's in
    /// (the [`TextFragment`]'s layout text, not a DOM text node).
    pub text_offset: Option<usize>,
}

impl PageLayout {
    /// What's under `(x, y)`, in page px: the deepest element there that
    /// is painted on top, or `None` if the point is outside every box.
    ///
    /// Content overflowing its box is still found, unless the box clips it.
    /// List markers count as part of their list item.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<HitResult> {
        // The last thing painted under the point is on top.
        let mut hit = None;
        // Whether the point is inside each clip pushed, innermost last;
        // opacity groups don't clip.
        let mut inside: Vec<bool> = Vec::new();
        for step in self.paint_order() {
            let clipped = inside.last() == Some(&false);
            match step {
                PaintStep::PushClip(clip) => inside.push(!clipped && clip.contains(x, y)),
                PaintStep::PushOpacity(_) => inside.push(!clipped),
                PaintStep::Filter(_) => {}
                PaintStep::Pop => {
                    inside.pop();
                }
                _ if clipped => {}
                PaintStep::Box { fragment, node } => {
                    if let Some(node) = node
                        && fragment.border_box_contains(x, y)
                    {
                        hit = Some(HitResult {
                            node,
                            text_offset: None,
                        });
                    }
                }
                PaintStep::Text {
                    fragment,
                    container,
                } => {
                    if let Some(found) = container.and_then(|c| hit_text(fragment, x, y, c)) {
                        hit = Some(found);
                    }
                }
                PaintStep::Marker(_) => {}
            }
        }
        hit
    }
}

/// The hit in an inline formatting context in `container`: the inline
/// element whose glyphs, edges or box are under the point, or `container`
/// for its own text.
fn hit_text(text: &TextFragment, x: f32, y: f32, container: NodeId) -> Option<HitResult> {
    let (lx, ly) = (x - text.origin.0, y - text.origin.1);
    let span_node = |span: Option<usize>| span.map_or(container, |index| text.spans[index]);
    for (index, line) in text.layout.lines().enumerate() {
        let metrics = line.metrics();
        // Lines moved into another column.
        let (shift_x, shift_y) = text.line_offset(index);
        let (lx, ly) = (lx - shift_x, ly - shift_y);
        for item in line.items() {
            let (left, right, node) = match item {
                PositionedLayoutItem::GlyphRun(run) => {
                    let span = run.style().brush.span;
                    // A relatively positioned span's text is drawn moved.
                    let (dx, dy) = text.offset_of(span);
                    let line_y = ly - dy;
                    if line_y < metrics.block_min_coord || line_y >= metrics.block_max_coord {
                        continue;
                    }
                    (
                        run.offset() + dx,
                        run.offset() + run.advance() + dx,
                        span_node(span.map(|s| s as usize)),
                    )
                }
                // An out-of-flow box's placeholder takes no space.
                PositionedLayoutItem::InlineBox(edge) if !crate::inline::is_edge(edge.id) => {
                    continue;
                }
                // A span's padding, border and margin at its start or end.
                PositionedLayoutItem::InlineBox(edge) => (
                    edge.x,
                    edge.x + edge.width,
                    span_node(Some((edge.id >> 1) as usize)),
                ),
            };
            if lx >= left && lx < right {
                return Some(HitResult {
                    node,
                    text_offset: Some(Cursor::from_point(&text.layout, lx, ly).index()),
                });
            }
        }
    }
    // Padding and borders reaching above or below the line, innermost
    // first.
    text.inlines
        .iter()
        .rev()
        .find(|inline| inline.rects.iter().any(|piece| piece.rect.contains(x, y)))
        .map(|inline| HitResult {
            node: inline.node,
            text_offset: None,
        })
}
