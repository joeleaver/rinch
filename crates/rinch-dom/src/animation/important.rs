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
//! (Chrome 159). [`Animations::held_by_important`] names those properties.

use style::shared_lock::{SharedRwLockReadGuard, StylesheetGuards};

use crate::node::{Animations, NodeTree, RawNodeId};
use crate::transition::TransitionProperty;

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

impl Animations {
    /// The properties of `node_id` that an animation has a value for at
    /// `now_ms` and an `!important` declaration holds: neither the animation
    /// nor a running transition of one is shown.
    pub(crate) fn held_by_important(
        &self,
        node_id: RawNodeId,
        now_ms: f64,
    ) -> Vec<TransitionProperty> {
        let mut held = Vec::new();
        for a in self.active_animations.get(&node_id).into_iter().flatten() {
            if !a.overridden.is_empty() && matches!(a.values_at(now_ms), AnimationResult::Values(_))
            {
                held.extend(&a.overridden);
            }
        }
        held
    }

    /// Whether an animation of `node_id`, one that is over included, sets a
    /// property that an `!important` declaration held at its last cascade.
    pub(crate) fn any_overridden(&self, node_id: RawNodeId) -> bool {
        [&self.active_animations, &self.finished_animations]
            .into_iter()
            .filter_map(|of| of.get(&node_id))
            .flatten()
            .any(|a| !a.overridden.is_empty())
    }
}
