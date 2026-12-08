//! Ticking CSS transitions, and what a tick owes the inline layouts it does
//! not re-measure.

use super::RinchDocument;
use crate::node::DirtyFlags;
use crate::node::RawNodeId;

impl RinchDocument {
    /// Those of `nodes` that are `display: inline` elements with no
    /// background to draw — the ones a tick could give one
    /// ([`Self::settle_ticked_text`]).
    ///
    /// And those that are not a stacking context (#2869,
    /// `ifc::is_static_inline_layer`): an `opacity` tick can make one, whose
    /// range the layout records only when it is built. Each comes with what
    /// it lacked: `(id, no background, no layer)`.
    pub(super) fn inlines_without_background<'a>(
        &self,
        nodes: impl Iterator<Item = &'a RawNodeId>,
    ) -> Vec<(RawNodeId, bool, bool)> {
        nodes
            .copied()
            .filter_map(|id| {
                let n = self.tree.nodes.get(id)?;
                if n.computed_style.display != crate::computed_style::DisplayValue::Inline {
                    return None;
                }
                let bare = !crate::ifc::has_inline_background(&n.computed_style);
                let flat = !crate::ifc::is_static_inline_layer(&n.computed_style);
                (bare || flat).then_some((id, bare, flat))
            })
            .collect()
    }

    /// The two things a transition or animation tick owes an inline layout it
    /// does not re-measure (#679). A tick writes `computed_style` with no
    /// cascade, and a frame of a colour or an inline background needs no new
    /// layout: paint reads both from the style as it is
    /// (`paint::text::live_colours::LiveColours`, `ifc::inline_background_span`). What paint
    /// cannot do is:
    ///
    /// - **Draw a background the layout has no span for.** One is recorded
    ///   only for an inline element that had a background when the layout was
    ///   built, so an element in `bare_inlines` (it had none before the tick)
    ///   that has one now has its layout rebuilt — once, on the frame the
    ///   background appears.
    /// - **Stop recolouring.** Text whose colour moved is drawn stretch by
    ///   stretch for as long as its layout holds the old brush. So when the
    ///   colour of a node in `colour_done` has stopped moving — its transition
    ///   finished, its animation ended or settled into its fill — the layouts
    ///   that colour is baked into are rebuilt, once, and paint is back on
    ///   their own brushes.
    ///
    /// Neither sets `layout_dirty`: a rebuilt paint layout moves no box.
    pub(super) fn settle_ticked_text(
        &mut self,
        colour_done: Vec<RawNodeId>,
        bare_inlines: Vec<(RawNodeId, bool, bool)>,
    ) {
        for (id, bare, flat) in bare_inlines {
            if self.tree.nodes.get(id).is_some_and(|n| {
                let cs = &n.computed_style;
                (bare && crate::ifc::has_inline_background(cs))
                    || (flat && crate::ifc::is_static_inline_layer(cs))
            }) {
                self.invalidate_ifc_for_node(id);
            }
        }
        for id in colour_done {
            if self.tree.nodes.contains(id) {
                self.invalidate_text_brushes_for_node(id);
            }
        }
    }

    /// Advance all active CSS transitions by one frame.
    /// Returns true if any transitions are still active (caller should keep polling).
    pub fn tick_transitions(&mut self) -> bool {
        let current_time_ms = self.animation_now_ms();

        // Which nodes are having their *typography* interpolated, read **before**
        // the tick, which removes a transition the moment it completes.
        //
        // A transition writes `computed_style` directly, so none of the cascade's
        // invalidation runs for it — and a `font-size` frame changes no Taffy
        // field of its own, so the loop below cannot notice it either. Left
        // alone, each frame re-wraps the text and then serves the *previous*
        // frame's cached measure back for the box.
        //
        // This is issue #678 arriving by a second route, and #678's own repair
        // is what made it reachable — measured, not reasoned. Before that repair
        // no Taffy compute ran on a typography-only pass at all, so nothing had
        // cached a measure to serve and `transition_tests::a_finished_font_size_
        // transition_reaches_the_inline_layout` was green. With the repair and
        // without this pre-pass, the same fixture comes back 30px tall around
        // 40px text.
        let text_measure_nodes: Vec<RawNodeId> = self
            .tree
            .animations
            .active_transitions
            .iter()
            .filter(|(id, props)| {
                props.keys().any(|p| p.changes_text_measure())
                    // Checked (#723): the keys outlive a node unless every
                    // free goes through `remove_subtree`, which drops them.
                    || (self.tree.get(**id).is_some_and(|n| {
                        n.display_mode == crate::node::DisplayMode::Inline
                    }) && props.keys().any(|p| p.changes_inline_edge()))
                    // An atomic inline's top and bottom margins are its line's
                    // (`ifc::atomic_vertical_margins`): a frame of one moves
                    // the line with no change in the box's own size.
                    || (self.tree.get(**id).is_some_and(|n| n.display_mode.is_atomic_inline())
                        && props.keys().any(|p| {
                            matches!(
                                p,
                                crate::transition::TransitionProperty::MarginTop
                                    | crate::transition::TransitionProperty::MarginBottom
                            )
                        }))
            })
            .map(|(id, _)| *id)
            .collect();

        // Whether each node with a `transform` transition is a containing block
        // for its absolute descendants, read before the tick. Every frame of a
        // transform transition is one (`AnimatableTransform::to_style`), but
        // the frame that finishes it at `none` is not (#415), and those
        // descendants have the box they resolve against baked into their Taffy
        // style — the cascade re-syncs them when a restyle flips the answer,
        // and a tick writes `computed_style` with no cascade.
        let transform_nodes: Vec<(RawNodeId, bool, bool)> = self
            .tree
            .animations
            .active_transitions
            .iter()
            .filter(|(_, props)| {
                props.contains_key(&crate::transition::TransitionProperty::Transform)
            })
            .filter_map(|(id, _)| {
                let node = self.tree.get(*id)?;
                Some((
                    *id,
                    node.establishes_abs_containing_block(),
                    node.establishes_fixed_containing_block(),
                ))
            })
            .collect();

        // What the tick owes text it does not re-measure (#679): see
        // `settle_ticked_text`. Read before the tick, like the rest.
        let colour_nodes: Vec<RawNodeId> = self
            .tree
            .animations
            .active_transitions
            .iter()
            .filter(|(_, props)| props.contains_key(&crate::transition::TransitionProperty::Color))
            .map(|(id, _)| *id)
            .collect();
        let bare_inlines =
            self.inlines_without_background(self.tree.animations.active_transitions.keys());

        let any_active = crate::transition::tick_transitions(&mut self.tree, current_time_ms);

        let colour_done: Vec<RawNodeId> = colour_nodes
            .into_iter()
            .filter(|id| {
                self.tree
                    .animations
                    .active_transitions
                    .get(id)
                    .is_none_or(|props| {
                        !props.contains_key(&crate::transition::TransitionProperty::Color)
                    })
            })
            .collect();
        self.settle_ticked_text(colour_done, bare_inlines);

        let mut resync_absolutes = Vec::new();
        for (node_id, was, was_fixed) in transform_nodes {
            if self
                .tree
                .get(node_id)
                .is_some_and(|n| n.establishes_abs_containing_block() != was)
            {
                self.collect_absolute_descendants(node_id, &mut resync_absolutes);
            }
            // …and its fixed ones, whose containing block it is or stops
            // being (#1372).
            if self
                .tree
                .get(node_id)
                .is_some_and(|n| n.establishes_fixed_containing_block() != was_fixed)
            {
                self.resync_fixed_descendants(node_id, &mut resync_absolutes);
            }
        }
        if !resync_absolutes.is_empty() {
            // As in the cascade's twin — a
            // position-only box has the same Taffy style under either
            // containing block and is moved by the read-back alone.
            self.tree.invalidation.layout_dirty = true;
            self.tree
                .invalidation
                .style_dirty_nodes
                .extend(resync_absolutes);
            self.apply_stylo_styles_to_taffy();
        }

        for node_id in text_measure_nodes {
            self.invalidate_text_measure_for_node(node_id);
            // The box has to be measured again, and no Taffy style changed.
            self.tree.invalidation.layout_dirty = true;
        }

        // For layout-affecting transitions, we need to re-sync Taffy styles
        // from the updated computed_style values.
        // Collect nodes that had LAYOUT dirty set by tick_transitions.
        let layout_dirty: Vec<RawNodeId> = self
            .tree
            .animations
            .active_transitions
            .keys()
            .copied()
            .chain(
                // Also check nodes that just had transitions complete
                self.tree.invalidation.dirty_nodes.iter().copied(),
            )
            .collect();

        for node_id in layout_dirty {
            // Skip root and html nodes — their Taffy styles are manually set
            // during NodeTree construction and must not be overwritten from
            // computed_style (which has default width:auto instead of 100%).
            if node_id == self.tree.root_id || node_id == self.tree.html_id {
                continue;
            }
            if !self.tree.contains(node_id) {
                continue;
            }
            let node = &self.tree.nodes[node_id];
            if !node.dirty.contains(DirtyFlags::LAYOUT) {
                continue;
            }
            if let Some(taffy_id) = node.taffy_id {
                let mut taffy_style = self.taffy_style_from_computed(node_id);

                // HTML element must fill the viewport and clip horizontal overflow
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

                // Body node needs the same overrides as apply_stylo_styles_to_taffy
                if node_id == self.tree.body_id {
                    crate::node::body_taffy_overrides(&mut taffy_style);
                }

                // Same as apply_stylo_styles_to_taffy: an out-of-flow box
                // whose containing block is not its Taffy parent is sized from
                // that containing block. Rebuilding the style from the computed
                // values drops the override, so a transition/animation frame on
                // a `position: fixed` (or absolute, #204/#386) node used to
                // collapse it back onto its parent's box.
                crate::out_of_flow::bake_at_style_site(&mut self.tree, node_id, &mut taffy_style);
                let node = &self.tree.nodes[node_id];

                // Collapsed block (virtualized contenteditable): keep the
                // estimated height apply_stylo_styles_to_taffy would have set.
                if let Some(est_h) = node.estimated_height {
                    taffy_style.size.height = taffy::Dimension::length(est_h);
                }

                // A `display: contents` wrapper's Taffy style belongs to
                // `sync_display_contents`, as in `apply_stylo_styles_to_taffy`;
                // rebuilding it from the computed values would give the wrapper
                // a `Display::Flex` box of its own.
                if node.taffy_style_owned_by_contents_splice() {
                    taffy_style = crate::node::display_contents_taffy_style();
                }

                // Only call set_style if the Taffy style actually changed.
                // set_style() internally calls mark_dirty() which propagates up
                // the entire ancestor chain — unconditional calls here were causing
                // 70%+ of Taffy nodes to lose their cache on every frame with
                // active transitions, even when only paint-only properties changed.
                // A `Calc` is compared resolved, as it is stored (#767; see
                // `taffy_style_for_compare`).
                let compared = self.taffy_style_for_compare(node_id, taffy_id, &taffy_style);
                let taffy_style_changed = match self.tree.taffy.style(taffy_id) {
                    Ok(old_taffy_style) => {
                        old_taffy_style != compared.as_ref().unwrap_or(&taffy_style)
                    }
                    // No style to compare against: treat it as changed, which is
                    // what the `else` arm this replaced did.
                    Err(_) => true,
                };
                if taffy_style_changed {
                    let _ = self.tree.taffy.set_style(taffy_id, taffy_style);
                    self.tree.invalidation.layout_dirty = true;
                    // The twin of the cascade's call in
                    // `apply_stylo_styles_to_taffy`, and it has to be here for
                    // the same reason: a Taffy style change reaches this node's
                    // own box through the compute, but not through an atomic
                    // inline sitting between it and the compute root — that box
                    // is detached from its parent's child list (#661).
                    //
                    // The tick pre-passes above do **not** cover this. They fire
                    // only for `changes_text_measure()` properties, so an
                    // ordinary `transition: width` on a box inside an
                    // `inline-block` used to set `layout_dirty`, run a compute,
                    // and leave the `inline-block` at `50x10` against a `300x10`
                    // oracle — #661's symptom, on the one path that reaches it
                    // without the cascade.
                    self.mark_atomic_inline_dirty(node_id);
                }
                // A text-entry control's content height follows its line
                // height, which a `font-size` or `line-height` frame moves
                // without moving the Taffy style (#297).
                if crate::form_control::sync_form_control_measure(
                    &mut self.tree,
                    &mut self.font_cx,
                    &mut self.layout_cx,
                    node_id,
                ) {
                    self.tree.invalidation.layout_dirty = true;
                    self.mark_atomic_inline_dirty(node_id);
                }
            }
        }

        any_active
    }
}
