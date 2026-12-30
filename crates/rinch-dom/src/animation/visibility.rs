//! `visibility` in `@keyframes` (#3971).
//!
//! `visibility` inherits, and CSS inherits the animated value. A sample is
//! written straight into `ComputedStyle`, past the cascade, so what inherits
//! it is handed it by `transition::propagate_inherited_visibility`, as for a
//! `visibility` transition (#759): by the tick that changes it, and after
//! every cascade, which gives a restyled descendant the rules' value again.
//! [`Animations::visibility_animated`] says from which nodes. It is empty in a
//! document that animates no `visibility`, which then pays one look at it.

use crate::computed_style::VisibilityValue;
use crate::node::{Animations, RawNodeId};
use crate::transition::{AnimatableValue, TransitionProperty};

use super::schedule::merged_values_at;

impl Animations {
    /// Record `node_id` in [`Self::visibility_animated`] if one of its
    /// animations sets `visibility`. Asked where its animations are started
    /// or replaced.
    pub(crate) fn note_visibility_animation(&mut self, node_id: RawNodeId) {
        if self.sets_visibility(node_id) {
            self.visibility_animated.insert(node_id);
        }
    }

    /// Forget the nodes whose animations set no `visibility` any more, once
    /// their own value has been handed down.
    pub(crate) fn prune_visibility_animated(&mut self) {
        let mut nodes = std::mem::take(&mut self.visibility_animated);
        nodes.retain(|&id| self.sets_visibility(id));
        self.visibility_animated = nodes;
    }

    fn sets_visibility(&self, node_id: RawNodeId) -> bool {
        let of_node = self.active_animations.get(&node_id);
        of_node.is_some_and(|anims| {
            let visibility = TransitionProperty::Visibility;
            anims.iter().any(|a| a.animates(visibility))
        })
    }

    /// The `visibility` that `node_id`'s animations give it at `now_ms`.
    /// `None` when none has a value then, or the node's own `!important` one
    /// wins.
    pub(crate) fn animated_visibility(
        &self,
        node_id: RawNodeId,
        now_ms: f64,
    ) -> Option<VisibilityValue> {
        if !self.visibility_animated.contains(&node_id) {
            return None;
        }
        let values = merged_values_at(self.active_animations.get(&node_id)?, now_ms);
        values.into_iter().find_map(|(_, value)| match value {
            AnimatableValue::Visibility(v) => Some(v),
            _ => None,
        })
    }

    /// Give `node_id`'s animations `inherited` as the value of the
    /// `visibility` stops the rule leaves to the element: the value under the
    /// animation is the inherited one, which may itself be animated.
    pub(crate) fn rebase_inherited_visibility(
        &mut self,
        node_id: RawNodeId,
        inherited: VisibilityValue,
    ) {
        let Some(anims) = self.active_animations.get_mut(&node_id) else {
            return;
        };
        let visibility = TransitionProperty::Visibility;
        for stop in anims.iter_mut().flat_map(|a| &mut a.keyframe_stops) {
            if !stop.implicit.contains(&visibility) {
                continue;
            }
            for (p, value) in &mut stop.values {
                if *p == visibility {
                    *value = AnimatableValue::Visibility(inherited);
                }
            }
        }
    }
}
