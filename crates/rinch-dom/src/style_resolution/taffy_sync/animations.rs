//! A restyled node's `@keyframes` animations (css-animations-1), and what its
//! subtree's transitions and animations do when it stops or starts being
//! rendered.

use servo_arc::Arc as ServoArc;

use style::properties::ComputedValues;

use crate::RinchDocument;
use crate::computed_style::ComputedStyle;
use crate::computed_style::DisplayValue;
use crate::node::{Animations, RawNodeId};
use crate::transition::{TransitionProperty, apply_value_to_style};

use super::TaffySyncPass;

impl RinchDocument {
    /// Start, keep or drop `node_id`'s `@keyframes` animations and write their
    /// current samples over its assigned style. Answers whether a sample can
    /// change how its text is measured.
    #[inline(always)] // One call site: see the `taffy_sync` module doc.
    pub(super) fn sync_animations(
        &mut self,
        node_id: RawNodeId,
        computed_values: &ServoArc<ComputedValues>,
        new_style: &ComputedStyle,
        pass: &mut TaffySyncPass,
    ) -> bool {
        let current_time_ms = pass.current_time_ms;
        // --- Animation logic ---
        //
        // Whether a sample this cascade writes can change how the node's
        // text is measured. The staleness checks above compare against the
        // style **before** the animation block writes its sample, so an
        // animated typography value never takes part in them; this is the
        // other half, acted on beside them below. Once per cascade and
        // never per tick: a paused sample is constant and the tick does not
        // re-measure it (#763), so without this a class that adds a paused
        // `font-size` animation leaves the text measured in the old font.
        let mut animated_text_measure = false;

        // Extract animation specs from Stylo
        let animation_specs = crate::animation::AnimationSpec::extract_from_stylo(computed_values);
        self.tree.nodes[node_id].set_animation_specs(animation_specs);

        // **Not gated on `transitions_enabled`** (issue #762). That flag
        // arms transitions, and a transition needs a *before-change style*
        // — which the first cascade of a node does not have, so the first
        // layout runs with it off and nothing animates into existence. A
        // `@keyframes` animation has no such premise: it does not
        // interpolate from a previous style, it plays its own, and a
        // browser runs one on the very first frame the element exists.
        // Asking one `if` for both meant an animation present in the first
        // frame never started at all — a `Loader` that is the first thing
        // on screen stayed still until some later event happened to
        // re-cascade it, and an embedded `RinchContext` at a fixed size,
        // where no such event ever comes, kept a dead spinner for good.
        {
            // css-animations-1 §3: an element that is **not being
            // rendered** has no animation effect, so a `display: none`
            // element — or anything inside one — runs nothing (issue
            // #747). Asked here, where the answer can change an outcome,
            // and only for a node that either declares an `animation` or
            // has one running: a node with neither never walks its
            // ancestor chain. See [`Self::animation_is_rendered`].
            let has_active = self
                .tree
                .animations
                .active_animations
                .contains_key(&node_id)
                || self
                    .tree
                    .animations
                    .finished_animations
                    .contains_key(&node_id);
            if !self.tree.nodes[node_id].animation_specs().is_empty() || has_active {
                if Self::animation_is_rendered(&self.tree, node_id, new_style.display) {
                    let sampled_visibility =
                        |a: &Animations| a.animated_visibility(node_id, current_time_ms);
                    let visibility_before = sampled_visibility(&self.tree.animations);
                    let anim_specs = self.tree.nodes[node_id].animation_specs().to_vec();
                    // The cascaded style, not `computed_style`: that one
                    // holds a running transition's sample, and an
                    // animation's implicit stop is the underlying value,
                    // below transitions in the cascade (#2059).
                    let base_style = new_style;
                    let guard = self.tree.guard.read();

                    // Extract active_animations temporarily to avoid borrow conflict
                    let mut active_animations =
                        std::mem::take(&mut self.tree.animations.active_animations);
                    let mut finished_animations =
                        std::mem::take(&mut self.tree.animations.finished_animations);
                    crate::animation::start_animations(
                        &mut active_animations,
                        &mut finished_animations,
                        node_id,
                        &anim_specs,
                        base_style,
                        &self.stylist,
                        &guard,
                        &self.tree,
                        current_time_ms,
                    );
                    self.tree.animations.active_animations = active_animations;
                    self.tree.animations.finished_animations = finished_animations;
                    drop(guard);
                    self.tree.animations.note_visibility_animation(node_id);
                    let visibility = sampled_visibility(&self.tree.animations);
                    if visibility.is_some() && visibility != visibility_before {
                        pass.visibility_sampled.push(node_id);
                    }

                    // Apply current animation values on top of computed_style.
                    // A finished animation without a fill is not in this
                    // map (it writes nothing), so it does not count as one
                    // that changes the text measure either (review of
                    // #2000, F2: a finished `font-size` one-shot made every
                    // later restyle of its node re-measure and lay out).
                    if let Some(animations) = self.tree.animations.active_animations.get(&node_id) {
                        animated_text_measure = animations
                            .iter()
                            .any(|a| a.applies_any(|p| p.changes_text_measure()));
                        for anim in animations {
                            if let crate::animation::AnimationResult::Values(values) =
                                anim.applied_values_at(current_time_ms)
                            {
                                for (prop, value) in &values {
                                    apply_value_to_style(
                                        self.tree.nodes[node_id].computed_style.make_mut(),
                                        *prop,
                                        value,
                                    );
                                }
                            }
                        }
                    }
                    animated_text_measure |=
                        self.retarget_uncovered(node_id, new_style, current_time_ms);
                    animated_text_measure |= self.show_important_values(node_id, current_time_ms);
                    self.tree
                        .animations
                        .wake_for_shown_transitions(node_id, current_time_ms);
                } else {
                    // Not rendered: nothing starts, and anything this node
                    // was already running stops. The subtree walk below
                    // catches descendants whose own cascade does not run.
                    self.tree.animations.active_animations.remove(&node_id);
                    self.tree.animations.finished_animations.remove(&node_id);
                }
            }
        }

        // A transition or animation this pass started, ended or replaced on
        // a `color` / `font-size`: the cascade above did not see it, so the
        // node goes round once more (`resolve_layout`, #777, #787).
        if (!self.tree.animations.active_transitions.is_empty()
            || !self.tree.animations.active_animations.is_empty()
            || self.tree.nodes[node_id].base_style.is_some())
            && self.animated_cascade_stale(node_id, current_time_ms)
        {
            self.tree.animations.animated_recascade.push(node_id);
        }

        animated_text_measure
    }

    /// Put back `node_id`'s own `!important` values that a running transition
    /// was written over while an animation has a value for them: the
    /// animation hides the transition, and `!important` wins over the
    /// animation (#3958). Answers whether one changes how text is measured.
    fn show_important_values(&mut self, node_id: RawNodeId, current_time_ms: f64) -> bool {
        let animations = &self.tree.animations;
        let Some(running) = animations.active_transitions.get(&node_id) else {
            return false;
        };
        let mut held = animations.held_by_important(node_id, current_time_ms);
        held.retain(|p| running.contains_key(p));
        if held.is_empty() {
            return false;
        }
        self.show_own_values(node_id, &held);
        held.iter().any(|p| p.changes_text_measure())
    }

    /// Write `node_id`'s own values of `properties` over its transitions'.
    pub(super) fn show_own_values(
        &mut self,
        node_id: RawNodeId,
        properties: &[TransitionProperty],
    ) {
        // The style it was cascaded to, where an `em` is the animated
        // `font-size`. A transition sample still in it is taken out by the
        // cascade that `animated_cascade_stale` asks for next.
        let shown = {
            let data = self.tree.nodes[node_id].stylo_element_data.borrow();
            data.as_ref().and_then(|d| d.styles.get_primary()).cloned()
        };
        let Some(shown) = shown else {
            return;
        };
        let own = self.animated_style(node_id, &shown);
        let style = self.tree.nodes[node_id].computed_style.make_mut();
        for &p in properties {
            if p == TransitionProperty::Transform {
                // `none` has no animated form (`write_samples`).
                style.transform = own.transform.clone();
            } else if let Some(value) = crate::animation::visible::presented(&own, p) {
                apply_value_to_style(style, p, &value);
            }
        }
    }

    /// Cancel or restart the transitions and animations of `node_id`'s
    /// subtree when it stops or starts being rendered.
    #[inline(always)] // One call site: see the `taffy_sync` module doc.
    pub(super) fn sync_rendered_crossing(
        &mut self,
        node_id: RawNodeId,
        old_display: DisplayValue,
        new_style: &ComputedStyle,
        current_time_ms: f64,
    ) {
        // An element that **stops** being rendered has its transitions
        // cancelled, and so does everything under it (css-transitions-1 §3,
        // issue #703) — and its animations with them (css-animations-1 §3,
        // issue #747). It has to descend: a descendant's own cascade need
        // not run at all when an ancestor is hidden — nothing about the
        // descendant's own style changed — so this cannot be a per-node
        // check in the gate above. Each half is guarded on its own map
        // being non-empty, which is the usual state, so an app with nothing
        // running pays nothing for either walk.
        if !matches!(old_display, crate::computed_style::DisplayValue::None)
            && matches!(new_style.display, crate::computed_style::DisplayValue::None)
        {
            if !self.tree.animations.active_transitions.is_empty() {
                self.cancel_transitions_in_subtree(node_id);
            }
            if !self.tree.animations.active_animations.is_empty()
                || !self.tree.animations.finished_animations.is_empty()
            {
                self.cancel_animations_in_subtree(node_id);
            }
        }

        // Reset scroll offset when an element transitions from display:none
        // to visible. This prevents stale scroll positions from a previous
        // display cycle (e.g., a menu flyout that was scrolled while the
        // window was small, then the window grows and the flyout reopens).
        if matches!(old_display, crate::computed_style::DisplayValue::None)
            && !matches!(new_style.display, crate::computed_style::DisplayValue::None)
        {
            // What this batch wrote is meant for the box now shown (#3928).
            self.tree.nodes[node_id].scroll_offset = self.tree.offset_when_shown(node_id);
            self.tree.nodes[node_id].scroll_remainder = (0.0, 0.0);
            self.tree.scroll.put_by.retain(|(id, _)| *id != node_id);

            // …and a subtree that starts being rendered again gets its
            // animations back, from t=0 (issue #747). This node's own were
            // restarted by the block above — the walk is for its
            // descendants, whose cascade this pass need not run at all: an
            // inline `display` write invalidates only the node it was
            // written to (`invalidate_inline_style`), so a panel un-hidden
            // that way re-cascades the panel and nothing under it. Without
            // this the drop above would be one-way and a `Loader` shown
            // again would simply never spin. See
            // [`Self::restart_animations_in_subtree`].
            //
            // Not gated on `transitions_enabled`, for the reason the
            // animation block above is not (issue #762). The flag is off for
            // every cascade before the first layout completes, and a panel
            // shown on one of those passes by an inline write would drop its
            // descendants' animations on the way out and never start them
            // again.
            if Self::ancestors_are_rendered(&self.tree, node_id, &[]) {
                self.restart_animations_in_subtree(node_id, current_time_ms);
            }
        }
    }
}
