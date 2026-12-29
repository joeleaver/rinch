//! The animation clock, and ticking CSS animations.

use super::RinchDocument;
use super::clock_epoch_ms;
use crate::node::DirtyFlags;
use crate::node::RawNodeId;
use crate::style_resolution::taffy_base::TaffyStyleSync;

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

    /// When the running animations and transitions next need a tick, on the
    /// animation clock ([`Self::animation_now_ms`]), as the last
    /// [`Self::tick_animations`] and [`Self::tick_transitions`] found them;
    /// `None` when nothing runs (#3318, #3344).
    ///
    /// A tick draws an animation or a transition only when its new sample
    /// would be drawn differently ([`crate::animation::visible`]), so a slow
    /// one leaves the frame on screen for many vsyncs. The shell sleeps until
    /// this time instead of ticking at the display's rate: the soonest moment
    /// a node's drawn output changes, an animation reaches the end of its
    /// delay, an iteration or its active duration, or a transition begins or
    /// ends.
    pub fn animation_next_tick_due_ms(&self) -> Option<f64> {
        let a = &self.tree.animations;
        match (a.next_tick_due_ms, a.transitions_due_ms) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (x, y) => x.or(y),
        }
    }

    /// Whether the last tick of animations or transitions wrote a sample, or
    /// ended one: a frame of it is owed (#3318, #3344). `false` when every
    /// running one was judged to draw the frame on screen unchanged.
    pub fn animation_tick_drew(&self) -> bool {
        let a = &self.tree.animations;
        !a.ticked.is_empty() || !a.transitions_ticked.is_empty()
    }

    /// Forget what the last tick drew, for a turn that does not tick (a
    /// window that cannot be seen, a turn the app's rate cap holds back).
    pub fn forget_animation_tick(&mut self) {
        let a = &mut self.tree.animations;
        a.ticked.clear();
        a.transitions_ticked.clear();
    }

    /// The soonest end, on the animation clock, of a running animation's
    /// active duration or of a transition; `None` when nothing will end on
    /// its own (#3329).
    ///
    /// The tick at an end is the one that writes a fill or hands the
    /// cascaded values back (#782, #783), or puts a transition at its end
    /// value, so a host that holds ticks back to cap the animation rate still
    /// ticks then. An end already passed answers that past time: the tick it
    /// is owed has not run. A pending animation (#768), which has no start
    /// yet, answers `now_ms`: the frame that starts it is owed too. Paused,
    /// infinite and settled animations never end on their own.
    pub fn animation_next_end_ms(&self, now_ms: f64) -> Option<f64> {
        use crate::animation::IterationCount;
        let animations = &self.tree.animations;
        let ends = animations
            .active_animations
            .values()
            .flatten()
            .filter(|a| !a.is_paused() && !a.settled)
            .filter_map(|a| {
                if a.pending {
                    return Some(now_ms);
                }
                match a.iteration_count {
                    IterationCount::Finite(n) => {
                        Some(a.start_time_ms + a.delay_ms + a.duration_ms.max(0.0) * n)
                    }
                    IterationCount::Infinite if a.duration_ms <= 0.0 => {
                        Some(a.start_time_ms + a.delay_ms)
                    }
                    IterationCount::Infinite => None,
                }
            });
        let transition_ends = animations
            .active_transitions
            .values()
            .flat_map(|props| props.values())
            .map(|t| t.start_time_ms + t.delay_ms + t.duration_ms);
        ends.chain(transition_ends).reduce(f64::min)
    }

    /// How far, in device pixels, an animated position or length may drift
    /// from the frame on screen before a tick draws it (#3318). The default,
    /// [`crate::animation::visible::DEFAULT_TOLERANCE_PX`], is a quarter of a
    /// device pixel, the precision the painters place text and edges at; `0`
    /// draws every change, however small, as rinch did before. Colours and
    /// opacities are judged at 8 bits a channel whatever this says.
    pub fn set_animation_motion_tolerance(&mut self, device_px: f32) {
        self.tree.animations.motion_tolerance_px = device_px.max(0.0);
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
        // `ifc/` repair beside it,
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
                        && a.applies_any(|p| {
                            p.changes_text_measure() || (inline && p.changes_inline_edge())
                        })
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
                    && a.applies(crate::transition::TransitionProperty::Color)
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

        // A node the tick judged unchanged (#3318) kept its sample, so its
        // text measures nothing new.
        for node_id in text_measure_nodes {
            if !self.tree.animations.ticked.contains(&node_id) {
                continue;
            }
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
            if let Some(taffy_id) = self.tree.taffy.taffy_of_node(node.id) {
                // Composed and compared as in `tick_transitions`.
                if matches!(
                    self.sync_composed_taffy_style(node_id, taffy_id),
                    TaffyStyleSync::Changed { .. } | TaffyStyleSync::Fresh
                ) {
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
