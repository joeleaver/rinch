//! Paint's read of an IFC root's glyphs, with where it draws them, for
//! [`crate::text_residency`]: paint is what decides which text is seen.
//!
//! Paint does not always walk to the text it shows, and does not always draw
//! what it walks to on the frame:
//!
//! - **A kept raster.** A `filter` box's raster is drawn again from the cache
//!   without walking the box's subtree (`paint::filter`). While the raster
//!   is painted, every root read into it is recorded ([`Recording`]); the
//!   cache keeps the list with the raster, and a frame that draws the kept
//!   raster stamps each root again, where it was drawn ([`drawn_again`]).
//! - **A grown cull.** A filter raster is painted with the window and the
//!   clips grown by how far the filter spreads ink, and a backdrop with no
//!   clip cull at all; text drawn into them is seen only where the frame's
//!   own window and clips let it be ([`FrameCut`]).
//! - **A drag ghost** (`paint_subtree`) draws a subtree into a scene of its
//!   own, at its own origin. Its read keeps the text, but says nothing about
//!   where on the frame the text is.
//!
//! Other reuse needs nothing here. A partial frame repaints its damage and
//! keeps the rest of the last frame's pixels, which residency's frame log
//! already accounts for; GPU split layers skip rendering over a kept region
//! only after paint has walked it; a kept backdrop is drawn over text that
//! the frame paints itself, beneath it; and the software painter's caches
//! (glyph masks, background tiles, SVG and image rasters, text shadows) sit
//! below the walk, which still reads every root it draws.

use std::cell::{Cell, RefCell};

use crate::node::{Node, NodeTree, RawNodeId};
use crate::text_residency::Drawn;
use peniko::kurbo::{Affine, Rect};

/// An IFC root read into a raster, and where on the frame it was drawn
/// (`None`: a read that is not on the frame, a drag ghost's).
pub(crate) type DrawnText = (RawNodeId, Option<Drawn>);

thread_local! {
    /// The part of the frame's target what is being drawn now can be seen
    /// in, when paint is inside a raster whose culls are not the frame's
    /// ([`FrameCut`]); `None` outside one.
    static FRAME_CUT: Cell<Option<Rect>> = const { Cell::new(None) };
    /// The rasters being painted that will be kept, innermost last: what
    /// each read ([`Recording`]).
    static RECORDING: RefCell<Vec<Vec<DrawnText>>> = const { RefCell::new(Vec::new()) };
}

/// IFC root `node` (`node_id`), whose box grown by its ink is `ink` device px
/// before `transform`, is about to have its glyphs drawn, past every cull
/// paint asks: shape them again if they were evicted, and tell residency
/// where on the target the root can be seen. `ink` is the rect paint's own
/// prune tests (`paint::ink_rect`); through the transform, cut to the window
/// and to the clips open now ([`cut_now`]), it is in the device pixels of a
/// partial frame's damage. Paint's prune lets a root through when that rect
/// meets the damage, the window's cull and the clip cull, each of which holds
/// the cut rect; so a later partial frame whose damage holds all of the rect
/// and that does not reach the root means the root has left the view (or
/// moved, and then its new place is damaged too). A box that is not an IFC
/// root is not read.
pub(super) fn ensure_drawn(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    ink: Rect,
    scale: f64,
    transform: Affine,
) {
    if node.text_layout.is_none() {
        return;
    }
    let drawn = (!super::SNAPSHOT_PAINT.get()).then(|| {
        let mut visible = if transform == Affine::IDENTITY {
            ink
        } else {
            transform.transform_rect_bbox(ink)
        };
        if let Some(cut) = cut_now(scale) {
            visible = visible.intersect(cut);
        }
        Drawn::within(Some(visible))
    });
    read(tree, node_id, drawn);
}

/// Paint draws IFC root `node_id`'s glyphs somewhere it does not measure
/// here (a degenerate box's overflowing text, a layered span's line, a
/// `background-clip: text` mask): shape them again if they were evicted,
/// and keep the root until a full frame goes by without drawing it.
pub(super) fn ensure_drawn_somewhere(tree: &NodeTree, node_id: RawNodeId) {
    let drawn = (!super::SNAPSHOT_PAINT.get()).then_some(Drawn::Somewhere);
    read(tree, node_id, drawn);
}

/// A kept raster is drawn again: every root read into it is shown again,
/// where it was drawn then (the cache's key holds the geometry it was drawn
/// under). Recorded into the rasters being painted around this one, too.
#[cfg(feature = "filter-raster")]
pub(super) fn drawn_again(tree: &NodeTree, texts: &[DrawnText]) {
    for &(root, drawn) in texts {
        record(root, drawn);
        crate::text_residency::note_drawn_again(tree, root, drawn);
    }
}

fn read(tree: &NodeTree, node_id: RawNodeId, drawn: Option<Drawn>) {
    record(node_id, drawn);
    crate::text_residency::ensure_drawn(tree, node_id, drawn);
}

/// Note a read in every raster being recorded: an inner raster's text is
/// drawn into the outer one too.
fn record(root: RawNodeId, drawn: Option<Drawn>) {
    RECORDING.with(|r| {
        for list in r.borrow_mut().iter_mut() {
            list.push((root, drawn));
        }
    });
}

/// Where on the frame's target what is drawn now can be seen: the window
/// and the clip open now (not the culls, which the ink margin grows), and,
/// inside a raster painted with culls of its own, the frame's [`FrameCut`].
/// `None` when nothing bounds it.
pub(super) fn cut_now(scale: f64) -> Option<Rect> {
    let mut cut = FRAME_CUT.get();
    let mut meet = |r: Rect| cut = Some(cut.map_or(r, |c| c.intersect(r)));
    if let Some(vp) = super::VIEWPORT.with(Cell::get) {
        meet(vp.target);
    }
    if let Some(clip) = super::open_clip_cull() {
        let m = super::INK_MARGIN_CSS_PX * scale;
        meet(clip.inflate(-m, -m));
    }
    cut
}

/// While alive, text drawn is seen at most within `cut`, a rect of the
/// frame's target: set around a raster whose culls are not the frame's (a
/// filter's grown ones, a backdrop's), to [`cut_now`] taken before they
/// change. Restored on drop.
pub(super) struct FrameCut(Option<Rect>);

impl FrameCut {
    pub(super) fn enter(cut: Option<Rect>) -> Self {
        Self(FRAME_CUT.replace(cut))
    }
}

impl Drop for FrameCut {
    fn drop(&mut self) {
        FRAME_CUT.set(self.0);
    }
}

/// The IFC roots read while it is alive, for a raster that will be kept:
/// [`Recording::finish`] answers them, each once, with its draws combined.
#[cfg(feature = "filter-raster")]
pub(super) struct Recording {
    depth: usize,
    finished: bool,
}

#[cfg(feature = "filter-raster")]
impl Recording {
    pub(super) fn start() -> Self {
        let depth = RECORDING.with(|r| {
            let mut r = r.borrow_mut();
            r.push(Vec::new());
            r.len()
        });
        Self {
            depth,
            finished: false,
        }
    }

    pub(super) fn finish(mut self) -> Box<[DrawnText]> {
        self.finished = true;
        let mut list = RECORDING.with(|r| {
            let mut r = r.borrow_mut();
            debug_assert_eq!(r.len(), self.depth, "recordings end in order");
            r.pop().unwrap_or_default()
        });
        list.sort_by_key(|&(root, _)| root);
        let mut out: Vec<DrawnText> = Vec::with_capacity(list.len());
        for (root, drawn) in list {
            match out.last_mut() {
                Some((last, d)) if *last == root => {
                    *d = match (*d, drawn) {
                        (Some(a), Some(b)) => Some(a.and(b)),
                        (a, b) => a.or(b),
                    };
                }
                _ => out.push((root, drawn)),
            }
        }
        out.into_boxed_slice()
    }
}

#[cfg(feature = "filter-raster")]
impl Drop for Recording {
    fn drop(&mut self) {
        if !self.finished {
            RECORDING.with(|r| r.borrow_mut().truncate(self.depth - 1));
        }
    }
}
