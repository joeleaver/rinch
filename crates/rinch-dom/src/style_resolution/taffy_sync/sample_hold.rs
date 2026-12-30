//! Which properties of a restyled node changed only because an animation
//! above it moved (#3971).
//!
//! CSS inherits animated values, and css-transitions-1 §3 starts no
//! transition from the progress of an animation. So a sample that reaches a
//! node by inheritance is not a new target: it starts no transition on the
//! node, and one that runs goes on to where it was going, at its pace. When
//! that is over the node shows what it inherits then
//! (`ActiveTransition::ends_at`). A value the rules give, the animation's end
//! or removal among them, starts and turns transitions as ever. All as in
//! Chrome 159.
//!
//! `color`, `font-size` and SVG's paint properties reach a descendant through
//! the cascade (`animated_cascade`), where a sample looks like any other
//! value; this module tells them apart. `visibility` has a hand-down of its
//! own, which knows (`transition::propagate_inherited_visibility`).

use crate::RinchDocument;
use crate::animation::visible::presented;
use crate::computed_style::ComputedStyle;
use crate::node::RawNodeId;
use crate::style_resolution::BeforeChange;
use crate::style_resolution::child_cascade::{ChildCascade, child_cascade};
use crate::transition::{TransitionProperty, is_inherited};

use super::TaffySyncPass;

/// A node whose style on this pass, or before it, has samples of its own.
pub(super) struct Sampled {
    node: RawNodeId,
    /// What its animations have a sample of.
    properties: Vec<TransitionProperty>,
    /// What its transitions have one of, or had before this pass: a new
    /// value for the nodes below it, and not one from further up.
    transitions: Vec<TransitionProperty>,
    /// Whether its animations' samples are all that changed for its children: what they
    /// inherit from its rules is as before.
    only_samples: bool,
}

/// The properties whose change on a node is a sample's.
pub(super) enum SampleHold {
    None,
    /// All: nothing but samples reached the node, and a value it works out
    /// from one (a `currentcolor` border, an `em` width) is one too.
    All,
    /// These, on a node that has other reasons to be restyled.
    Of(Vec<TransitionProperty>),
}

impl SampleHold {
    pub(super) fn any(&self) -> bool {
        !matches!(self, Self::None)
    }

    pub(super) fn holds(&self, property: TransitionProperty) -> bool {
        match self {
            Self::None => false,
            Self::All => true,
            Self::Of(properties) => properties.contains(&property),
        }
    }
}

impl RinchDocument {
    /// Note `node_id` in [`TaffySyncPass::sampled`] if there are samples in
    /// its style. `before` is what it had before this cascade, if it was
    /// cascaded with samples then too.
    pub(super) fn note_sampled(
        &self,
        node_id: RawNodeId,
        before: Option<&BeforeChange>,
        pass: &mut TaffySyncPass,
    ) {
        let base = self.tree.nodes[node_id].base_style.as_deref();
        let mut transitions = before.map_or_else(Vec::new, |b| b.transitions.clone());
        let mut properties = Vec::new();
        if let Some(base) = base {
            transitions.extend(base.samples.transitions.iter().map(|(p, _)| *p));
            properties.extend(base.samples.animations.iter().map(|(p, _)| *p));
        }
        if properties.is_empty() && transitions.is_empty() {
            return;
        }
        let only_samples = transitions.is_empty()
            && match (before, base) {
                (Some(before), Some(base)) => {
                    child_cascade(Some(&before.style), &base.style) < ChildCascade::Cascade
                }
                _ => self.tree.animations.recascaded.contains(&node_id),
            };
        pass.sampled.push(Sampled {
            node: node_id,
            properties,
            transitions,
            only_samples,
        });
    }

    /// What of `node_id`'s change on this pass comes from the samples of the
    /// nodes above it. Nothing is asked while no such node was cascaded, or
    /// of a node that declares no `transition`.
    pub(super) fn sample_hold(&self, node_id: RawNodeId, pass: &TaffySyncPass) -> SampleHold {
        if pass.sampled.is_empty() || self.tree.nodes[node_id].transition_specs().is_empty() {
            return SampleHold::None;
        }
        let mut of = Vec::new();
        // The nodes from `node_id` up that were matched against the rules
        // anew, and may declare a property themselves.
        let mut matched = Vec::new();
        // What a transition between them and `node_id` decides.
        let mut taken: Vec<TransitionProperty> = Vec::new();
        let mut cur = node_id;
        loop {
            if !self.tree.animations.recascaded.contains(&cur) {
                matched.push(cur);
            }
            let parent = self.tree.nodes[cur].parent;
            let Some(parent) = parent.filter(|&p| self.tree.nodes.contains(p)) else {
                break;
            };
            if let Some(above) = pass.sampled.iter().find(|s| s.node == parent) {
                if above.only_samples && matched.is_empty() && taken.is_empty() {
                    return SampleHold::All;
                }
                of.extend(above.properties.iter().copied().filter(|p| {
                    !taken.contains(p) && matched.iter().all(|&id| is_inherited(&self.tree, id, *p))
                }));
                taken.extend(&above.transitions);
            }
            cur = parent;
        }
        if of.is_empty() {
            SampleHold::None
        } else {
            SampleHold::Of(of)
        }
    }

    /// Say where each running transition of `node_id` leaves it: at the
    /// sample in `new_style` for a property that `hold` holds, else at the
    /// transition's own end.
    pub(super) fn set_transition_ends(
        &mut self,
        node_id: RawNodeId,
        new_style: &ComputedStyle,
        hold: &SampleHold,
    ) {
        let animations = &mut self.tree.animations;
        if animations.active_transitions.is_empty() {
            return;
        }
        let Some(running) = animations.active_transitions.get_mut(&node_id) else {
            return;
        };
        for (&property, transition) in running {
            transition.ends_at = hold
                .holds(property)
                .then(|| presented(new_style, property))
                .flatten();
        }
    }
}
