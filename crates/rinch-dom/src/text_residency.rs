//! Which IFC roots keep their shaped lines, and putting back the ones that
//! did not (`docs/internals/layout-and-style-invalidation.md`, "Text far from view").
//!
//! An IFC root's [`InlineLayout`] holds the `parley::Layout` its text was
//! shaped into: every glyph, cluster and run of every line, about 25 times
//! the bytes of the text itself. Paint, hit testing, carets, selection and
//! the text queries read it; layout does not (an IFC root is measured
//! through `NodeTree::ifc_measure_cache`, and its box is final once laid
//! out). So for a root nobody can see — scrolled a few views out of its
//! scroll container, cut off by an `overflow` clip, outside the window, or
//! not in the document at all — the glyphs are dead weight until something
//! looks again.
//!
//! [`RinchDocument::settle_text_residency`] **evicts** them: it drops the
//! layout of each root that is far from everything that could show it,
//! keeping the [`LinesSummary`] the whole-document walks read every frame
//! (see [`crate::shaped_text`]), and shapes again, ahead of time, each evicted
//! root that has come near. Anything that reads glyphs calls
//! [`ensure_shaped`] first, which shapes an evicted root again on the spot,
//! from a shared borrow of the tree — what a query holds.
//!
//! **Exactness.** Shaping again must give the lines that were dropped, glyph
//! for glyph, or a box laid out for the old lines would draw different ones.
//! The tree is the same: a root whose text, styles or width changed is a
//! dirty root, and a dirty root is shaped afresh, not restored. The fonts are
//! the same: the root is shaped with a frozen copy of the document's
//! `FontContext` ([`RestoreContext`]), taken at the font generation the root
//! was shaped in. Registering fonts (`RinchDocument::note_fonts_registered`)
//! invalidates every IFC root, dropping its lines whether resident or
//! evicted, so no root shaped with the old fonts is frozen with the new
//! ones, and none evicted with the old ones is restored: the next layout
//! shapes them all afresh. And it is
//! checked: the restored layout must give the dropped one's summary and
//! glyph [`fingerprint`]. A root that does not is counted
//! (`text_restore_mismatches`) and laid out again at the next pass.
//!
//! **Which roots.** Only roots whose lines no whole-document walk reads the
//! glyphs of (see [`evictable`]): text and `<br>` only, no inline element,
//! no atomic inline, no `text-overflow` cut, no `line-clamp`, no out-of-flow
//! box placed on the lines. Those walks (scrollable overflow, layer bounds,
//! ink past the lines, hit-test extents) then read only the summary.
//!
//! [`InlineLayout`]: crate::node::InlineLayout
//! [`RinchDocument::settle_text_residency`]: crate::dom_impl::RinchDocument::settle_text_residency
//! [`LinesSummary`]: crate::shaped_text::LinesSummary

use crate::dom_impl::RinchDocument;
use crate::ifc::AlignWidth;
use crate::node::{InlineLayout, NodeTree, RawNodeId};
use crate::node_slab::NodeSlab;
use crate::perf::Counter;
use crate::shaped_text::{Evicted, LinesSummary, fingerprint};
use peniko::Brush;
use std::cell::RefCell;
use std::sync::{Arc, Mutex};

/// How many of its clip's (or the window's) sizes away from it a root must
/// be to be evicted: two views beyond what can be seen.
const EVICT_AT: f64 = 2.0;
/// How near an evicted root must come to be shaped again ahead of the paint
/// that would draw it: within one view.
const RESTORE_AT: f64 = 1.0;

/// The fonts an evicted root was shaped with, frozen, and a layout context
/// to shape it again in: one per font generation, shared by every root
/// evicted in it.
pub(crate) struct RestoreContext {
    cx: Mutex<(parley::FontContext, parley::LayoutContext<Brush>)>,
}

/// The residency state a [`NodeTree`] keeps (`NodeTree::text_residency`).
#[derive(Default)]
pub struct TextResidency {
    /// The frozen fonts of the current font generation, once a root was
    /// evicted in it: `(font_generation, context)`.
    snapshot: Option<(u64, Arc<RestoreContext>)>,
    /// What the last pass looked at, `(hit generation, text epoch, viewport
    /// width bits, viewport height bits)`: nothing moved, nothing to do.
    last_pass: Option<(u64, u64, u32, u32)>,
    /// Roots [`ensure_shaped`] put back since the last pass.
    restored: RefCell<Vec<RawNodeId>>,
    /// Roots whose restored lines were not the dropped ones.
    mismatched: RefCell<Vec<RawNodeId>>,
    /// Evict every evictable root at every pass, near or not, and restore
    /// none ahead of time: every read of glyphs then has to go through
    /// [`ensure_shaped`], so a test suite run this way finds a reader that
    /// does not. `RINCH_TEXT_EVICT_CHECK=1` in debug builds, or
    /// [`TextResidency::set_evict_everything`].
    evict_everything: Option<bool>,
}

impl TextResidency {
    /// Note that fonts were registered on the document's `FontContext`: the
    /// next eviction freezes the new fonts.
    pub(crate) fn note_fonts_changed(&mut self) {
        self.snapshot = None;
        self.last_pass = None;
    }

    /// Test support: evict every evictable root at each pass, whether or
    /// not it is near (see the field's documentation).
    #[doc(hidden)]
    pub fn set_evict_everything(&mut self, on: bool) {
        self.evict_everything = Some(on);
        self.last_pass = None;
    }

    fn evicts_everything(&self) -> bool {
        self.evict_everything.unwrap_or_else(env_evicts_everything)
    }
}

/// `RINCH_TEXT_EVICT_CHECK=1`, read once; never in a release build.
fn env_evicts_everything() -> bool {
    #[cfg(debug_assertions)]
    {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| std::env::var("RINCH_TEXT_EVICT_CHECK").is_ok_and(|v| v == "1"))
    }
    #[cfg(not(debug_assertions))]
    {
        false
    }
}

/// How many IFC roots of `tree` have their lines evicted now.
pub fn evicted_count(tree: &NodeTree) -> usize {
    tree.nodes
        .iter()
        .filter(|(_, n)| {
            n.text_layout
                .as_ref()
                .is_some_and(|l| !l.layout.is_resident())
        })
        .count()
}

/// Make IFC root `root`'s glyphs readable: shape them again if they were
/// evicted. Call it before reading anything of `InlineLayout::layout` that
/// is not one of [`crate::shaped_text::ShapedText`]'s summary methods. Cheap
/// when they are here. Answers whether they are (`false`: `root` has no
/// lines).
pub fn ensure_shaped(tree: &NodeTree, root: RawNodeId) -> bool {
    let Some(inline) = tree.nodes.get(root).and_then(|n| n.text_layout.as_deref()) else {
        return false;
    };
    if inline.layout.is_resident() {
        return true;
    }
    let Some(evicted) = inline.layout.evicted() else {
        return false;
    };
    let layout = shape_again(&tree.nodes, root, inline, evicted);
    let same = LinesSummary::of(
        &layout,
        measured_width_of(inline, &layout),
        unbroken_of(&layout),
    ) == evicted.summary
        && fingerprint(&layout) == evicted.fingerprint;
    tree.perf.bump(Counter::TextLayoutsRestored);
    if !same {
        tree.perf.bump(Counter::TextRestoreMismatches);
        tree.text_residency.mismatched.borrow_mut().push(root);
    }
    if inline.layout.restore(layout) {
        tree.text_residency.restored.borrow_mut().push(root);
    }
    true
}

/// Shape `root` again as `shape_ifc_root_paint_layout` did, with the fonts
/// it was shaped with.
fn shape_again(
    nodes: &NodeSlab,
    root: RawNodeId,
    inline: &InlineLayout,
    evicted: &Evicted,
) -> parley::Layout<Brush> {
    let mut cx = evicted
        .restore
        .cx
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (font_cx, layout_cx) = &mut *cx;
    let (rebuilt, _) = RinchDocument::build_inline_layout(
        nodes,
        root,
        Some(inline.max_width),
        Some(AlignWidth {
            width: inline.align_width,
            up_to: inline.max_width,
        }),
        1.0,
        font_cx,
        layout_cx,
        None,
        inline.float_bands.as_ref(),
        None,
    );
    rebuilt.layout.into_resident()
}

fn measured_width_of(inline: &InlineLayout, layout: &parley::Layout<Brush>) -> f32 {
    crate::node::measured_width_of(
        layout,
        &inline.text_content,
        inline.preserves_spaces,
        inline.max_width,
        &inline.break_spaces,
    )
}

fn unbroken_of(layout: &parley::Layout<Brush>) -> f32 {
    crate::node::unbroken_min_content(layout)
}

/// Whether `root`'s lines may be evicted: not about to be shaped again, and read by no
/// whole-document walk but through their summary. A root holding an inline
/// element is not: hit extents, ink past the lines and outlines find its
/// fragments in the glyphs. Nor is one carrying a read-only text selection,
/// whose highlight's reach the damage walks measure from the glyphs.
fn evictable(tree: &NodeTree, root: RawNodeId) -> bool {
    let Some(inline) = tree.nodes.get(root).and_then(|n| n.text_layout.as_deref()) else {
        return false;
    };
    let Some(layout) = inline.layout.resident() else {
        return false;
    };
    !tree.nodes[root].carries_text_selection()
        && !tree.dirty_ifc_text_roots.contains(&root)
        && layout.inline_boxes().len() == 0
        && inline.ellipsis.is_none()
        && inline.line_clamp.is_none()
        && inline.out_of_flow.is_empty()
        && inline.span_fragments.is_empty()
        && inline.background_spans.is_empty()
        && inline.decoration_spans.is_empty()
        && !inline.shifts_glyphs()
        && inline.relative_spans_resting.is_empty()
        && inline.child_positions.iter().all(|&(id, _)| {
            tree.nodes
                .get(id)
                .is_none_or(|n| !n.is_element() || n.tag() == Some("br"))
        })
}

/// How far a root is from being seen.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Distance {
    /// Within [`RESTORE_AT`] views of every clip and the window.
    Near,
    /// Between the two.
    Between,
    /// More than [`EVICT_AT`] views from a clip or the window, or out of the
    /// document, or under `display: none`.
    Far,
}

type Rect = peniko::kurbo::Rect;

/// Whether `r` meets `clip` grown by `k` times its size on each axis.
fn meets_grown(r: Rect, clip: Rect, k: f64) -> bool {
    let (gx, gy) = (clip.width() * k, clip.height() * k);
    r.x0 <= clip.x1 + gx && r.x1 >= clip.x0 - gx && r.y0 <= clip.y1 + gy && r.y1 >= clip.y0 - gy
}

/// How far IFC root `root` is from being seen: its painted box against the
/// painted box of each ancestor that clips its overflow, up to the first
/// absolutely or fixed positioned box (which can escape the clips above it),
/// and against the window. `clips` memoizes the clip boxes for one pass.
///
/// A root that is, or is inside, a `position: sticky` box is always
/// [`Distance::Near`]. Paint places a sticky box by walking *up* to its
/// nearest scroll container and holding it at its `top` below the scrolled
/// edge (`paint::sticky_y`), an offset [`crate::paint::painted_border_box`]
/// does not apply: measured from that box, a sticky header at the top of a
/// scroller scrolled a few views down is "far", and was evicted after every
/// frame that painted it. Rather than a second copy of paint's sticky walk to
/// drift from the first (the layer-bounds walk declines it for the same
/// reason, answering `Unknown`), such a root is kept: a sticky box is held
/// in view by design.
fn distance(
    tree: &NodeTree,
    root: RawNodeId,
    window: Rect,
    clips: &mut rustc_hash::FxHashMap<RawNodeId, Rect>,
) -> Distance {
    use crate::computed_style::{DisplayValue, PositionValue};
    // In the document, not hidden, and placed by a sticky box?
    let mut at = Some(root);
    let mut connected = false;
    let mut sticky = false;
    while let Some(id) = at {
        let Some(node) = tree.nodes.get(id) else {
            break;
        };
        if node.computed_style.display == DisplayValue::None {
            return Distance::Far;
        }
        // The value `paint::sticky_y` keys on.
        sticky |= node.computed_style.position == PositionValue::Sticky;
        if id == tree.root_id {
            connected = true;
            break;
        }
        at = node.parent;
    }
    if !connected {
        return Distance::Far;
    }
    if sticky {
        return Distance::Near;
    }
    let r = crate::paint::painted_border_box(tree, root, 1.0);
    let mut near = meets_grown(r, window, RESTORE_AT);
    if !meets_grown(r, window, EVICT_AT) {
        return Distance::Far;
    }
    let escapes = |id: RawNodeId| {
        tree.nodes.get(id).is_some_and(|n| {
            matches!(
                n.computed_style.position,
                PositionValue::Absolute | PositionValue::Fixed
            )
        })
    };
    let mut at = if escapes(root) {
        None
    } else {
        tree.nodes.get(root).and_then(|n| n.parent)
    };
    while let Some(id) = at {
        let Some(node) = tree.nodes.get(id) else {
            break;
        };
        if node.clips_overflow() {
            let clip = *clips
                .entry(id)
                .or_insert_with(|| crate::paint::painted_border_box(tree, id, 1.0));
            if !meets_grown(r, clip, EVICT_AT) {
                return Distance::Far;
            }
            near &= meets_grown(r, clip, RESTORE_AT);
        }
        if escapes(id) {
            break;
        }
        at = node.parent;
    }
    if near {
        Distance::Near
    } else {
        Distance::Between
    }
}

impl RinchDocument {
    /// Evict the shaped lines of the IFC roots far from view, and shape
    /// again the evicted ones that came near (see the
    /// [module documentation](crate::text_residency)). Run after layout and
    /// after each paint; it does nothing when no box moved, no scroll offset
    /// changed and no text was shaped since it last ran.
    pub fn settle_text_residency(&mut self) {
        if self.tree.layout_dirty {
            return;
        }
        self.settle_restored();
        let tree = &mut self.tree;
        let everything = tree.text_residency.evicts_everything();
        let key = (
            tree.hit_cache.generation(),
            tree.text_layout_epoch,
            tree.viewport.width.to_bits(),
            tree.viewport.height.to_bits(),
        );
        if !everything && tree.text_residency.last_pass == Some(key) {
            return;
        }
        tree.text_residency.last_pass = Some(key);
        let window = Rect::new(
            0.0,
            0.0,
            tree.viewport.width as f64,
            tree.viewport.height as f64,
        );
        let mut clips = rustc_hash::FxHashMap::default();
        let mut evict = Vec::new();
        let mut restore = Vec::new();
        for (id, node) in tree.nodes.iter() {
            let Some(inline) = node.text_layout.as_deref() else {
                continue;
            };
            let resident = inline.layout.is_resident();
            if everything {
                if resident && evictable(tree, id) {
                    evict.push(id);
                }
                continue;
            }
            match distance(tree, id, window, &mut clips) {
                Distance::Far if resident && evictable(tree, id) => evict.push(id),
                Distance::Near if !resident => restore.push(id),
                _ => {}
            }
        }
        for id in restore {
            ensure_shaped(tree, id);
        }
        self.settle_restored();
        let tree = &mut self.tree;
        if evict.is_empty() || tree.layout_dirty {
            return;
        }
        let restore_cx = match &tree.text_residency.snapshot {
            Some((generation, cx)) if *generation == tree.font_generation => cx.clone(),
            _ => {
                let cx = Arc::new(RestoreContext {
                    cx: Mutex::new((self.font_cx.clone(), parley::LayoutContext::new())),
                });
                tree.text_residency.snapshot = Some((tree.font_generation, cx.clone()));
                cx
            }
        };
        for id in evict {
            let Some(inline) = tree
                .nodes
                .get_mut(id)
                .and_then(|n| n.text_layout.as_deref_mut())
            else {
                continue;
            };
            let Some(layout) = inline.layout.resident() else {
                continue;
            };
            let summary = LinesSummary::of(
                layout,
                inline.measured_width(),
                crate::node::unbroken_min_content(layout),
            );
            let evicted = Evicted {
                summary,
                fingerprint: fingerprint(layout),
                restore: restore_cx.clone(),
            };
            drop(inline.layout.evict(evicted));
            tree.perf.bump(Counter::TextLayoutsEvicted);
        }
    }
}

impl RinchDocument {
    /// Forget what eviction kept of the roots restored since the last pass,
    /// and lay out again the ones whose restored lines were not the dropped
    /// ones (their boxes were sized for the dropped lines).
    fn settle_restored(&mut self) {
        let restored = std::mem::take(self.tree.text_residency.restored.get_mut());
        for id in restored {
            if let Some(inline) = self
                .tree
                .nodes
                .get_mut(id)
                .and_then(|n| n.text_layout.as_deref_mut())
            {
                inline.layout.settle();
            }
        }
        let mismatched = std::mem::take(self.tree.text_residency.mismatched.get_mut());
        for id in mismatched {
            if self.tree.nodes.get(id).is_some() {
                self.invalidate_ifc_root(id);
                self.tree.layout_dirty = true;
            }
        }
    }
}
