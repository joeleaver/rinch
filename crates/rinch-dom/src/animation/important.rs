//! An element's own `!important` declarations over its animations (#3958).
//!
//! In the cascade an `!important` declaration, whichever origin it comes
//! from, wins over an animation. rinch writes most samples straight into
//! `ComputedStyle`, past Stylo's cascade, so each cascade of an animated node
//! asks Stylo which properties its `!important` rules hold
//! ([`important_properties`]) and keeps the ones an animation sets in
//! [`ActiveAnimation::overridden`]. The animation runs as before, and
//! [`ActiveAnimation::values_at`] still answers every value it has; what
//! writes, inherits or draws samples reads
//! [`ActiveAnimation::applied_values_at`], which leaves those out.
//!
//! A transition of such a property stays hidden while the animation has a
//! value for it, as under any animation, and the element shows its own value
//! (Chrome 159). [`Animations::held_by_important`] names those properties, and
//! is the one place that decides between a transition and the element's own
//! value. Only a cascade can write the own value back, so a tick on which the
//! answer is no longer the last cascade's (a delay ended) restyles the node:
//! [`Animations::transition_sources_changed`].

use std::collections::HashMap;

use style::shared_lock::{SharedRwLockReadGuard, StylesheetGuards};

use crate::node::{Animations, NodeTree, RawNodeId};
use crate::transition::{ActiveTransition, TransitionProperty};

use super::types::{ActiveAnimation, AnimationResult};

/// The properties `node_id`'s last cascade took from an `!important`
/// declaration, a logical one as the side it is on this element.
///
/// Read from the rules alone: a node cascaded with samples keeps that style
/// in `Node::base_style`. The important levels are the first of the rule
/// chain, so a node without any pays for one look at it.
pub(super) fn important_properties(
    tree: &NodeTree,
    node_id: RawNodeId,
    guard: &SharedRwLockReadGuard,
) -> Vec<TransitionProperty> {
    let Some(node) = tree.get(node_id) else {
        return Vec::new();
    };
    let data = node.stylo_element_data.borrow();
    let style = match &node.base_style {
        Some(base) => Some(&base.style),
        None => data.as_ref().and_then(|d| d.styles.get_primary()),
    };
    let Some(style) = style else {
        return Vec::new();
    };
    let Some(rules) = style.rules.as_ref() else {
        return Vec::new();
    };
    // Its second half says whether a custom property is among them; rinch
    // animates none.
    let (longhands, _) = rules.get_properties_overriding_animations(&StylesheetGuards::same(guard));
    longhands
        .iter()
        .filter_map(|l| TransitionProperty::from_css_name(l.to_physical(style.writing_mode).name()))
        .collect()
}

impl ActiveAnimation {
    /// Take from `important` the properties this animation sets.
    pub(super) fn set_overridden(&mut self, important: &[TransitionProperty]) {
        self.overridden = important
            .iter()
            .copied()
            .filter(|&p| self.animates(p))
            .collect();
    }

    /// Whether the element's own `!important` value of `property` wins over
    /// this animation's.
    pub(crate) fn is_overridden(&self, property: TransitionProperty) -> bool {
        self.overridden.contains(&property)
    }

    /// [`Self::values_at`], without the properties the element's own
    /// `!important` declarations hold: what the animation changes on it.
    pub(crate) fn applied_values_at(&self, current_time_ms: f64) -> AnimationResult {
        match self.values_at(current_time_ms) {
            AnimationResult::Values(mut values) if !self.overridden.is_empty() => {
                values.retain(|(p, _)| !self.is_overridden(*p));
                AnimationResult::Values(values)
            }
            result => result,
        }
    }

    /// Whether it has a value at `now_ms` for a property that an `!important`
    /// declaration holds, and so hides a transition of it.
    pub(crate) fn hides_transitions(&self, now_ms: f64) -> bool {
        !self.overridden.is_empty() && matches!(self.values_at(now_ms), AnimationResult::Values(_))
    }

    /// Whether this animation changes, on its element, a property `pred`
    /// holds for: [`Self::animates_any`] of the ones not overridden.
    pub(crate) fn applies_any(&self, mut pred: impl FnMut(TransitionProperty) -> bool) -> bool {
        self.animates_any(|p| !self.is_overridden(p) && pred(p))
    }

    /// Whether this animation changes `property` on its element.
    pub(crate) fn applies(&self, property: TransitionProperty) -> bool {
        self.applies_any(|p| p == property)
    }
}

/// The transitions a tick does not write, by node
/// ([`Animations::all_hidden_transitions`]).
pub(crate) struct HiddenTransitions(HashMap<RawNodeId, Vec<TransitionProperty>>);

impl HiddenTransitions {
    /// The properties of `node_id`'s `running` transitions that show.
    pub(crate) fn shown<'a>(
        &'a self,
        node_id: RawNodeId,
        running: &'a HashMap<TransitionProperty, ActiveTransition>,
    ) -> impl Iterator<Item = TransitionProperty> + 'a {
        let hidden = self.0.get(&node_id).map_or(&[][..], Vec::as_slice);
        running.keys().copied().filter(|p| !hidden.contains(p))
    }
}

impl Animations {
    /// The properties of `node_id` that an animation has a value for at
    /// `now_ms` and an `!important` declaration holds: neither the animation
    /// nor a running transition of one is shown.
    pub(crate) fn held_by_important(
        &self,
        node_id: RawNodeId,
        now_ms: f64,
    ) -> Vec<TransitionProperty> {
        self.overriding(node_id)
            .filter(|a| a.hides_transitions(now_ms))
            .flat_map(|a| a.overridden.iter().copied())
            .collect()
    }

    /// The properties of [`Self::held_by_important`] at `node_id`'s last
    /// cascade: those whose own value it shows already.
    pub(crate) fn held_at_last_cascade(&self, node_id: RawNodeId) -> Vec<TransitionProperty> {
        self.overriding(node_id)
            .filter(|a| a.hid_transitions)
            .flat_map(|a| a.overridden.iter().copied())
            .collect()
    }

    /// The properties of `node_id`'s running transitions that a tick at
    /// `now_ms` leaves alone: an animation has a value for them, so the
    /// transition runs on unseen (#3971).
    ///
    /// Not one that ends at `now_ms`, held by `!important`, whose node was
    /// last cascaded before the animation hid it: the node still shows a
    /// sample, and the end value is the own value it is about to be given.
    pub(crate) fn hidden_transitions(
        &self,
        node_id: RawNodeId,
        now_ms: f64,
    ) -> Vec<TransitionProperty> {
        let (Some(running), Some(anims)) = (
            self.active_transitions.get(&node_id),
            self.active_animations.get(&node_id),
        ) else {
            return Vec::new();
        };
        let mut hidden = Vec::new();
        for anim in anims {
            if !running.keys().any(|&p| anim.animates(p)) {
                continue;
            }
            if let AnimationResult::Values(values) = anim.values_at(now_ms) {
                hidden.extend(
                    values
                        .iter()
                        .map(|(p, _)| *p)
                        .filter(|p| running.contains_key(p)),
                );
            }
        }
        if hidden.iter().any(|p| running[p].is_complete(now_ms)) {
            let held = self.held_by_important(node_id, now_ms);
            let shows_own = self.held_at_last_cascade(node_id);
            hidden.retain(|p| {
                !running[p].is_complete(now_ms) || !held.contains(p) || shows_own.contains(p)
            });
        }
        hidden
    }

    /// [`Self::hidden_transitions`] of every node that has some.
    pub(crate) fn all_hidden_transitions(&self, now_ms: f64) -> HiddenTransitions {
        let mut all = HashMap::new();
        if !self.active_animations.is_empty() {
            for &id in self.active_transitions.keys() {
                let hidden = self.hidden_transitions(id, now_ms);
                if !hidden.is_empty() {
                    all.insert(id, hidden);
                }
            }
        }
        HiddenTransitions(all)
    }

    /// Make the next tick due at `now_ms` if `node_id` has a running
    /// transition that shows: until this cascade an animation may have hidden
    /// it, and the last tick then looked no further than its end (#3971).
    pub(crate) fn wake_for_shown_transitions(&mut self, node_id: RawNodeId, now_ms: f64) {
        let Some(running) = self.active_transitions.get(&node_id) else {
            return;
        };
        let hidden = self.hidden_transitions(node_id, now_ms);
        if running.keys().any(|p| !hidden.contains(p)) {
            let due = self.transitions_due_ms.map_or(now_ms, |t| t.min(now_ms));
            self.transitions_due_ms = Some(due);
        }
    }

    /// The nodes with a running transition that an animation hides at
    /// `now_ms` and did not at the node's last cascade, or the other way
    /// round. Each is owed a cascade, which writes the value now shown to all
    /// that reads it.
    pub(crate) fn transition_sources_changed(&self, now_ms: f64) -> Vec<RawNodeId> {
        if self.active_animations.is_empty() {
            return Vec::new();
        }
        let changed = |id: RawNodeId, running: &HashMap<TransitionProperty, ActiveTransition>| {
            self.overriding(id).any(|a| {
                a.hides_transitions(now_ms) != a.hid_transitions
                    && a.overridden.iter().any(|p| running.contains_key(p))
            })
        };
        self.active_transitions
            .iter()
            .filter(|&(&id, running)| changed(id, running))
            .map(|(&id, _)| id)
            .collect()
    }

    /// When, after `now_ms`, an animation of `node_id` that hides none of its
    /// transitions yet has its first value and does: the end of its delay.
    pub(crate) fn next_hiding_ms(&self, node_id: RawNodeId, now_ms: f64) -> Option<f64> {
        self.overriding(node_id)
            .filter(|a| !a.is_paused() && !a.pending)
            .map(|a| a.start_time_ms + a.delay_ms)
            .filter(|&begin| begin > now_ms)
            .reduce(f64::min)
    }

    /// `node_id`'s animations that set a property an `!important` declaration
    /// holds.
    fn overriding(&self, node_id: RawNodeId) -> impl Iterator<Item = &ActiveAnimation> {
        let of_node = self.active_animations.get(&node_id);
        let all = of_node.into_iter().flatten();
        all.filter(|a| !a.overridden.is_empty())
    }

    /// Whether `node_id` has an animation, one that is over included.
    pub(crate) fn has_animation(&self, node_id: RawNodeId) -> bool {
        self.active_animations.contains_key(&node_id)
            || self.finished_animations.contains_key(&node_id)
    }
}
