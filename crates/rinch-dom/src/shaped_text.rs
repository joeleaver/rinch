//! The shaped lines an IFC root keeps ([`InlineLayout::layout`]), which can be
//! **evicted** once paint stops drawing the root and shaped again when
//! something reads them (`docs/internals/layout-and-style-invalidation.md`,
//! "Text out of view").
//!
//! A [`ShapedText`] is either *resident* — it holds the `parley::Layout` the
//! root was shaped into — or *evicted*: the layout was dropped and only a
//! [`LinesSummary`] is kept, the handful of numbers that whole-document walks
//! (scrollable overflow, layer bounds, baselines, `line-clamp`) read every
//! frame. Those numbers are answered by the inherent methods here
//! ([`ShapedText::width`], [`ShapedText::height`], [`ShapedText::len`],
//! [`ShapedText::line_metrics`], …), which shadow parley's methods of the same
//! name, so a reader of them never needs the glyphs.
//!
//! Anything that reads the glyphs (paint, hit testing, carets, selection,
//! the text queries) goes through `Deref` to the `parley::Layout`, and must
//! first restore an evicted layout with
//! [`crate::text_residency::ensure_shaped`]. A read through `Deref` of a
//! layout that was not restored is a bug: debug builds panic, release builds
//! see an empty layout and log the reader once.
//!
//! There is no `DerefMut`. Nothing edits shaped lines in place (an IFC root
//! whose text or style changes is shaped afresh into a new layout), and an
//! evicted layout cannot be restored from here — shaping it again needs the
//! tree — so a mutable borrow of one could only have handed out an empty
//! layout in its place: blank text, silently, in a release build. A writer
//! that ever needs one should take the tree and call `ensure_shaped` first.
//!
//! [`InlineLayout::layout`]: crate::node::InlineLayout::layout

use crate::text_residency::{RestoreContext, Seen};
use parley::layout::{Layout, LineMetrics};
use peniko::Brush;
use std::cell::{Cell, OnceCell};
use std::sync::Arc;

/// An IFC root's shaped lines: resident, or evicted with a summary kept.
/// See the [module documentation](self).
pub struct ShapedText {
    /// The shaped layout, absent while evicted. A `OnceCell` so that
    /// [`crate::text_residency::ensure_shaped`] can put it back from a
    /// shared borrow of the tree, which is all a query holds.
    shaped: OnceCell<Layout<Brush>>,
    /// What was kept when the layout was dropped; `None` for a layout never
    /// evicted. Stays after a restore until the next residency pass (which
    /// holds the tree mutably) clears it.
    evicted: Option<Box<Evicted>>,
    /// When something last read the glyphs, and where paint last drew
    /// them: what [`crate::text_residency`] decides eviction from. Kept
    /// across an eviction and a restore; a root shaped afresh starts anew.
    seen: Cell<Seen>,
    /// Whether no whole-document walk reads these lines' glyphs, as last
    /// answered, with the `Invalidation::layout_epoch` it was answered at
    /// ([`Self::evictable_at`]).
    evictable: Cell<Option<(u64, bool)>>,
}

/// What an evicted layout keeps.
pub(crate) struct Evicted {
    pub(crate) summary: LinesSummary,
    /// [`fingerprint`] of the dropped layout: the restored one must match it.
    pub(crate) fingerprint: u64,
    /// The font context the layout was shaped with, frozen, to shape it
    /// again from a shared borrow of the tree.
    pub(crate) restore: Arc<RestoreContext>,
}

/// The numbers whole-document walks read from an IFC root's lines, kept when
/// its glyphs are evicted.
#[derive(Clone, Debug, PartialEq)]
pub struct LinesSummary {
    /// `parley::Layout::width`.
    pub width: f32,
    /// `parley::Layout::full_width`.
    pub full_width: f32,
    /// `parley::Layout::height`.
    pub height: f32,
    /// Each line's metrics, in order (`parley::Line::metrics`).
    pub lines: Box<[LineMetrics]>,
    /// Whether any line ended in a soft wrap (`BreakReason::Regular` or
    /// `Emergency`), for `InlineLayout::fit_content_width`.
    pub wrapped: bool,
    /// `InlineLayout::measured_width` of the lines.
    pub measured_width: f32,
    /// `crate::node::unbroken_min_content` of the lines.
    pub unbroken_min_content: f32,
    /// The ascent and descent of the root span's first font
    /// (`parley::Layout::root_span_metrics`), for an outside list marker.
    pub root_span_metrics: Option<(f32, f32)>,
}

impl LinesSummary {
    /// The summary of `layout`; `measured_width` and `unbroken_min_content`
    /// are the caller's, which knows how they are measured.
    pub(crate) fn of(
        layout: &Layout<Brush>,
        measured_width: f32,
        unbroken_min_content: f32,
    ) -> Self {
        use parley::layout::BreakReason;
        Self {
            width: layout.width(),
            full_width: layout.full_width(),
            height: layout.height(),
            lines: layout.lines().map(|l| *l.metrics()).collect(),
            wrapped: layout.lines().any(|l| {
                matches!(
                    l.break_reason(),
                    BreakReason::Regular | BreakReason::Emergency
                )
            }),
            measured_width,
            unbroken_min_content,
            root_span_metrics: layout.root_span_metrics().map(|m| (m.ascent, m.descent)),
        }
    }
}

impl From<Layout<Brush>> for ShapedText {
    fn from(layout: Layout<Brush>) -> Self {
        Self {
            shaped: OnceCell::from(layout),
            evicted: None,
            seen: Cell::new(Seen::default()),
            evictable: Cell::new(None),
        }
    }
}

impl ShapedText {
    /// The shaped layout of a `ShapedText` never evicted, as built.
    pub(crate) fn into_resident(self) -> Layout<Brush> {
        self.shaped.into_inner().unwrap_or_default()
    }

    /// The first line's baseline from the layout's top, resident or not
    /// ([`crate::ifc::first_line_baseline`]; an evicted layout has no
    /// inline box, so no `EMPTY_IFC_BOX`).
    pub(crate) fn first_baseline(&self) -> Option<f32> {
        match self.summary() {
            Some(s) => s.lines.first().map(|m| m.baseline),
            None => crate::ifc::first_line_baseline(self.glyphs()),
        }
    }

    /// Whether the glyphs are here: never evicted, or restored since.
    pub fn is_resident(&self) -> bool {
        self.shaped.get().is_some()
    }

    /// The shaped layout, `None` while evicted.
    pub fn resident(&self) -> Option<&Layout<Brush>> {
        self.shaped.get()
    }

    /// The summary an evicted layout keeps, while it is evicted.
    fn summary(&self) -> Option<&LinesSummary> {
        match self.shaped.get() {
            Some(_) => None,
            None => self.evicted.as_deref().map(|e| &e.summary),
        }
    }

    pub(crate) fn evicted(&self) -> Option<&Evicted> {
        self.evicted.as_deref()
    }

    /// When the glyphs were last read and where paint last drew them
    /// (`text_residency`).
    pub(crate) fn seen(&self) -> &Cell<Seen> {
        &self.seen
    }

    /// `answer()` — whether no whole-document walk reads these lines'
    /// glyphs (`text_residency`) — answered once per layout epoch `epoch`:
    /// everything it depends on is set by the shaping and the layout pass
    /// after it, and the residency pass asks after every painted frame.
    pub(crate) fn evictable_at(&self, epoch: u64, answer: impl FnOnce() -> bool) -> bool {
        if let Some((at, kept)) = self.evictable.get()
            && at == epoch
        {
            return kept;
        }
        let now = answer();
        self.evictable.set(Some((epoch, now)));
        now
    }

    /// Drop the glyphs, keeping `evicted`. The caller has checked the
    /// layout may be evicted (`text_residency`).
    pub(crate) fn evict(&mut self, evicted: Evicted) -> Option<Layout<Brush>> {
        self.evicted = Some(Box::new(evicted));
        self.shaped.take()
    }

    /// Put back the glyphs `ensure_shaped` built. `false` when they were
    /// already here (another reader restored them first).
    pub(crate) fn restore(&self, layout: Layout<Brush>) -> bool {
        self.shaped.set(layout).is_ok()
    }

    /// Forget what eviction kept once the layout is resident again (from a
    /// pass that holds the tree mutably).
    pub(crate) fn settle(&mut self) {
        if self.is_resident() {
            self.evicted = None;
        }
    }

    /// `parley::Layout::width`, resident or not.
    pub fn width(&self) -> f32 {
        self.summary()
            .map_or_else(|| self.glyphs().width(), |s| s.width)
    }

    /// `parley::Layout::full_width`, resident or not.
    pub fn full_width(&self) -> f32 {
        self.summary()
            .map_or_else(|| self.glyphs().full_width(), |s| s.full_width)
    }

    /// `parley::Layout::height`, resident or not.
    pub fn height(&self) -> f32 {
        self.summary()
            .map_or_else(|| self.glyphs().height(), |s| s.height)
    }

    /// How many lines, resident or not (`parley::Layout::len`).
    pub fn len(&self) -> usize {
        self.summary()
            .map_or_else(|| self.glyphs().len(), |s| s.lines.len())
    }

    /// Whether there are no lines, resident or not.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Line `index`'s metrics, resident or not.
    pub fn line_metrics(&self, index: usize) -> Option<LineMetrics> {
        match self.summary() {
            Some(s) => s.lines.get(index).copied(),
            None => self.glyphs().get(index).map(|l| *l.metrics()),
        }
    }

    /// Every line's metrics, in order, resident or not.
    pub fn lines_metrics(&self) -> Vec<LineMetrics> {
        match self.summary() {
            Some(s) => s.lines.to_vec(),
            None => self.glyphs().lines().map(|l| *l.metrics()).collect(),
        }
    }

    /// Where the leftmost line starts from the layout's origin (the least
    /// line offset; `INFINITY` with no line), resident or not: an rtl line
    /// wider than the box is aligned to its right edge and overflows to the
    /// left (parley's alignment), which an rtl scroll container can scroll
    /// to (#2546).
    pub fn lines_left(&self) -> f64 {
        match self.summary() {
            Some(s) => s
                .lines
                .iter()
                .map(|m| m.offset as f64)
                .fold(f64::INFINITY, f64::min),
            None => self
                .glyphs()
                .lines()
                .map(|line| line.metrics().offset as f64)
                .fold(f64::INFINITY, f64::min),
        }
    }

    /// How many inline boxes the lines hold, resident or not: an evicted
    /// layout holds none (`text_residency` never evicts one that does).
    pub fn inline_box_count(&self) -> usize {
        match self.summary() {
            Some(_) => 0,
            None => self.glyphs().inline_boxes().len(),
        }
    }

    /// The ascent and descent of the root span's first font, resident or
    /// not (`parley::Layout::root_span_metrics`).
    pub fn root_span_metrics(&self) -> Option<(f32, f32)> {
        match self.summary() {
            Some(s) => s.root_span_metrics,
            None => self
                .glyphs()
                .root_span_metrics()
                .map(|m| (m.ascent, m.descent)),
        }
    }

    /// The summary while evicted, for `InlineLayout`'s own measures.
    pub(crate) fn kept_summary(&self) -> Option<&LinesSummary> {
        self.summary()
    }

    /// The glyphs. Reading them while evicted is a bug (see the module
    /// documentation): debug builds panic, release builds read an empty
    /// layout and log the first such reader. The panic and the log name the
    /// reader (`track_caller`).
    #[track_caller]
    fn glyphs(&self) -> &Layout<Brush> {
        match self.shaped.get() {
            Some(layout) => layout,
            None => {
                let at = std::panic::Location::caller();
                debug_assert!(
                    false,
                    "an evicted IFC layout was read without `ensure_shaped` at {at}"
                );
                static LOGGED: std::sync::Once = std::sync::Once::new();
                LOGGED.call_once(|| {
                    tracing::error!(
                        "an evicted IFC layout was read without `ensure_shaped` at {at}: \
                         its text is drawn blank"
                    );
                });
                empty_layout()
            }
        }
    }
}

impl std::ops::Deref for ShapedText {
    type Target = Layout<Brush>;

    #[track_caller]
    fn deref(&self) -> &Layout<Brush> {
        self.glyphs()
    }
}

/// An empty layout, for a release build's read of an evicted one.
fn empty_layout() -> &'static Layout<Brush> {
    thread_local! {
        static EMPTY: &'static Layout<Brush> = Box::leak(Box::new(Layout::new()));
    }
    EMPTY.with(|e| *e)
}

/// A hash of what `layout` draws and where: every line's text range and
/// every glyph's id and position (the lines' metrics are compared whole, in
/// [`LinesSummary`]). Two layouts with the same fingerprint and summary draw
/// the same glyphs in the same places.
pub(crate) fn fingerprint(layout: &Layout<Brush>) -> u64 {
    use parley::layout::PositionedLayoutItem;
    use std::hash::{Hash, Hasher};
    // Fx, not SipHash: it is taken for every root evicted, which in a frame that
    // reshapes a whole page is every root out of view, and the input is ours.
    let mut h = rustc_hash::FxHasher::default();
    layout.len().hash(&mut h);
    layout.width().to_bits().hash(&mut h);
    layout.height().to_bits().hash(&mut h);
    for line in layout.lines() {
        line.text_range().hash(&mut h);
        for item in line.items() {
            match item {
                PositionedLayoutItem::GlyphRun(run) => {
                    run.offset().to_bits().hash(&mut h);
                    run.baseline().to_bits().hash(&mut h);
                    run.run().font_size().to_bits().hash(&mut h);
                    for g in run.glyphs() {
                        g.id.hash(&mut h);
                        g.x.to_bits().hash(&mut h);
                        g.y.to_bits().hash(&mut h);
                        g.advance.to_bits().hash(&mut h);
                    }
                }
                PositionedLayoutItem::InlineBox(b) => {
                    b.id.hash(&mut h);
                    b.x.to_bits().hash(&mut h);
                    b.y.to_bits().hash(&mut h);
                }
            }
        }
    }
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The answer is asked once per layout epoch, and again once it moves.
    #[test]
    fn evictable_is_answered_once_per_layout_epoch() {
        let text = ShapedText::from(Layout::<Brush>::new());
        let asked = Cell::new(0);
        let ask = |v: bool| {
            asked.set(asked.get() + 1);
            v
        };
        assert!(text.evictable_at(1, || ask(true)));
        assert!(text.evictable_at(1, || ask(false)), "kept for epoch 1");
        assert_eq!(asked.get(), 1);
        assert!(!text.evictable_at(2, || ask(false)), "asked again");
        assert!(!text.evictable_at(2, || ask(true)));
        assert_eq!(asked.get(), 2);
    }
}
