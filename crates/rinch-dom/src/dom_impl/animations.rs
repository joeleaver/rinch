//! The animation clock, and ticking CSS animations.

use super::RinchDocument;
use super::clock_epoch_ms;
use crate::node::DirtyFlags;
use crate::node::RawNodeId;

impl RinchDocument {
    /// The time, in milliseconds, that CSS transitions and animations read:
    /// when one starts (the cascade), and when [`Self::tick_transitions`] and
    /// [`Self::tick_animations`] sample it.
    ///
    /// Milliseconds since the UNIX epoch on rinch's clock,
    /// [`rinch_core::timer::now`] (#2842), unless a clock was pinned with
    /// [`Self::set_animation_clock_ms`]. That is the wall clock in an app, and
    /// the virtual clock under the test harness (`rinch::testing::TestApp`),
    /// which only `TestApp::advance_time` moves: a transition there is at its
    /// midpoint when half its duration has been advanced, on every run.
    pub fn animation_now_ms(&self) -> f64 {
        if let Some(now) = self.animation_clock_ms {
            return now;
        }
        clock_epoch_ms(rinch_core::timer::now())
    }

    /// Pin the animation clock at `now_ms`, or give it back to rinch's clock
    /// with `None` (#2267).
    ///
    /// While it is pinned, time stands still for this document's transitions
    /// and animations: one started by a cascade starts at the pinned time, and
    /// a tick samples exactly that time, however long the host took between
    /// the two. It moves only by another call, or by
    /// [`Self::advance_animation_clock_ms`]. Tests use it to sample an
    /// animation at an exact time on a loaded machine; a sample read through
    /// the wall clock drifts by however long the host stalled. The shell never
    /// pins it.
    ///
    /// Pin it before the cascade that starts the animations you want to time,
    /// or their start time is the wall clock's and the pinned one is
    /// unrelated to it.
    pub fn set_animation_clock_ms(&mut self, now_ms: Option<f64>) {
        self.animation_clock_ms = now_ms;
    }

    /// Move a pinned animation clock forward by `ms` (see
    /// [`Self::set_animation_clock_ms`]). Every transition and animation on
    /// the document sees the same `ms` pass at its next tick.
    ///
    /// # Panics
    ///
    /// If the clock is not pinned: advancing the wall clock is not something
    /// this can do, and doing nothing would leave a test sampling real time.
    pub fn advance_animation_clock_ms(&mut self, ms: f64) {
        let now = self
            .animation_clock_ms
            .as_mut()
            .expect("advance_animation_clock_ms: the clock is not pinned; call set_animation_clock_ms first");
        *now += ms;
    }

    /// Advance all active CSS animations by one frame.
    /// Returns true if any **running** animation is still active (caller should
    /// keep polling). A paused one, and a finished one, is kept but not
    /// counted (#763, #782, #783) — see [`crate::animation::tick_animations`].
    /// The node of one that finishes on this tick without a forwards fill is
    /// restyled at the next resolve, which puts its cascaded values back.
    pub fn tick_animations(&mut self) -> bool {
        let current_time_ms = self.animation_now_ms();

        // The animation twin of the pre-pass in `tick_transitions` — same reason,
        // same issue (#678). An animation's property set lives in its keyframes
        // rather than in a map key, so the question is asked of those.
        //
        // Only of animations a tick can move (#763, #782). A paused animation's
        // sample and a settled fill are constant: the cascade that wrote them
        // invalidated the measure (see `animated_text_measure` in
        // `apply_stylo_styles_to_taffy` and `restart_animations_in_subtree`) —
        // which is the whole of the guarantee, so a hole in *that*
        // invalidation is a freeze nothing later repairs, as #784 was until the
        // `ifc.rs` repair beside it,
        // and re-measuring on every tick would set `layout_dirty` every tick —
        // which the desktop wake and the Android loop both read as a frame owed.
        // A filling animation that has *not* settled is still asked: the tick
        // below is the one that writes its fill.
        let text_measure_nodes: Vec<RawNodeId> = self
            .tree
            .animations
            .active_animations
            .iter()
            .filter(|(id, anims)| {
                // Checked, as the transition twin is (#723).
                let inline = self
                    .tree
                    .get(**id)
                    .is_some_and(|n| n.display_mode == crate::node::DisplayMode::Inline);
                anims.iter().any(|a| {
                    !a.is_paused()
                        && !a.settled
                        && (a.changes_text_measure() || (inline && a.changes_inline_edge()))
                })
            })
            .map(|(id, _)| *id)
            .collect();

        // The animation twin of the colour bookkeeping in `tick_transitions`
        // (#679): an animation a tick can still move, with a `color` stop.
        let moving_colour = |anims: &[crate::animation::ActiveAnimation]| {
            anims.iter().any(|a| {
                !a.is_paused()
                    && !a.settled
                    && a.animates(crate::transition::TransitionProperty::Color)
            })
        };
        let colour_nodes: Vec<RawNodeId> = self
            .tree
            .animations
            .active_animations
            .iter()
            .filter(|(_, anims)| moving_colour(anims))
            .map(|(id, _)| *id)
            .collect();
        let bare_inlines =
            self.inlines_without_background(self.tree.animations.active_animations.keys());

        let any_active = crate::animation::tick_animations(&mut self.tree, current_time_ms);

        // An animation without a forwards fill that finished on this tick left
        // its last sample in `computed_style` (#783): restyle its node, so the
        // cascaded values come back in the frame that shows the end. A
        // generated `::before`/`::after` box is styled by its originator's
        // cascade, so that is the one marked. The cascade clears the list.
        for i in 0..self.tree.animations.ended_animations.len() {
            let id = self.tree.animations.ended_animations[i];
            let Some(node) = self.tree.nodes.get(id) else {
                continue;
            };
            let target = if node.is_pseudo_element {
                node.parent
            } else {
                Some(id)
            };
            if let Some(target) = target {
                self.mark_restyle(target, false);
            }
        }

        let colour_done: Vec<RawNodeId> = colour_nodes
            .into_iter()
            .filter(|id| {
                self.tree
                    .animations
                    .active_animations
                    .get(id)
                    .is_none_or(|anims| !moving_colour(anims))
            })
            .collect();
        self.settle_ticked_text(colour_done, bare_inlines);

        for node_id in text_measure_nodes {
            self.invalidate_text_measure_for_node(node_id);
            self.tree.invalidation.layout_dirty = true;
        }

        // For layout-affecting animations, re-sync Taffy styles.
        let layout_dirty: Vec<RawNodeId> = self
            .tree
            .animations
            .active_animations
            .keys()
            .copied()
            .chain(self.tree.invalidation.dirty_nodes.iter().copied())
            .collect();

        for node_id in layout_dirty {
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

                // Same ownership rule as `tick_transitions`.
                if node.taffy_style_owned_by_contents_splice() {
                    taffy_style = crate::node::display_contents_taffy_style();
                }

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
                    // Same atomic-inline hazard as `tick_transitions`, and the
                    // pre-pass above covers it no better here: an animated
                    // `width` on a box inside an `inline-block` leaves that box
                    // frozen without this (#661).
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
