//! A restyled node's transitions (css-transitions-1), and the assignment of
//! its new style.

use std::collections::HashMap;

use servo_arc::Arc as ServoArc;

use style::properties::ComputedValues;

use crate::RinchDocument;
use crate::computed_style::ComputedStyle;
use crate::computed_style::DisplayValue;
use crate::node::RawNodeId;
use crate::transition::{
    ActiveTransition, AnimatableValue, PropertyChange, TransitionProperty, TransitionSpec,
    apply_value_to_style, cancel_unmatched_transitions, diff_animatable, start_transitions,
};

use super::TaffySyncPass;

/// Add to `diffs` each property whose `running` transition no longer goes to
/// its value in `new_style`, though the node shows that value already.
///
/// `diffs` compares what the node shows with the after-change style, so it
/// misses a change taken back before it moved anything: a hover that ends in
/// the transition's delay. The transition then ran on to the target taken
/// back and left the node there for good (#3917). css-transitions-1 §3 asks
/// about the transition's end value; `start_transitions` cancels it (item
/// 4.1) or sends it to the new target, once it is told of the property.
fn add_retargeted(
    running: &HashMap<TransitionProperty, ActiveTransition>,
    new_style: &ComputedStyle,
    diffs: &mut Vec<PropertyChange>,
) {
    let unchanged = |p: &TransitionProperty| !diffs.iter().any(|d| d.property == *p);
    let mut ends: Option<ComputedStyle> = None;
    for (prop, transition) in running.iter().filter(|(p, _)| unchanged(p)) {
        let ends = ends.get_or_insert_with(|| new_style.clone());
        apply_value_to_style(ends, *prop, &transition.to);
    }
    let Some(ends) = ends else {
        return;
    };
    let moved: Vec<PropertyChange> = diff_animatable(&ends, new_style)
        .into_iter()
        .filter(|d| running.contains_key(&d.property) && unchanged(&d.property))
        .collect();
    diffs.extend(moved);
}

impl RinchDocument {
    /// Start, retarget or cancel `node_id`'s transitions against `new_style`
    /// and assign it the style that results: the cascaded one, with each
    /// transitioning property at its current value.
    #[inline(always)] // One call site: see the `taffy_sync` module doc.
    pub(super) fn assign_cascaded_style(
        &mut self,
        node_id: RawNodeId,
        computed_values: &ServoArc<ComputedValues>,
        new_style: &mut ComputedStyle,
        animated_style: &mut Option<ComputedStyle>,
        old_display: DisplayValue,
        pass: &mut TaffySyncPass,
    ) {
        let current_time_ms = pass.current_time_ms;
        // The node's `transition` list. One that can start nothing is still
        // read in full while the node has a transition running: its items
        // decide which of them go on (§3 item 3 cancels only an unmatched
        // property, #3416) and which a new target cancels (item 4.2). Any
        // other node with such a list — the initial `all 0s` of every node
        // that declares no `transition` — carries none.
        let transition_specs = if TransitionSpec::list_can_start(computed_values)
            || (!self.tree.animations.active_transitions.is_empty()
                && self
                    .tree
                    .animations
                    .active_transitions
                    .contains_key(&node_id))
        {
            TransitionSpec::extract_from_stylo(computed_values)
        } else {
            Vec::new()
        };
        self.tree.nodes[node_id].set_transition_specs(transition_specs);

        // An inheriting node that declares its own `visibility` transition
        // takes its parent's **animated** visibility as its after-change
        // value, not the one Stylo computed from the parent's after-change
        // style (#759; review of #991, F1). Without this, such a node
        // (`transition: all`, as `Checkbox` and `Radio` declare) diffed
        // Stylo's `hidden` against its `visible` on the very pass a drawer
        // started closing and began its own hide at t = 0 — vanishing
        // mid-slide while the drawer was still on screen.
        //
        // Only such a node: for every other inheriting node the value
        // before the transition logic matters to nothing, and the hand-down
        // after this loop overwrites it with the same answer. Reading every
        // descendant's rule chain here on a close pass cost `drawer_toggle`
        // +0.8% instructions for no effect (round-2 review of #991).
        // The value is read from the nearest ancestor that is not itself
        // inheriting it (`animated_inherited_visibility`), not from the
        // parent: a parent that declares no visibility transition has not
        // been handed the held value yet on this pass.
        if !self.tree.animations.active_transitions.is_empty()
            && crate::transition::find_matching_spec(
                self.tree.nodes[node_id].transition_specs(),
                TransitionProperty::Visibility,
            )
            .is_some()
            && crate::transition::visibility_is_inherited(&self.tree, node_id)
            && let Some(held) =
                crate::transition::animated_inherited_visibility(&self.tree, node_id)
            && held != new_style.visibility
        {
            new_style.visibility = held;
        }
        if let Some(a) = animated_style.as_mut() {
            a.visibility = new_style.visibility;
        }

        // css-transitions-1 §3 item 3 (#693): a running transition whose
        // property the new specs no longer match is cancelled — before the
        // gate below, which a node whose list names nothing we transition
        // (`transition: none`) does not pass. A list of `0s` items, or no
        // declared list (the initial `all 0s`), still matches, and cancels
        // nothing (#3416). A node touching a `visibility` transition
        // either way is recorded for the inheritance hand-down after the
        // loop (#759). Both skipped outright while nothing runs anywhere.
        if !self.tree.animations.active_transitions.is_empty() {
            let had_visibility = self
                .tree
                .animations
                .active_transitions
                .get(&node_id)
                .is_some_and(|m| m.contains_key(&TransitionProperty::Visibility));
            cancel_unmatched_transitions(
                &mut self.tree.animations.active_transitions,
                node_id,
                self.tree.nodes[node_id].transition_specs(),
            );
            if had_visibility {
                pass.visibility_roots.push(node_id);
                // css-transitions-1 §3 item 4.1, for the one discrete
                // property: a running `visibility` transition whose current
                // value already equals the after-change value is cancelled
                // when that value is not its end value. `diff_animatable`
                // sees no change there — the node reads the animated
                // `visible` and the reopened style says `visible` — so the
                // transition logic below never reaches the retarget that
                // would cancel it, and it ran on to `hidden` in a reopened
                // overlay (round-2 review of #991, F2: a `Checkbox`
                // reopened during its own hide; a two-way `transition:
                // visibility` root reopened mid-close). A continuous
                // property can meet the same condition only by landing on
                // the exact value, which the retarget arm handles.
                let current = self.tree.nodes[node_id].computed_style.visibility;
                if let Some(map) = self.tree.animations.active_transitions.get_mut(&node_id)
                    && let Some(t) = map.get(&TransitionProperty::Visibility)
                    && current == new_style.visibility
                    && !t
                        .to
                        .same_computed_value(&AnimatableValue::Visibility(new_style.visibility))
                {
                    map.remove(&TransitionProperty::Visibility);
                    if map.is_empty() {
                        self.tree.animations.active_transitions.remove(&node_id);
                    }
                }
            }
        }

        // --- Transition logic ---
        let specs = self.tree.nodes[node_id].transition_specs();
        let node_has_been_styled =
            self.tree.nodes[node_id].has_been_styled && !self.tree.nodes[node_id].styled_unrendered;
        // The style the node is assigned, shared with any node whose style
        // is equal once it is final (`style_sharing`).
        let assigned_style = if self.tree.animations.transitions_enabled
            && node_has_been_styled
            && !specs.is_empty()
        {
            let old_style = &self.tree.nodes[node_id].computed_style;
            let mut diffs = diff_animatable(old_style, new_style);
            if let Some(running) = self.tree.animations.active_transitions.get(&node_id) {
                add_retargeted(running, new_style, &mut diffs);
            }

            // The restyle a finished no-fill animation asked for (#783):
            // `old_style` still holds its last sample, but the
            // before-change style css-transitions-1 compares against is
            // updated to the current time, when the animation has no
            // effect. So the way back to the cascaded value is not a
            // change, and starts no transition. One already running shows
            // again from here, so its property stays in, or the box took the
            // transition's end value for this frame (#3917).
            //
            // Known gap (review of #2000, F3): a *real* change of the same
            // property in the same frame as the end — a class moving
            // `width` 10px → 20px on the tick that finishes a `width`
            // animation — is dropped with it, so it starts no transition
            // and the box jumps to 20px. css-transitions-1 would start
            // 10px → 20px from the previous cascaded value, and that value
            // is not kept anywhere: `old_style` holds the last sample and
            // Stylo's previous style is already replaced.
            // `finished_animation_no_fill_783_tests::
            // an_end_and_a_real_change_in_one_frame_start_no_transition`
            // pins it.
            if self.tree.animations.ended_animations.contains(&node_id)
                && let Some(anims) = self.tree.animations.finished_animations.get(&node_id)
            {
                let running = self.tree.animations.active_transitions.get(&node_id);
                diffs.retain(|d| {
                    running.is_some_and(|r| r.contains_key(&d.property))
                        || !anims.iter().any(|a| a.animates(d.property))
                });
            }

            // css-transitions-1 §3 computes the before- and after-change
            // styles with running animations applied, so a property a
            // CSS animation drives shows no change and starts no
            // transition (#2059). Chrome lists only the `CSSAnimation`.
            // "Drives" means has an effect now: running, paused or
            // filling. One still in its delay with no backwards fill has
            // none, and the transition starts (Chrome 157).
            if let Some(anims) = self.tree.animations.active_animations.get(&node_id) {
                let driving: Vec<&crate::animation::ActiveAnimation> = anims
                    .iter()
                    .filter(|a| {
                        matches!(
                            a.values_at(current_time_ms),
                            crate::animation::AnimationResult::Values(_)
                        )
                    })
                    .collect();
                diffs.retain(|d| !driving.iter().any(|a| a.animates(d.property)));
            }

            // css-transitions-1 §3 defines the before-change style only for
            // an element that is **being rendered**, so no transition
            // starts for one that is not — and a `display: none` element,
            // or any descendant of one, is not (issue #703). The answer is
            // not in this node's own `ComputedStyle`: `display` does not
            // inherit, so a box under a hidden wrapper computes
            // `display: block` and says nothing about it. Hence the walk,
            // placed **here** rather than beside `has_been_styled` above:
            // it is the last thing asked before a transition is started, so
            // a node that declares no `transition`, or whose cascade found
            // no animatable change, never pays for it.
            if !diffs.is_empty()
                && Self::is_rendered_for_transition(
                    &self.tree,
                    node_id,
                    old_display,
                    new_style.display,
                    &pass.was_hidden,
                )
            {
                // Clone specs for borrow-checker (specs borrows from tree.nodes)
                let specs_clone: Vec<TransitionSpec> = specs.to_vec();

                let transitions_map = self
                    .tree
                    .animations
                    .active_transitions
                    .entry(node_id)
                    .or_default();

                let transitioning =
                    start_transitions(transitions_map, &specs_clone, &diffs, current_time_ms);
                // A change that started nothing leaves no entry: an empty
                // map would read as a running transition to the frame clock
                // (`active_transitions.is_empty()`), and keep it turning.
                if transitions_map.is_empty() {
                    self.tree.animations.active_transitions.remove(&node_id);
                }
                if transitioning.contains(&TransitionProperty::Visibility) {
                    pass.visibility_roots.push(node_id);
                }

                // Apply new_style to computed_style, but for transitioning
                // properties, keep the current interpolated value
                let mut assigned = animated_style.take().unwrap_or_else(|| new_style.clone());

                // Overwrite transitioning properties with their current interpolated values
                for prop in &transitioning {
                    if let Some(trans_map) = self.tree.animations.active_transitions.get(&node_id)
                        && let Some(transition) = trans_map.get(prop)
                        && let Some(value) = transition.value_at(current_time_ms)
                    {
                        apply_value_to_style(&mut assigned, *prop, &value);
                    }
                }
                assigned
            } else {
                // No animatable diffs, or nothing rendered to animate —
                // apply directly. This is the branch that makes a change
                // made while hidden *land*: the hidden element takes the
                // new value outright, so it is already there when it is
                // shown, which is what a browser does.
                animated_style.take().unwrap_or_else(|| new_style.clone())
            }
        } else {
            // No transitions — apply directly (current behavior)
            animated_style.take().unwrap_or_else(|| new_style.clone())
        };
        self.assign_shared_style(node_id, assigned_style);
    }
}
