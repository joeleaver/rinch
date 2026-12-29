//! The text-only layout pass: lines rebuilt where no box needs laying out.

use crate::RinchDocument;
use crate::perf::Counter;

impl RinchDocument {
    /// Rebuild the dirty IFC roots' lines at the sizes their boxes have,
    /// when no box needs laying out: a text-affecting restyle, a relative
    /// inline's inset change (#2412), or a text write whose box measures as
    /// before (`text_cut`, #3313). Returns whether a compute is owed after
    /// all (a box shrunk to fit from a static position the rebuild moved).
    pub(super) fn resolve_text_only(&mut self, text_cut: bool) -> bool {
        self.tree.hit_cache.invalidate();
        self.tree.invalidation.layout_epoch = self.tree.invalidation.layout_epoch.wrapping_add(1);
        self.tree.perf.bump(Counter::LayoutSkippedTextOnly);
        let t = web_time::Instant::now();
        let mut temp_layout_cx = std::mem::take(&mut self.layout_cx);
        self.build_ifc_layouts(&mut temp_layout_cx);
        self.layout_cx = temp_layout_cx;
        self.tree.perf.add_elapsed(Counter::TimeBuildIfcNs, t);
        self.tree.ifc.dirty_ifc_text_roots.clear();
        // New lines reaching further past a box's edge, or less far, change
        // its scroll range as a compute's do: a text write cut off here
        // (#3313), or a `text-align` that moved them.
        if text_cut {
            self.refresh_textarea_extents();
        }
        // A cell whose text was restyled lost its `vertical-align` padding.
        self.align_table_cells();
        // The rebuild may have moved an
        // atomic inline along its line (`text-align`), and no
        // read-back runs on this path. It moves an inline span the
        // same way, and a box whose containing block that span is
        // (#631) with it; nothing but a second look says so.
        if self.tree.out_of_flow.abs_inline_cb_seen {
            self.measure_inline_containing_blocks();
            self.tree.out_of_flow.abs_late_moves = true;
        }
        crate::out_of_flow::replace_all(&mut self.tree);
        // Last, over the boxes where they are painted (#3935). A scroller it
        // moves places the boxes that do not ride it itself.
        self.clamp_scroll_offsets(false);
        // The rebuild may also have moved the static position of a
        // box that is shrunk to fit from it (`text-align` moves its
        // line, or an atomic inline it sits in): its width is owed a
        // compute after all (#1404).
        self.resolve_static_shrink_to_fit()
    }
}
