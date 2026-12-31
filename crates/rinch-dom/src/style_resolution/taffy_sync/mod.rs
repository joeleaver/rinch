//! Applying Stylo's computed styles to the Taffy tree
//! ([`RinchDocument::apply_stylo_styles_to_taffy`]).
//!
//! One pass takes the nodes the cascade restyled and syncs each in turn
//! ([`RinchDocument::sync_node_to_taffy`]), through the steps of its own
//! files, in this order:
//!
//! 1. `cascade` — what the cascade gave the node ([`CascadeInputs`]), its
//!    style converted and adjusted as CSS adjusts it after the cascade, and
//!    what its style was before ([`PriorStyle`]); then
//!    the background image it names is noted (`NodeTree::note_background_image`);
//! 2. `transitions` — its transitions, and the assignment of its new style
//!    (`after_change` keeps the samples of what runs above it out of what
//!    they compare);
//! 3. `document_notes` — the paint and damage features that style turns on;
//! 4. `animations` — its `@keyframes` animations, and its subtree's when it
//!    stops or starts being rendered;
//! 5. `document_notes` — the out-of-flow, table and float work it queues;
//! 6. `layout_effects` — the shaped text it made stale, and its display mode;
//! 7. `taffy_write` — its Taffy style, written when it changed.
//!
//! `<html>` takes none of these steps: its style is stored, and what of it
//! belongs to the viewport is handed to `<body>` (`root_element`).
//!
//! What the steps gather across nodes is carried in a [`TaffySyncPass`] and
//! acted on once the loop is done.
//!
//! The loop keeps the node's `ComputedStyle`s where it built them: the
//! steps borrow them, and none is returned in a struct or passed by value.
//! A `ComputedStyle` is large, and every move of one is a `memcpy`. When the
//! cascade step returned the styles in an `Option` of a struct, the loop did
//! five more per node, and `drawer_toggle.list_500_closed` ran 1.9% more
//! instructions than before the split (#3173, measured locally with
//! Callgrind).
//!
//! Every step method, and `sync_node_to_taffy` itself, has one call site and
//! is `#[inline(always)]`. Without it the same benchmark runs about 0.4% more
//! instructions (#3173).

mod after_change;
mod animations;
mod cascade;
mod document_notes;
mod layout_effects;
mod root_element;
mod taffy_write;
mod transitions;

use servo_arc::Arc as ServoArc;
use style::properties::ComputedValues;

use crate::RinchDocument;
use crate::computed_style::{
    ComputedStyle, DimensionValue, DisplayValue, PositionValue, TablePart,
};
use crate::node::RawNodeId;

/// What one [`RinchDocument::apply_stylo_styles_to_taffy`] pass gathers
/// across the nodes it syncs, acted on once its loop is done.
pub(super) struct TaffySyncPass {
    /// The current time, for transition and animation start timestamps.
    current_time_ms: f64,
    /// How many nodes' Taffy styles this pass changed.
    taffy_style_changed_count: u32,
    /// Nodes whose `display` was `none` when this cascade started. See the
    /// push site in `prior_style` and [`RinchDocument::is_rendered_for_transition`] (#703).
    was_hidden: Vec<RawNodeId>,
    /// Absolute descendants of a node that stopped or started being their
    /// containing block; re-synced after this pass.
    resync_absolutes: Vec<RawNodeId>,
    /// Cells of a node whose display crossed `inline`, which decides
    /// whether each is an anonymous inline-table
    /// (`table_layout::wrap_cell_in_inline_table`); cascaded again after
    /// this pass.
    resync_cells: Vec<RawNodeId>,
    /// Nodes that ran, started or lost a `visibility` transition on this
    /// pass: each hands its value down to the descendants that inherit it
    /// once the loop is done (#759). Empty unless one is involved.
    visibility_roots: Vec<RawNodeId>,
    /// Nodes whose animations this pass gave another `visibility` sample:
    /// started, replaced or moved to another time (#3971).
    visibility_sampled: Vec<RawNodeId>,
    /// Nodes this pass cascaded with samples in their style, parents before
    /// children.
    sampled: Vec<after_change::Sampled>,
    /// Whether a transition runs whose samples element children inherit
    /// through the cascade, once a node asked.
    transition_handed_down: Option<bool>,
    /// What `<html>`'s restyle owes `<body>` (`store_root_element_style`):
    /// a sync after this pass when it changed what `<body>` takes from it,
    /// and a layout too when that was the viewport's overflow or what the
    /// layout read-back hides.
    resync_body: root_element::BodyResync,
}

/// What a node's cascade gave it, as [`RinchDocument::cascade_inputs`] reads
/// it. Its `ComputedStyle`s are built where the loop holds them
/// (`sync_node_to_taffy`), not carried here: see the module doc.
pub(super) struct CascadeInputs {
    /// The node's Taffy node.
    taffy_id: taffy::NodeId,
    /// Stylo's rules-only computed values: the cascaded value a transition
    /// diffs against and an animation's implicit stop takes.
    computed_values: ServoArc<ComputedValues>,
    /// The values it was cascaded with its samples to (#777, #787), when it
    /// was: the ones it is assigned.
    animated_values: Option<ServoArc<ComputedValues>>,
}

/// What a node's style was before this cascade assigned its new one, and what
/// the change does to its shaped text ([`RinchDocument::prior_style`]).
#[derive(Clone, Copy)]
pub(super) struct PriorStyle {
    old_display: DisplayValue,
    was_styled: bool,
    old_table_part: TablePart,
    old_height: DimensionValue,
    was_inline_level: bool,
    old_position: PositionValue,
    was_abs_containing_block: bool,
    was_fixed_containing_block: bool,
    /// Whether the shaped text this node's old style produced is stale (#654).
    text_layout_stale: bool,
    /// Whether the size layout measured from it is stale (#678).
    measured_size_stale: bool,
    /// Whether its `text-shadow` or text fill and stroke changed, which other
    /// nodes draw with ([`RinchDocument::note_text_ink_change`]).
    text_ink_changed: bool,
    /// Whether only the insets of a relative `display: inline` element moved
    /// (#2412).
    relative_insets_moved: bool,
}

impl RinchDocument {
    /// Apply Stylo computed styles to Taffy layout nodes.
    ///
    /// This reads from each element's `stylo_element_data` and sets the corresponding
    /// Taffy style. It also updates our `ComputedStyle` for paint operations.
    ///
    /// When transitions are enabled, property changes are intercepted and animated
    /// instead of applied immediately.
    ///
    /// PERFORMANCE: Only processes nodes in `style_dirty_nodes` (set by resolve_styles).
    pub fn apply_stylo_styles_to_taffy(&mut self) {
        use crate::transition::{TransitionProperty, hand_down_visibility, shows_held_visibility};

        // Take the dirty nodes list - only these need Taffy sync
        let dirty_node_ids = std::mem::take(&mut self.tree.invalidation.style_dirty_nodes);

        // If no dirty nodes, nothing to do
        if dirty_node_ids.is_empty() {
            return;
        }
        let t_style = web_time::Instant::now();
        let style_dirty_count = dirty_node_ids.len();

        let mut pass = TaffySyncPass {
            // Get current time for transition start timestamps
            current_time_ms: self.animation_now_ms(),
            taffy_style_changed_count: 0,
            was_hidden: Vec::new(),
            resync_absolutes: Vec::new(),
            resync_cells: Vec::new(),
            visibility_roots: Vec::new(),
            visibility_sampled: Vec::new(),
            sampled: Vec::new(),
            transition_handed_down: None,
            resync_body: root_element::BodyResync::None,
        };

        for node_id in dirty_node_ids {
            self.sync_node_to_taffy(node_id, &mut pass);
        }
        let TaffySyncPass {
            current_time_ms,
            taffy_style_changed_count,
            was_hidden,
            mut visibility_roots,
            resync_cells,
            resync_absolutes,
            resync_body,
            ..
        } = pass;
        // Children restyled on this pass carry their new table part now.
        self.resolve_tables();

        let perf = &self.tree.perf;
        perf.add(
            crate::perf::Counter::TaffyStyleSyncs,
            style_dirty_count as u64,
        );
        perf.add(
            crate::perf::Counter::TaffyStyleChanges,
            u64::from(taffy_style_changed_count),
        );
        perf.add_elapsed(crate::perf::Counter::TimeStyleNs, t_style);

        // Hand every running `visibility` transition's value down to the
        // descendants that inherit it (#759). Not only from the nodes this pass
        // restyled: a descendant re-cascaded on its own is reset to Stylo's
        // after-change value, and its transitioning ancestor may not be dirty.
        // Outermost first, so a nested root hands down what the outer one gave
        // it. Nothing to do — and no walk — while no such transition runs.
        if !self.tree.animations.active_transitions.is_empty() {
            visibility_roots.extend(
                self.tree
                    .animations
                    .active_transitions
                    .iter()
                    .filter(|(_, m)| m.contains_key(&TransitionProperty::Visibility))
                    .map(|(id, _)| *id),
            );
        }
        // And every animated one's, or the own value where the animation is
        // gone (#3971).
        visibility_roots.extend(&self.tree.animations.visibility_animated);
        if !visibility_roots.is_empty() {
            visibility_roots.sort_unstable();
            visibility_roots.dedup();
            let depth = |tree: &crate::node::NodeTree, mut id: RawNodeId| {
                let mut d = 0usize;
                while let Some(p) = tree.nodes.get(id).and_then(|n| n.parent) {
                    d += 1;
                    id = p;
                }
                d
            };
            visibility_roots.sort_by_cached_key(|&id| depth(&self.tree, id));
            for id in visibility_roots {
                hand_down_visibility(&mut self.tree, id, current_time_ms, &was_hidden);
            }
            self.tree.animations.prune_visibility_animated();
        }
        // A node whose own value shows again hands that one down, unless it
        // has its value from one of those above (#4018).
        for id in std::mem::take(&mut self.tree.animations.visibility_moved_alone) {
            if !shows_held_visibility(&self.tree, id, current_time_ms) {
                hand_down_visibility(&mut self.tree, id, current_time_ms, &was_hidden);
            }
        }

        // The restyles the last tick asked for have run (#783).
        self.tree.animations.ended_animations.clear();
        self.tree.animations.before_change.clear();
        self.tree.animations.recascaded.clear();

        if !resync_cells.is_empty() {
            self.tree.invalidation.layout_dirty = true;
            self.tree
                .invalidation
                .style_dirty_nodes
                .extend(resync_cells);
            self.apply_stylo_styles_to_taffy();
        }
        if resync_body != root_element::BodyResync::None {
            // `<body>` takes the viewport's overflow and scroll style from
            // `<html>`, and a `<html>` that stopped or started being
            // `display: none` hides or shows the document through the layout
            // read-back, which nothing else asks for: `<html>`'s Taffy style
            // never changes.
            if resync_body == root_element::BodyResync::Layout {
                self.tree.invalidation.layout_dirty = true;
            }
            self.tree
                .invalidation
                .style_dirty_nodes
                .push(self.tree.body_id);
            self.apply_stylo_styles_to_taffy();
        }
        if !resync_absolutes.is_empty() {
            // Their containing block changed, so they move — whether or not
            // the re-sync below changes a Taffy style. A box whose size does
            // not depend on its containing block (`right: 5px; width: 40px`)
            // has the same style under either, and is placed by the layout
            // read-back alone (`out_of_flow::place_absolute`).
            self.tree.invalidation.layout_dirty = true;
            self.tree
                .invalidation
                .style_dirty_nodes
                .extend(resync_absolutes);
            self.apply_stylo_styles_to_taffy();
        }
    }

    /// Sync one restyled node to Taffy: the steps listed in this module's
    /// documentation, in order. Each reads what the ones before it wrote.
    #[inline(always)] // One call site: see the module doc.
    fn sync_node_to_taffy(&mut self, node_id: RawNodeId, pass: &mut TaffySyncPass) {
        // `<html>`'s style is stored, and none of the steps below applies to
        // it: its Taffy style is set by hand (`fixed_root_taffy_style`).
        if node_id == self.tree.html_id {
            pass.resync_body = pass.resync_body.max(self.store_root_element_style());
            return;
        }
        let Some(CascadeInputs {
            taffy_id,
            computed_values,
            animated_values,
        }) = self.cascade_inputs(node_id)
        else {
            return;
        };

        // Convert Stylo ComputedValues to our ComputedStyle
        let mut new_style = ComputedStyle::from_stylo(&computed_values);
        let was_abs_containing_block =
            self.adjust_cascaded_style(node_id, &computed_values, &mut new_style);
        let mut animated_style = animated_values.map(|v| self.animated_style(node_id, &v));

        // Capture the old style before transitions overwrite computed_style.
        let prior = self.prior_style(
            node_id,
            &new_style,
            animated_style.as_ref(),
            was_abs_containing_block,
            &mut pass.was_hidden,
        );

        self.tree.note_background_image(&new_style);
        self.tree.note_style_images_replaced(node_id, &new_style);

        self.assign_cascaded_style(
            node_id,
            &computed_values,
            &mut new_style,
            &mut animated_style,
            prior.old_display,
            pass,
        );
        self.note_style_features(node_id, prior.old_table_part, prior.old_height);

        let animated_text_measure =
            self.sync_animations(node_id, &computed_values, &new_style, pass);
        self.sync_rendered_crossing(node_id, prior.old_display, &new_style, pass.current_time_ms);

        self.note_restyled_boxes(node_id, &prior);
        self.invalidate_restyled_text(node_id, &prior, animated_text_measure);
        if prior.text_ink_changed {
            self.note_text_ink_change(node_id);
        }
        self.sync_display_mode(node_id, &new_style, &prior, pass);
        self.write_taffy_style(node_id, taffy_id, pass);
    }
}
