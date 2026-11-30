//! The order a page paints in: stacking contexts, positioned layers by
//! `z-index`, overflow clips and opacity, as CSS 2.2 Appendix E describes
//! (simplified: in-flow blocks paint their background, then their content,
//! depth first).
//!
//! Painting and hit-testing both walk [`PageLayout::paint_order`], so what's
//! found under a point is what's drawn there.

use prism_css::Position;
use prism_dom::NodeId;

use crate::fragment::{
    BoxFragment, Clip, Fragment, MarkerFragment, PageLayout, Rect, TextFragment,
};

/// One step of painting a page.
#[derive(Debug)]
pub enum PaintStep<'a> {
    /// A box's background and borders. `node` is the box's element, or for
    /// an anonymous box the nearest element around it.
    Box {
        fragment: &'a BoxFragment,
        node: Option<NodeId>,
    },
    /// An inline formatting context's text, and its inline boxes, inside
    /// the element `container`.
    Text {
        fragment: &'a TextFragment,
        container: Option<NodeId>,
    },
    Marker(&'a MarkerFragment),
    /// Clips what's painted until the matching [`PaintStep::Pop`] to a
    /// rectangle, perhaps with rounded corners, within any clip already in
    /// force.
    PushClip(Clip),
    /// Paints what follows, until the matching [`PaintStep::Pop`], into a
    /// group composited with this opacity.
    PushOpacity(f32),
    /// Applies filter functions, in order, to what's been painted since
    /// the last [`PaintStep::PushOpacity`], which the matching
    /// [`PaintStep::Pop`] then composites.
    Filter(&'a [prism_css::FilterFunction]),
    Pop,
}

impl PageLayout {
    /// Every step of painting the page, in order.
    pub fn paint_order(&self) -> Vec<PaintStep<'_>> {
        let mut steps = Vec::new();
        if let Some(root) = &self.root {
            let layer = Layer {
                fragment: root,
                outer: None,
                z: 0,
                clip: None,
                clip_for_absolute: None,
            };
            Painter { steps: &mut steps }.context(&layer);
        }
        steps
    }
}

/// A box painted as a layer of a stacking context: positioned, or making
/// a stacking context of its own.
struct Layer<'a> {
    fragment: &'a BoxFragment,
    /// The nearest element around the box.
    outer: Option<NodeId>,
    /// Its `z-index`, 0 for `auto`.
    z: i32,
    /// The clip in force for the box, from the boxes around it.
    clip: Option<Rect>,
    /// The clip in force for absolutely positioned boxes inside it whose
    /// containing block is further out.
    clip_for_absolute: Option<Rect>,
}

fn intersect(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    match (a, b) {
        (Some(a), Some(b)) => {
            let x = a.x.max(b.x);
            let y = a.y.max(b.y);
            let right = a.right().min(b.right());
            let bottom = a.bottom().min(b.bottom());
            Some(Rect::new(x, y, (right - x).max(0.0), (bottom - y).max(0.0)))
        }
        (a, None) => a,
        (None, b) => b,
    }
}

struct Painter<'s, 'a> {
    steps: &'s mut Vec<PaintStep<'a>>,
}

impl<'a> Painter<'_, 'a> {
    /// Paints the stacking context `root` makes: its negative layers, its
    /// own in-flow content, then its other layers, each in `z-index` order
    /// and tree order within that.
    fn context(&mut self, root: &Layer<'a>) {
        let mut layers = Vec::new();
        let node = root.fragment.node.or(root.outer);
        let inside = intersect(root.clip, root.fragment.clip);
        let for_absolute = if root.fragment.position.is_positioned() {
            inside
        } else {
            root.clip_for_absolute
        };
        collect(root.fragment, node, inside, for_absolute, &mut layers);
        layers.sort_by_key(|layer| layer.z);
        let (negative, rest): (Vec<_>, Vec<_>) = layers.into_iter().partition(|l| l.z < 0);
        for layer in &negative {
            self.layer(layer);
        }
        self.flow(root.fragment, root.outer);
        for layer in &rest {
            self.layer(layer);
        }
    }

    /// Paints a layer, in the clip its position puts it in.
    fn layer(&mut self, layer: &Layer<'a>) {
        if let Some(clip) = layer.clip {
            self.steps.push(PaintStep::PushClip(Clip::rect(clip)));
        }
        let fragment = layer.fragment;
        if fragment.makes_stacking_context() {
            // A filter's opacity() fades the group like `opacity` does.
            let filter = fragment.filter.as_deref();
            let alpha =
                filter
                    .unwrap_or_default()
                    .iter()
                    .fold(fragment.opacity, |alpha, function| match function {
                        prism_css::FilterFunction::Opacity(amount) => alpha * amount,
                        _ => alpha,
                    });
            let grouped = alpha < 1.0 || filter.is_some();
            if grouped {
                self.steps.push(PaintStep::PushOpacity(alpha));
            }
            self.context(layer);
            if let Some(filter) = filter {
                self.steps.push(PaintStep::Filter(filter));
            }
            if grouped {
                self.steps.push(PaintStep::Pop);
            }
        } else {
            // A positioned box with `z-index: auto`: its positioned
            // descendants were collected into the stacking context around
            // it.
            self.flow(fragment, layer.outer);
        }
        if layer.clip.is_some() {
            self.steps.push(PaintStep::Pop);
        }
    }

    /// Paints `fragment` and its in-flow content, leaving out layers, which
    /// the stacking context paints.
    fn flow(&mut self, fragment: &'a BoxFragment, outer: Option<NodeId>) {
        let node = fragment.node.or(outer);
        if fragment.visible {
            self.steps.push(PaintStep::Box { fragment, node });
        }
        if let Some(clip) = fragment.content_clip() {
            self.steps.push(PaintStep::PushClip(clip));
        }
        for child in &fragment.children {
            match child {
                Fragment::Box(child) if child.is_layered() => {}
                Fragment::Box(child) => self.flow(child, node),
                Fragment::Text(text) => self.steps.push(PaintStep::Text {
                    fragment: text,
                    container: node,
                }),
                Fragment::Marker(marker) => self.steps.push(PaintStep::Marker(marker)),
            }
        }
        if fragment.clip.is_some() {
            self.steps.push(PaintStep::Pop);
        }
    }
}

/// Collects the layers of the stacking context that `fragment`'s children
/// are in, in tree order. `clip` is the clip in force inside `fragment`,
/// and `clip_for_absolute` the one for absolutely positioned boxes whose
/// containing block is outside it.
fn collect<'a>(
    fragment: &'a BoxFragment,
    node: Option<NodeId>,
    clip: Option<Rect>,
    clip_for_absolute: Option<Rect>,
    layers: &mut Vec<Layer<'a>>,
) {
    for child in &fragment.children {
        let Fragment::Box(child) = child else {
            continue;
        };
        let child_node = child.node.or(node);
        if !child.is_layered() {
            let inside = intersect(clip, child.clip);
            collect(child, child_node, inside, clip_for_absolute, layers);
            continue;
        }
        let own_clip = match child.position {
            Position::Absolute => clip_for_absolute,
            Position::Fixed => None,
            _ => clip,
        };
        let inside = intersect(own_clip, child.clip);
        layers.push(Layer {
            fragment: child,
            outer: node,
            z: child.z_index.unwrap_or(0),
            clip: own_clip,
            clip_for_absolute: if child.position.is_positioned() {
                inside
            } else {
                clip_for_absolute
            },
        });
        // A positioned box with `z-index: auto` doesn't make a stacking
        // context: the layers inside it belong to this one.
        if !child.makes_stacking_context() {
            collect(child, child_node, inside, inside, layers);
        }
    }
}
