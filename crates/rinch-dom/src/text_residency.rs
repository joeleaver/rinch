//! Which IFC roots keep their shaped lines, and putting back the ones that
//! did not (`docs/internals/layout-and-style-invalidation.md`, "Text out of
//! view").
//!
//! An IFC root's [`InlineLayout`] holds the `parley::Layout` its text was
//! shaped into: every glyph, cluster and run of every line, about 25 times
//! the bytes of the text itself. Paint, hit testing, carets, selection and
//! the text queries read it; layout does not (an IFC root is measured
//! through `IfcState::ifc_measure_cache`, and its box is final once laid
//! out). So for a root nobody can see — scrolled out of its scroll
//! container, cut off by an `overflow` clip, outside the window, or not in
//! the document at all — the glyphs are dead weight until something looks
//! again.
//!
//! [`RinchDocument::settle_text_residency`] **evicts** them: it drops the
//! layout of each root that nothing has read for a few painted frames,
//! keeping the [`LinesSummary`] the whole-document walks read every frame
//! (see [`crate::shaped_text`]). Anything that reads glyphs calls
//! [`ensure_shaped`] first, which shapes an evicted root again on the spot,
//! from a shared borrow of the tree — what a query holds.
//!
//! **Paint decides what is seen.** Nothing here models where paint puts a
//! box. A scroll offset, a one-axis clip, a sticky offset, a transform, a box
//! hoisted past its clips: all of them are paint's to apply, and a second
//! copy of that geometry here disagreed with paint case after case (a sticky
//! header, then #535's one-axis clip, were each evicted after every frame
//! that drew them and shaped again by the next). Instead every reader stamps
//! the root it reads (`Seen`), and paint, which reads only the roots its
//! culls let through, also records where on the target it drew the root
//! (`ensure_drawn`). Each painted frame is logged with what it repaints:
//! all of the target, or a partial frame's damage
//! (`TextResidency::begin_frame`). A root is evicted once [`EVICT_AFTER`]
//! frames that would have drawn it, had it been in view, went by with
//! nothing reading it — one such frame, for a root paint has not drawn since
//! it was shaped (the grace is for text paint drew, which may come back in a
//! frame or two; a page painted once and then still drops its off-screen
//! text after that frame):
//!
//! - a full frame would have;
//! - a partial frame would have if its damage holds all of where paint last
//!   drew the root. A box that moves, or whose clip or scroll offset moves,
//!   damages where it was and where it goes, so a root still in view after
//!   such a change is inside the damage, and paint reaches it;
//! - for a root paint never drew (shaped by layout out of view, or read only
//!   by a query), every frame would have: a newly shaped root is damaged
//!   where it lands. Were that ever wrong, it would cost one shaping: paint
//!   shapes the root again and from then on records where it is.
//!
//! So a root paint keeps drawing is never evicted, and one it stopped
//! drawing goes a few frames later. A root paint culls (outside the window,
//! a clip or the damage) is not read, so it is not kept. Nothing is shaped
//! ahead of paint: the shaping a root needs when it comes back into view is
//! done by the paint that draws it.
//!
//! **Exactness.** Shaping again must give the lines that were dropped, glyph
//! for glyph, or a box laid out for the old lines would draw different ones.
//! The tree is the same: a root whose text, styles or width changed is a
//! dirty root, and a dirty root is shaped afresh, not restored. The fonts are
//! the same: the root is shaped with a frozen copy of the document's
//! `FontContext` (`RestoreContext`), taken at the font generation the root
//! was shaped in. Registering fonts (`RinchDocument::note_fonts_registered`)
//! invalidates every IFC root, dropping its lines whether resident or
//! evicted, so no root shaped with the old fonts is frozen with the new
//! ones, and none evicted with the old ones is restored: the next layout
//! shapes them all afresh. And it is checked: the restored layout must give
//! the dropped one's summary and glyph fingerprint
//! (`shaped_text::fingerprint`). A root that does not is counted
//! (`text_restore_mismatches`) and laid out again at the next pass.
//!
//! **Which roots.** Only roots whose lines no whole-document walk reads the
//! glyphs of (see `lines_evictable`): text, `<br>` and inline elements
//! (links, `<b>`, spans), but no atomic inline, no element with horizontal
//! padding, border or margin (an edge box), no inline background or wavy
//! underline, no text moved off its line, no `text-overflow` cut, no
//! `line-clamp`, no positioned span measured and no out-of-flow box placed
//! on the lines. Those walks (scrollable overflow, layer bounds, ink past the
//! lines, hit-test extents) then read only the summary, and an outline round
//! an element of an evicted root is measured from it.
//!
//! [`InlineLayout`]: crate::node::InlineLayout
//! [`RinchDocument::settle_text_residency`]: crate::dom_impl::RinchDocument::settle_text_residency
//! [`LinesSummary`]: crate::shaped_text::LinesSummary

use crate::dom_impl::RinchDocument;
use crate::ifc::AlignWidth;
use crate::node::{InlineLayout, NodeTree, RawNodeId};
use crate::perf::Counter;
use crate::shaped_text::{Evicted, LinesSummary, fingerprint};
use peniko::Brush;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

type Rect = peniko::kurbo::Rect;

/// How many painted frames that would have drawn a root (see the
/// [module documentation](self)) go by with nothing reading it before its
/// lines are evicted. More than one, so a root out of view for a frame or
/// two (scrolled back and forth) is not shaped again for it.
pub const EVICT_AFTER: usize = 3;

/// How many painted frames [`TextResidency`] remembers the damage of. A root
/// counts only remembered frames, so a root drawn somewhere no later damage
/// holds whole is kept, however many frames go by: never evicted wrongly.
/// Passes run after every paint; a few more than [`EVICT_AFTER`] is plenty.
const FRAMES_KEPT: usize = 16;

/// What reading an IFC root's glyphs leaves on it: when it was last read,
/// and where paint last drew it (`ShapedText::seen`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Seen {
    /// The painted frame (a [`TextResidency::begin_frame`] count) in which
    /// something last read the glyphs, or, for a root shaped since, in which
    /// a pass first met it. `None` until then.
    at: Option<u64>,
    /// Where paint last drew the root.
    drawn: Drawn,
    /// The frame `drawn` was written in, so two draws in one frame combine.
    drawn_in: Option<u64>,
}

/// Where paint last drew an IFC root.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Drawn {
    /// Never: any painted frame would have drawn it, had it been in view.
    #[default]
    Never,
    /// Somewhere paint does not say: only a full frame surely would have
    /// drawn it again.
    Somewhere,
    /// Within this rect of the target, in the device pixels paint's damage
    /// is in: a partial frame whose damage holds all of it would have.
    At(Rect),
}

impl Drawn {
    /// Paint drew the root within `visible`, on the frame's target, in the
    /// device pixels of its damage; `None` where paint does not say.
    pub(crate) fn within(visible: Option<Rect>) -> Drawn {
        match visible {
            Some(r) if r.width() > 0.0 && r.height() > 0.0 => Drawn::At(r),
            _ => Drawn::Somewhere,
        }
    }

    /// Two draws of one root in one frame.
    pub(crate) fn and(self, other: Drawn) -> Drawn {
        match (self, other) {
            (Drawn::Never, d) | (d, Drawn::Never) => d,
            (Drawn::At(a), Drawn::At(b)) => Drawn::At(a.union(b)),
            _ => Drawn::Somewhere,
        }
    }

    /// Whether a frame that repainted `damage` (`None`: all of the target)
    /// would have drawn a root last drawn here, had it still been in view.
    fn redrawn_by(self, damage: Option<&[Rect]>) -> bool {
        let Some(damage) = damage else {
            return true;
        };
        match self {
            Drawn::Never => true,
            Drawn::Somewhere => false,
            Drawn::At(r) => damage
                .iter()
                .any(|d| d.x0 <= r.x0 && d.y0 <= r.y0 && d.x1 >= r.x1 && d.y1 >= r.y1),
        }
    }
}

/// The fonts an evicted root was shaped with, frozen, and a layout context
/// to shape it again in: one per font generation, shared by every root
/// evicted in it.
pub(crate) struct RestoreContext {
    cx: Mutex<(parley::FontContext, parley::LayoutContext<Brush>)>,
}

/// Painted frames, oldest first: `(frame, damage)`, the damage `None` for a
/// frame that repainted everything.
type FrameLog = VecDeque<(u64, Option<Box<[Rect]>>)>;

/// The residency state a [`NodeTree`] keeps (`NodeTree::text_residency`).
#[derive(Default)]
pub struct TextResidency {
    /// The frozen fonts of the current font generation, once a root was
    /// evicted in it: `(font_generation, context)`.
    snapshot: Option<(u64, Arc<RestoreContext>)>,
    /// How many frames paint has started ([`TextResidency::begin_frame`]).
    frame: Cell<u64>,
    /// The last [`FRAMES_KEPT`] painted frames, oldest first: `(frame,
    /// damage)`, the damage `None` for a frame that repainted everything.
    frames: RefCell<FrameLog>,
    /// The frame the last pass ran after: no frame painted since, nothing
    /// to do.
    swept: Option<u64>,
    /// Roots [`ensure_shaped`] put back since the last pass.
    restored: RefCell<Vec<RawNodeId>>,
    /// Roots whose restored lines were not the dropped ones.
    mismatched: RefCell<Vec<RawNodeId>>,
    /// Evict every evictable root at every pass, read or not: every read of
    /// glyphs then has to go through [`ensure_shaped`], so a test suite run
    /// this way finds a reader that does not. `RINCH_TEXT_EVICT_CHECK=1` in
    /// debug builds, or [`TextResidency::set_evict_everything`].
    evict_everything: Option<bool>,
}

impl TextResidency {
    /// Note that fonts were registered on the document's `FontContext`: the
    /// next eviction freezes the new fonts.
    pub(crate) fn note_fonts_changed(&mut self) {
        self.snapshot = None;
    }

    /// Paint starts a frame that repaints `damage` (`None`: all of the
    /// target). `paint::paint_document` calls it.
    pub(crate) fn begin_frame(&self, damage: Option<&[Rect]>) {
        let frame = self.frame.get() + 1;
        self.frame.set(frame);
        let mut frames = self.frames.borrow_mut();
        if frames.len() == FRAMES_KEPT {
            frames.pop_front();
        }
        frames.push_back((frame, damage.map(Box::from)));
    }

    /// Stamp a read of the glyphs whose stamp is `seen`; paint's read also
    /// says where it drew them (`drawn`).
    fn note_read(&self, seen: &Cell<Seen>, drawn: Option<Drawn>) {
        let frame = self.frame.get();
        let mut s = seen.get();
        s.at = Some(frame);
        if let Some(d) = drawn {
            s.drawn = if s.drawn_in == Some(frame) {
                s.drawn.and(d)
            } else {
                d
            };
            s.drawn_in = Some(frame);
        }
        seen.set(s);
    }

    /// Stamp lines just shaped by layout, after the last painted frame:
    /// read now, never drawn.
    pub(crate) fn note_shaped(&self, seen: &Cell<Seen>) {
        seen.set(Seen::default());
        self.note_read(seen, None);
    }

    /// Whether a root last read as `seen` has gone unread for long enough
    /// to be evicted: [`EVICT_AFTER`] remembered frames that would have
    /// drawn it, or, for a root paint has not drawn since it was shaped,
    /// one. Those frames are the grace for text paint did draw, which can
    /// come back within a frame or two; text paint has never drawn has no
    /// such claim, and a frame that would have drawn it and did not says it
    /// is out of view. So a page painted once and then still drops its
    /// off-screen text after that one frame, not after frames that may
    /// never come.
    fn unread_long_enough(&self, seen: Seen) -> bool {
        let after = match seen.drawn {
            Drawn::Never => 1,
            _ => EVICT_AFTER,
        };
        self.unread_frames(seen) >= after
    }

    /// How many remembered frames since the root's last read would have
    /// drawn it, had it been in view.
    fn unread_frames(&self, seen: Seen) -> usize {
        let Some(at) = seen.at else {
            return 0;
        };
        self.frames
            .borrow()
            .iter()
            .filter(|(frame, damage)| *frame > at && seen.drawn.redrawn_by(damage.as_deref()))
            .count()
    }

    /// Test support: evict every evictable root at each pass, whether or
    /// not it was read (see the field's documentation).
    #[doc(hidden)]
    pub fn set_evict_everything(&mut self, on: bool) {
        self.evict_everything = Some(on);
        self.swept = None;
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
/// when they are here. It stamps the root as read, which keeps it resident
/// for the next few frames. Answers whether the glyphs are here (`false`:
/// `root` has no lines).
pub fn ensure_shaped(tree: &NodeTree, root: RawNodeId) -> bool {
    read(tree, root, None)
}

/// [`ensure_shaped`] for paint, which draws IFC root `root` now: `drawn` is
/// where on the frame's target it can be seen ([`Drawn::within`]), or `None`
/// for a paint that is not on the frame (a drag ghost's scene). Paint calls
/// it only past its culls, so a root it culls is not read.
pub(crate) fn ensure_drawn(tree: &NodeTree, root: RawNodeId, drawn: Option<Drawn>) -> bool {
    read(tree, root, drawn)
}

/// Paint shows IFC root `root` again without reading its glyphs: a kept
/// raster it was drawn into is drawn again, with the root where `drawn` says
/// (as [`ensure_drawn`] was told when the raster was painted). Stamps the
/// read and shapes nothing: the raster holds the pixels.
#[cfg(feature = "filter-raster")]
pub(crate) fn note_drawn_again(tree: &NodeTree, root: RawNodeId, drawn: Option<Drawn>) {
    if let Some(inline) = tree.nodes.get(root).and_then(|n| n.text_layout.as_deref()) {
        tree.text_residency.note_read(inline.layout.seen(), drawn);
    }
}

fn read(tree: &NodeTree, root: RawNodeId, drawn: Option<Drawn>) -> bool {
    let Some(inline) = tree.nodes.get(root).and_then(|n| n.text_layout.as_deref()) else {
        return false;
    };
    tree.text_residency.note_read(inline.layout.seen(), drawn);
    if inline.layout.is_resident() {
        return true;
    }
    let Some(evicted) = inline.layout.evicted() else {
        return false;
    };
    let layout = shape_again(tree, root, inline, evicted);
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
/// it was shaped with. The searches its context makes for a
/// `font-size-adjust` are counted in this frame (#3835).
fn shape_again(
    tree: &NodeTree,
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
        &tree.nodes,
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
    tree.perf.count_size_adjust_searches(layout_cx);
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

/// Whether resident IFC root `root` (`inline`)'s lines may be evicted: not
/// about to be shaped again, not carrying a read-only text selection (whose
/// highlight's reach the damage walks measure from the glyphs), and
/// [`lines_evictable`]. That last answer is kept with the lines until the
/// next layout (`ShapedText::evictable_at`), so a root that can never be
/// evicted costs the pass a flag, a set lookup and a compare.
fn evictable(tree: &NodeTree, root: RawNodeId, inline: &InlineLayout) -> bool {
    !tree.nodes[root].carries_text_selection()
        && !tree.ifc.dirty_ifc_text_roots.contains(&root)
        && inline
            .layout
            .evictable_at(tree.invalidation.layout_epoch, || lines_evictable(inline))
}

/// Whether `inline`'s lines are read by no whole-document walk but through
/// their summary.
///
/// Inline elements (links, `<b>`, plain spans) do not stop it. The walks that
/// look at them read the line metrics, which the summary keeps: hit testing's
/// reach for their padding and border (`paint::text::inline_box_reach`), and
/// the ink of an outline round them, for which an evicted root answers a
/// rect holding every fragment, from the line metrics
/// (`paint::text::outlines::inline_outline_fragments`). What those walks find in the
/// glyphs is kept out:
///
/// - inline boxes: atomic inlines, the edge boxes an element's horizontal
///   padding, border or margin is laid out as, and the empty box an element
///   holding nothing is handed (`ifc::EMPTY_INLINE_BOX`);
/// - the fragments of an element's background or wavy underline;
/// - text drawn off its line (`vertical-align`, a relative element) and the
///   elements painted in their own entry (`relative_spans_resting`);
/// - a positioned span's fragments, an out-of-flow box's place on the lines,
///   a `text-overflow` cut and a `line-clamp`.
///
/// All of it is set when the root is shaped or by the layout pass that
/// follows (span fragments, out-of-flow marks, resting relative spans), and
/// every layout pass moves `Invalidation::layout_epoch`, which the kept answer is
/// keyed on.
fn lines_evictable(inline: &InlineLayout) -> bool {
    let Some(layout) = inline.layout.resident() else {
        return false;
    };
    layout.inline_boxes().len() == 0
        && inline.ellipsis.is_none()
        && inline.line_clamp.is_none()
        && inline.out_of_flow.is_empty()
        && inline.span_fragments.is_empty()
        && inline.background_spans.is_empty()
        && inline.decoration_spans.is_empty()
        && !inline.shifts_glyphs()
        && inline.relative_spans_resting.is_empty()
}

impl RinchDocument {
    /// Evict the shaped lines of the IFC roots nothing has read for
    /// [`EVICT_AFTER`] painted frames that would have drawn them, or one for
    /// a root paint never drew (see the
    /// [module documentation](crate::text_residency)). Run after each paint
    /// (and after layout, where it only settles what was restored); it does
    /// nothing more when no frame was painted since it last ran. One flat
    /// pass over the nodes, no walk of ancestors.
    pub fn settle_text_residency(&mut self) {
        if self.tree.invalidation.layout_dirty {
            return;
        }
        self.settle_restored();
        if self.tree.invalidation.layout_dirty {
            // A restore did not give the dropped lines: lay out first.
            return;
        }
        let tree = &mut self.tree;
        let everything = tree.text_residency.evicts_everything();
        let frame = tree.text_residency.frame.get();
        if !everything && tree.text_residency.swept == Some(frame) {
            return;
        }
        tree.text_residency.swept = Some(frame);
        let residency = &tree.text_residency;
        let mut evict = Vec::new();
        for (id, node) in tree.nodes.iter() {
            let Some(inline) = node.text_layout.as_deref() else {
                continue;
            };
            if !inline.layout.is_resident() {
                continue;
            }
            if !evictable(tree, id, inline) {
                continue;
            }
            let seen = inline.layout.seen();
            if seen.get().at.is_none() {
                // Shaped since the last pass (or evictable since this one):
                // its frames count from now.
                residency.note_read(seen, None);
                if !everything {
                    continue;
                }
            }
            if everything || residency.unread_long_enough(seen.get()) {
                evict.push(id);
            }
        }
        if evict.is_empty() {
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
                self.tree.invalidation.layout_dirty = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
        Rect::new(x0, y0, x1, y1)
    }

    /// A full frame redraws every root; a partial one only a root drawn
    /// wholly inside one of its rects, or never drawn.
    #[test]
    fn which_frames_would_have_redrawn_a_root() {
        let at = Drawn::At(r(10.0, 10.0, 50.0, 30.0));
        assert!(at.redrawn_by(None));
        assert!(at.redrawn_by(Some(&[r(0.0, 0.0, 100.0, 100.0)])));
        assert!(at.redrawn_by(Some(&[
            r(500.0, 0.0, 600.0, 10.0),
            r(10.0, 10.0, 50.0, 30.0)
        ])));
        assert!(!at.redrawn_by(Some(&[r(0.0, 0.0, 40.0, 100.0)])));
        assert!(!at.redrawn_by(Some(&[
            r(0.0, 0.0, 40.0, 100.0),
            r(40.0, 0.0, 100.0, 100.0)
        ])));
        assert!(Drawn::Never.redrawn_by(Some(&[r(0.0, 0.0, 1.0, 1.0)])));
        assert!(!Drawn::Somewhere.redrawn_by(Some(&[r(0.0, 0.0, 1e9, 1e9)])));
        assert!(Drawn::Somewhere.redrawn_by(None));
    }

    /// Frames count from the last read, only the ones that would have drawn
    /// the root, and only as many as are remembered.
    #[test]
    fn unread_frames_count_from_the_last_read() {
        let res = TextResidency::default();
        let seen = Cell::new(Seen::default());
        assert_eq!(res.unread_frames(seen.get()), 0, "never stamped");
        res.begin_frame(None);
        res.note_read(&seen, Some(Drawn::At(r(0.0, 0.0, 10.0, 10.0))));
        res.begin_frame(Some(&[r(0.0, 0.0, 5.0, 5.0)]));
        assert_eq!(res.unread_frames(seen.get()), 0, "damage short of the root");
        res.begin_frame(Some(&[r(0.0, 0.0, 20.0, 20.0)]));
        res.begin_frame(None);
        assert_eq!(res.unread_frames(seen.get()), 2);
        res.note_read(&seen, None);
        assert_eq!(res.unread_frames(seen.get()), 0, "a read starts again");
        for _ in 0..FRAMES_KEPT + 4 {
            res.begin_frame(None);
        }
        assert_eq!(res.unread_frames(seen.get()), FRAMES_KEPT);
    }

    /// Text paint never drew goes after one frame that would have drawn
    /// it; text paint drew after [`EVICT_AFTER`].
    #[test]
    fn text_paint_never_drew_goes_after_one_frame() {
        let res = TextResidency::default();
        res.begin_frame(None);
        let shaped = Cell::new(Seen::default());
        res.note_shaped(&shaped);
        let drawn = Cell::new(Seen::default());
        res.note_read(&drawn, Some(Drawn::At(r(0.0, 0.0, 10.0, 10.0))));
        assert!(!res.unread_long_enough(shaped.get()), "not a frame since");
        res.begin_frame(None);
        assert!(res.unread_long_enough(shaped.get()));
        for _ in 1..EVICT_AFTER {
            assert!(!res.unread_long_enough(drawn.get()));
            res.begin_frame(None);
        }
        assert!(res.unread_long_enough(drawn.get()));
    }

    /// Two draws in one frame combine; a draw in a later frame replaces.
    #[test]
    fn draws_in_one_frame_combine() {
        let res = TextResidency::default();
        let seen = Cell::new(Seen::default());
        res.begin_frame(None);
        res.note_read(&seen, Some(Drawn::At(r(0.0, 0.0, 10.0, 10.0))));
        res.note_read(&seen, Some(Drawn::At(r(20.0, 0.0, 30.0, 10.0))));
        assert_eq!(seen.get().drawn, Drawn::At(r(0.0, 0.0, 30.0, 10.0)));
        res.note_read(&seen, None);
        assert_eq!(seen.get().drawn, Drawn::At(r(0.0, 0.0, 30.0, 10.0)));
        res.begin_frame(None);
        res.note_read(&seen, Some(Drawn::Somewhere));
        assert_eq!(seen.get().drawn, Drawn::Somewhere);
    }
}
