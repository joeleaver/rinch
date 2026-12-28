//! The memo of each scroll container's measured content ([`KeptExtents`]):
//! its whole extents, for every reader of its range, and the unrounded
//! in-flow measure they are made from.

use super::extents::Reach;
use crate::NodeTree;
use crate::node::RawNodeId;

/// What was last measured of each scroll container, kept while it holds.
///
/// **Its extents** ([`content_extents`](super::content_extents), and
/// [`scroll_extents`](super::scroll_extents) of an `overflow: hidden` one):
/// what paint, the wheel, a bar's drag and every write of a scroll offset
/// ask for, so a write costs no pass over the content (#3934). They are
/// answered and stored only while the document owes no layout
/// (`NodeTree::layout_is_current`), and hold while none of these has moved:
///
/// - `HitCache::shape_generation`, which every mutation, restyle and layout
///   moves, and a scroll of a box that clips does not: no measure reads such
///   a box's own offset (`OverflowAbsolutes` has the reason);
/// - `Invalidation::layout_epoch`, which clears the whole memo;
/// - `NodeTree::region_generation`, for extents that read a transform: a
///   tick writes a transform's value and moves nothing else;
/// - `DeepOverflow::changes`, for a box that scrolls: the walk of what is
///   below the children, which every read has checked, so that it is brought
///   up to date by the same pushes as when every read measured. An
///   `overflow: hidden` box's extents use no such walk, so its reads check
///   nothing.
///
/// Not kept for a `<textarea>`, whose extent is its text: a typed edit
/// writes that with no mutation the first key counts. It has no rows to
/// measure, and its shaped text is kept already (`form_control`).
///
/// Two callers drop them by hand ([`Self::forget_extents`]):
///
/// - `resolve_layout`, whose clamp measures before the pass has placed its
///   last box;
/// - a transition or animation tick ([`Self::note_tick`]) that takes a
///   transform to or from the identity, which no measure notes as one it
///   read.
///
/// **The in-flow reach, unrounded** (#2116,
/// [`scroller_extents`](super::extents::scroller_extents)), keyed on
/// `Invalidation::layout_epoch` alone: the in-flow margin boxes are the
/// layout's rects and the styles that layout read (no scroll, no transform,
/// nothing a paint-only restyle changes), and every layout pass moves it.
/// `shape_generation` moves on every paint-dirty push too, and a hover frame
/// would walk every row unrounded (+3.8% on `shell::hover_frame`).
#[derive(Debug, Default)]
pub(crate) struct KeptExtents {
    state: std::cell::RefCell<KeptState>,
    /// The children of the containers measured, over every measure made
    /// (`testing::scroll_extent_children_measured`).
    children_measured: std::cell::Cell<u64>,
}

#[derive(Debug, Default)]
struct KeptState {
    /// The `layout_epoch` the entries were measured in.
    epoch: Option<u64>,
    /// One per container, in the order first asked.
    entries: Vec<Entry>,
}

#[derive(Debug)]
struct Entry {
    id: RawNodeId,
    flow: Option<Reach>,
    extents: Option<Kept>,
}

#[derive(Debug, Clone, Copy)]
struct Kept {
    /// The `shape_generation` they were measured at.
    shape: u64,
    /// The `region_generation`, where a transform may be part of them.
    transforms: Option<u64>,
    /// The `DeepOverflow::changes` they were measured at, for a box that
    /// scrolls.
    deep: Option<u64>,
    extents: (f64, f64),
}

/// A container's extents as just measured.
pub(super) struct Extents {
    pub(super) size: (f64, f64),
    /// Whether a transform other than the identity may be part of it.
    pub(super) transforms: bool,
}

impl KeptState {
    /// `id`'s entry, once those of another layout are gone.
    fn entry(&mut self, tree: &NodeTree, id: RawNodeId) -> Option<&mut Entry> {
        let epoch = tree.invalidation.layout_epoch;
        if self.epoch != Some(epoch) {
            self.epoch = Some(epoch);
            self.entries.clear();
        }
        self.entries.iter_mut().find(|e| e.id == id)
    }

    /// [`Self::entry`], made if there is none.
    fn entry_or_new(&mut self, tree: &NodeTree, id: RawNodeId) -> &mut Entry {
        if self.entry(tree, id).is_none() {
            self.entries.push(Entry {
                id,
                flow: None,
                extents: None,
            });
            return self.entries.last_mut().expect("just pushed");
        }
        self.entry(tree, id).expect("just found")
    }
}

impl KeptExtents {
    /// Scroll container `id`'s extents: the kept ones if they still hold,
    /// else `measure`'s.
    pub(super) fn extents(
        &self,
        tree: &NodeTree,
        id: RawNodeId,
        measure: impl FnOnce() -> Extents,
    ) -> (f64, f64) {
        // With a layout owed, a style may already be the next layout's while
        // the boxes are the last one's: measured as it stands, each time.
        if !tree.layout_is_current() || tree.get(id).is_some_and(|n| n.tag() == Some("textarea")) {
            return measure().size;
        }
        let shape = tree.hit_cache.shape_generation();
        let transforms = tree.region_generation;
        let changes = tree
            .get(id)
            .is_some_and(|n| n.scrolls_x() || n.scrolls_y())
            .then(|| tree.out_of_flow.deep_overflow.changes(tree));
        if let Some(entry) = self.state.borrow_mut().entry(tree, id)
            && let Some(kept) = entry.extents
            && kept.shape == shape
            && kept.deep == changes
            && kept.transforms.is_none_or(|at| at == transforms)
        {
            return kept.extents;
        }
        let measured = measure();
        self.state.borrow_mut().entry_or_new(tree, id).extents = Some(Kept {
            shape,
            transforms: measured.transforms.then_some(transforms),
            deep: changes,
            extents: measured.size,
        });
        measured.size
    }

    /// Scroll container `id`'s in-flow reach, unrounded: the kept one if no
    /// layout has run since, else `measure`'s.
    pub(super) fn flow(
        &self,
        tree: &NodeTree,
        id: RawNodeId,
        measure: impl FnOnce() -> Reach,
    ) -> Reach {
        if let Some(entry) = self.state.borrow_mut().entry(tree, id)
            && let Some(flow) = entry.flow
        {
            return flow;
        }
        let flow = measure();
        self.state.borrow_mut().entry_or_new(tree, id).flow = Some(flow);
        flow
    }

    /// Drop every container's extents: something they read has changed that
    /// no key above says.
    pub(crate) fn forget_extents(&self) {
        for entry in &mut self.state.borrow_mut().entries {
            entry.extents = None;
        }
    }

    /// A tick has written a box's `style`, whose transform was the identity
    /// before or was not (`was_identity`): drop the extents if that changed,
    /// which they cannot tell.
    pub(crate) fn note_tick(
        &self,
        style: &crate::computed_style::ComputedStyle,
        was_identity: bool,
    ) {
        if style.transform.is_identity != was_identity {
            self.forget_extents();
        }
    }

    /// Note a walk over `n` children of a container.
    #[inline]
    pub(super) fn note_children_measured(&self, n: usize) {
        self.children_measured
            .set(self.children_measured.get() + n as u64);
    }

    /// See `testing::scroll_extent_children_measured`.
    pub(crate) fn children_measured(&self) -> u64 {
        self.children_measured.get()
    }
}
