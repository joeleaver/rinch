//! The last step of a node's Taffy sync: its Taffy style, written only when
//! it changed, and the measure contexts no Taffy style carries.

use crate::RinchDocument;
use crate::node::RawNodeId;

use super::TaffySyncPass;

impl RinchDocument {
    /// Write `node_id`'s Taffy style from its assigned computed style, when it
    /// changed, and re-sync the measure contexts no Taffy style carries.
    #[inline(always)] // One call site: see the `taffy_sync` module doc.
    pub(super) fn write_taffy_style(
        &mut self,
        node_id: RawNodeId,
        taffy_id: taffy::NodeId,
        pass: &mut TaffySyncPass,
    ) {
        // Convert to Taffy style (from current computed_style which may have transition values)
        let mut taffy_style = self.taffy_style_from_computed(node_id);

        // HTML element must fill the viewport and clip horizontal overflow
        // (mirrors browser behavior where the viewport constrains content width).
        if node_id == self.tree.html_id {
            if taffy_style.size.width == taffy::Dimension::auto() {
                taffy_style.size.width = taffy::Dimension::percent(1.0);
            }
            if taffy_style.size.height == taffy::Dimension::auto() {
                taffy_style.size.height = taffy::Dimension::percent(1.0);
            }
            if taffy_style.overflow.x == taffy::Overflow::Visible {
                taffy_style.overflow.x = taffy::Overflow::Clip;
            }
        }

        // Body node needs flex_grow: 1 and height: auto to fill the viewport
        if node_id == self.tree.body_id {
            crate::node::body_taffy_overrides(&mut taffy_style);
        }

        // An out-of-flow box whose containing block is not the Taffy parent
        // — `position: fixed` (the viewport), a `position: absolute` with
        // no positioned ancestor (the initial containing block, #204) or
        // one whose positioned ancestor is further up (#386, from that
        // ancestor's last laid-out size) — is sized here, before layout,
        // so its own children lay out inside the right box.
        crate::out_of_flow::bake_at_style_site(&mut self.tree, node_id, &mut taffy_style);

        // Collapsed block (virtualized contenteditable): override height
        // to the estimated value so Taffy doesn't need a measure callback.
        if let Some(est_h) = self.tree.nodes[node_id].estimated_height {
            taffy_style.size.height = taffy::Dimension::length(est_h);
        }

        // A spliced `display: contents` wrapper's Taffy style is not built
        // from its computed values: `sync_display_contents` owns it and
        // writes `Display::None`, while `to_taffy_style` maps `contents` to
        // `Display::Flex`. Comparing those two made every restyle of every
        // wrapper — `rsx!` emits one per reactive text and per
        // if/for/match/component site, and a hover invalidates a whole
        // subtree — look like a display change, set `ifc_dirty`, and
        // re-run the whole-document structural pass. Compare like with
        // like. A real crossing into or out of `contents` is caught by the
        // computed-display check above, not by this comparison.
        if self.tree.nodes[node_id].taffy_style_owned_by_contents_splice() {
            taffy_style = crate::node::display_contents_taffy_style();
        }

        // Only call set_style if the Taffy style actually changed.
        // This avoids marking the Taffy tree dirty for paint-only changes
        // (e.g. background-color on hover) which don't affect layout.
        //
        // A `Calc` layout value is stored resolved (`resolve_layout_calcs`)
        // but rebuilt here as its length part, so it is compared resolved
        // the same way (#767; see `taffy_style_for_compare`).
        let compared = self.taffy_style_for_compare(node_id, taffy_id, &taffy_style);
        if let Ok(old_taffy_style) = self.tree.taffy.style(taffy_id) {
            if old_taffy_style != compared.as_ref().unwrap_or(&taffy_style) {
                // Only set ifc_dirty when display or position changes —
                // that's what affects IFC structure. Display covers
                // inline/block mixing, display:contents and display:none;
                // position covers in-flow ↔ out-of-flow flips (Taffy's
                // `position` is Absolute exactly for CSS absolute/fixed),
                // which change whether a sibling run needs an anonymous
                // box and whether this node's parent needs a measure leaf
                // (#466) — a runtime `static → absolute` toggle would
                // otherwise never re-run IFC setup and the leaf decision
                // would go stale. Other layout changes (width, padding,
                // margin) don't need IFC rebuild.
                if old_taffy_style.display != taffy_style.display
                    || old_taffy_style.position != taffy_style.position
                {
                    self.tree
                        .seed_ifc(node_id, crate::ifc_scope::IfcSeed::Subtree);
                }
                let _ = self.tree.taffy.set_style(taffy_id, taffy_style);
                self.tree.invalidation.layout_dirty = true;
                // A Taffy style change reaches this node's own box through
                // the compute — unless an atomic inline sits between it and
                // the compute root, which is every node inside one (#661).
                self.mark_atomic_inline_dirty(node_id);
                pass.taffy_style_changed_count += 1;
            }
        } else {
            let _ = self.tree.taffy.set_style(taffy_id, taffy_style);
            self.tree.invalidation.layout_dirty = true;
            self.tree
                .seed_ifc(node_id, crate::ifc_scope::IfcSeed::Subtree);
            pass.taffy_style_changed_count += 1;
        }

        // A text-entry control's content height is its line height times
        // its rows (#297), and the line height is no Taffy property — so the
        // measure context is re-synced from the new computed style here,
        // and a change is a layout change of its own.
        if crate::form_control::sync_form_control_measure(
            &mut self.tree,
            &mut self.font_cx,
            &mut self.layout_cx,
            node_id,
        ) {
            self.tree.invalidation.layout_dirty = true;
            self.mark_atomic_inline_dirty(node_id);
        }
        // A canvas's natural size is its `width`/`height` attributes
        // (#1173), which reach no Taffy style either.
        if crate::replaced::sync_replaced_measure(&mut self.tree, node_id) {
            self.tree.invalidation.layout_dirty = true;
            self.mark_atomic_inline_dirty(node_id);
        }
        // An `<img>` with no picture: whether it is sized, its font and
        // `--rinch-img-placeholder` are all computed style (#2309).
        self.sync_img_placeholder(node_id);
    }
}
