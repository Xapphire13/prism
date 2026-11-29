//! Finding what's under a point on a laid-out page.

use parley::{Cursor, PositionedLayoutItem};
use prism_dom::NodeId;

use crate::fragment::{BoxFragment, Fragment, PageLayout, TextFragment};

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
    /// Boxes aren't clipped, so content overflowing its box is still
    /// found. List markers count as part of their list item.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<HitResult> {
        hit_box(self.root.as_ref()?, x, y, None)
    }
}

/// The hit in `fragment` or its content, if any. `outer` is the nearest
/// element around it, for anonymous boxes.
fn hit_box(fragment: &BoxFragment, x: f32, y: f32, outer: Option<NodeId>) -> Option<HitResult> {
    let node = fragment.node.or(outer);
    // Later children paint over earlier ones.
    for child in fragment.children.iter().rev() {
        let hit = match child {
            Fragment::Box(child) => hit_box(child, x, y, node),
            Fragment::Text(text) => node.and_then(|node| hit_text(text, x, y, node)),
            Fragment::Marker(_) => None,
        };
        if hit.is_some() {
            return hit;
        }
    }
    fragment.border_rect.contains(x, y).then_some(())?;
    Some(HitResult {
        node: node?,
        text_offset: None,
    })
}

/// The hit in an inline formatting context in `container`: the inline
/// element whose glyphs, edges or box are under the point, or `container`
/// for its own text.
fn hit_text(text: &TextFragment, x: f32, y: f32, container: NodeId) -> Option<HitResult> {
    let (lx, ly) = (x - text.origin.0, y - text.origin.1);
    let span_node = |span: Option<usize>| span.map_or(container, |index| text.spans[index]);
    for line in text.layout.lines() {
        let metrics = line.metrics();
        if ly < metrics.block_min_coord || ly >= metrics.block_max_coord {
            continue;
        }
        for item in line.items() {
            let (left, right, node) = match item {
                PositionedLayoutItem::GlyphRun(run) => (
                    run.offset(),
                    run.offset() + run.advance(),
                    span_node(run.style().brush.span.map(|s| s as usize)),
                ),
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
