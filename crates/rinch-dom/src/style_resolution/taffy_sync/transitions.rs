//! A restyled node's transitions (css-transitions-1), and the assignment of
//! its new style.

use std::collections::HashMap;

use servo_arc::Arc as ServoArc;

use style::properties::ComputedValues;

use crate::RinchDocument;
use crate::computed_style::ComputedStyle;
use crate::computed_style::DisplayValue;
use crate::node::RawNodeId;
use crate::style_resolution::BeforeChange;
use crate::style_resolution::child_cascade::{ChildCascade, child_cascade};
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
///
/// `unchanged` names those of which `new_style` has a sample from above, which
/// turns no transition (`after_change`).
pub(super) fn add_retargeted(
    running: &HashMap<TransitionProperty, ActiveTransition>,
    new_style: &ComputedStyle,
    unchanged: impl Fn(TransitionProperty) -> bool,
    diffs: &mut Vec<PropertyChange>,
) {
    let asked = |p: &TransitionProperty| !unchanged(*p) && !diffs.iter().any(|d| d.property == *p);
    let mut ends: Option<ComputedStyle> = None;
    for (prop, transition) in running.iter().filter(|(p, _)| asked(p)) {
        let ends = ends.get_or_insert_with(|| new_style.clone());
        apply_value_to_style(ends, *prop, &transition.to);
    }
    let Some(ends) = ends else {
        return;
    };
    let moved: Vec<PropertyChange> = diff_animatable(&ends, new_style)
        .into_iter()
        .filter(|d| running.contains_key(&d.property) && asked(&d.property))
        .collect();
    diffs.extend(moved);
}

/// Write each `running` transition's value at `now` into `style`.
fn apply_running(
    running: &HashMap<TransitionProperty, ActiveTransition>,
    now: f64,
    style: &mut ComputedStyle,
) {
    for (prop, transition) in running {
        if let Some(value) = transition.value_at(now) {
            apply_value_to_style(style, *prop, &value);
        }
    }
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
        // What the rules gave a node cascaded with samples before this
        // cascade: `computed_style` holds lengths at its animated `font-size`,
        // which `new_style`, the rules' style, does not (#3919). A sync that
        // follows no cascade finds it unchanged.
        let before_change = if self.tree.animations.before_change.is_empty() {
            None
        } else {
            self.tree.animations.before_change.remove(&node_id)
        }
        .unwrap_or_else(|| {
            let base = self.tree.nodes[node_id].base_style.as_ref()?;
            Some(BeforeChange::from(&**base))
        });
        self.note_sampled(node_id, before_change.as_ref(), pass);
        let sampled = before_change.is_some() || animated_style.is_some();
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
        // An ancestor's animated one is read the same way (#3971), but for a
        // sample of this pass, which only the hand-down brings.
        if (!self.tree.animations.active_transitions.is_empty()
            || !self.tree.animations.visibility_animated.is_empty())
            && crate::transition::find_matching_spec(
                self.tree.nodes[node_id].transition_specs(),
                TransitionProperty::Visibility,
            )
            .is_some()
            && crate::transition::visibility_is_inherited(&self.tree, node_id)
            && let Some(held) = crate::transition::animated_inherited_visibility(
                &self.tree,
                node_id,
                current_time_ms,
                &pass.visibility_sampled,
            )
            && held != new_style.visibility
        {
            new_style.visibility = held;
        }
        if let Some(a) = animated_style.as_mut() {
            a.visibility = new_style.visibility;
        }

        // What a sample from above counts as.
        let from_above = self.what_comes_from_above(node_id, new_style, pass);
        self.set_transition_ends(node_id, new_style, &from_above);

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
                // the exact value, which the retarget arm handles. Where an
                // animation gives the node its `visibility`, that is not
                // the transition's current value, and `retarget_uncovered`
                // decides once the transition shows.
                let current = self.tree.nodes[node_id].computed_style.visibility;
                let animations = &self.tree.animations;
                let animated = animations
                    .animated_visibility(node_id, current_time_ms)
                    .is_some();
                if let Some(map) = self.tree.animations.active_transitions.get_mut(&node_id)
                    && let Some(t) = map.get(&TransitionProperty::Visibility)
                    && current == new_style.visibility
                    && !animated
                    && t.ends_at.is_none()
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
        let node_has_been_styled =
            self.tree.nodes[node_id].has_been_styled && !self.tree.nodes[node_id].styled_unrendered;
        let compares = self.tree.animations.transitions_enabled
            && node_has_been_styled
            && !self.tree.nodes[node_id].transition_specs().is_empty();
        let before = match before_change {
            Some(base) if compares => Some(self.before_change_style(
                node_id,
                &base.style,
                computed_values,
                new_style,
                pass,
            )),
            _ => None,
        };
        let mut leave_at = Vec::new();
        // The style the node is assigned, shared with any node whose style
        // is equal once it is final (`style_sharing`).
        let mut assigned_style = if compares {
            let shown;
            let old_style = match &before {
                Some(before) => before,
                None => {
                    shown = self.tree.nodes[node_id].computed_style.clone();
                    &*shown
                }
            };
            let (mut diffs, parted) =
                self.transition_changes(node_id, old_style, new_style, &from_above);
            leave_at = parted;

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
                let specs_clone: Vec<TransitionSpec> =
                    self.tree.nodes[node_id].transition_specs().to_vec();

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
                // The nodes below come later in this pass.
                if pass.transition_handed_down == Some(false)
                    && self.tree.hands_transition_down(node_id)
                {
                    pass.transition_handed_down = Some(true);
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
        self.leave_at(node_id, leave_at);
        // A transition that goes on where nothing changed is not among the
        // `transitioning` above, and the style assigned beside samples is not
        // the one compared: its lengths are at the animated `font-size`. Nor
        // is one that an animation hid until this cascade, behind its own
        // samples or an `!important` value (#3958): the style compared says
        // nothing of it. `sync_animations` hides it again if one still does.
        // Nor is one held above.
        if let Some(running) = self.tree.animations.active_transitions.get(&node_id)
            && (sampled || from_above.any() || self.tree.animations.has_animation(node_id))
            && Self::is_rendered_for_transition(
                &self.tree,
                node_id,
                old_display,
                new_style.display,
                &pass.was_hidden,
            )
        {
            apply_running(running, current_time_ms, &mut assigned_style);
        }
        self.assign_shared_style(node_id, assigned_style);
    }

    /// Send `node_id`'s running transitions that no animation hides any more
    /// to its own values in `new_style`, and show where that puts them.
    /// Answers whether one changes how text is measured.
    ///
    /// A change of the own value under an animation retargets nothing: the
    /// animation decides the value before and after it (#2059). Once this
    /// cascade has taken the animation away, or back into its delay, the
    /// transition shows, still on its way to the value given up, and it
    /// would end there for good (#3958). Turning it on this frame is rinch's
    /// choice. css-transitions-1 §3 compares the end value with an
    /// after-change style that still has the animations of before the change,
    /// so it does not ask here; Chrome 159 turns the transition at the
    /// element's next style change.
    pub(super) fn retarget_uncovered(
        &mut self,
        node_id: RawNodeId,
        new_style: &ComputedStyle,
        current_time_ms: f64,
    ) -> bool {
        let animations = &mut self.tree.animations;
        let Some(running) = animations.active_transitions.get_mut(&node_id) else {
            return false;
        };
        let mut changes = Vec::new();
        let from_above = |p| running.get(&p).is_some_and(|t| t.ends_at.is_some());
        add_retargeted(running, new_style, from_above, &mut changes);
        if let Some(anims) = animations.active_animations.get(&node_id) {
            changes.retain(|c| {
                !anims.iter().any(|a| {
                    a.animates(c.property)
                        && matches!(
                            a.values_at(current_time_ms),
                            crate::animation::AnimationResult::Values(_)
                        )
                })
            });
        }
        if changes.is_empty() {
            return false;
        }
        let specs = self.tree.nodes[node_id].transition_specs();
        let goes_on = start_transitions(running, specs, &changes, current_time_ms);
        // Its value now is not the one shown where the new `transition-delay`
        // is negative: it starts part of the way along.
        let turned: Vec<(TransitionProperty, AnimatableValue)> = goes_on
            .iter()
            .filter_map(|p| Some((*p, running.get(p)?.value_at(current_time_ms)?)))
            .collect();
        if running.is_empty() {
            animations.active_transitions.remove(&node_id);
        }
        let cancelled: Vec<TransitionProperty> = changes
            .iter()
            .map(|c| c.property)
            .filter(|p| !goes_on.contains(p))
            .collect();
        if !cancelled.is_empty() {
            self.show_own_values(node_id, &cancelled);
        }
        for (p, value) in &turned {
            let style = self.tree.nodes[node_id].computed_style.make_mut();
            apply_value_to_style(style, *p, value);
        }
        changes.iter().any(|c| c.property.changes_text_measure())
    }

    /// The before-change style (css-transitions-1 §3) of a node cascaded with
    /// samples: `base`, what the rules gave it then, with its running
    /// transitions at their current values. Its animations are in neither
    /// this nor `new_style`: a length they move through `font-size` starts no
    /// transition, and one that starts runs between the lengths the rules
    /// give, as in Chrome 159 (#3919).
    fn before_change_style(
        &mut self,
        node_id: RawNodeId,
        base: &ComputedValues,
        computed_values: &ComputedValues,
        new_style: &ComputedStyle,
        pass: &TaffySyncPass,
    ) -> ComputedStyle {
        // Most frames of an animation change no rule, and the conversion is
        // the dear part.
        let mut before = match child_cascade(Some(base), computed_values) {
            ChildCascade::Skip => new_style.clone(),
            _ => self.animated_style(node_id, base),
        };
        // An inheriting node shows its parent's animated one (#759), which
        // `new_style` has been given above.
        before.visibility = self.tree.nodes[node_id].computed_style.visibility;
        if let Some(running) = self.tree.animations.active_transitions.get(&node_id) {
            apply_running(running, pass.current_time_ms, &mut before);
        }
        before
    }
}
