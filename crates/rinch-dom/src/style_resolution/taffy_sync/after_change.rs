//! The style a restyled node's transitions compare against, where what the
//! node inherits is a sample: css-transitions-1 §3's **after-change style**.
//!
//! CSS inherits animated values, so while an animation or a transition above
//! a node runs, the node's cascaded style holds a sample of it. That is what
//! the node shows, and not what its own transitions are about: §3 compares
//! styles in which nothing above is on its way. So the two are kept apart
//! here, and the rest of `transitions` never sees a sample from above as a
//! target (#3971, #3984):
//!
//! - **An animation above** ([`FromAbove`]'s [`Reference::Shown`]): its
//!   progress is no change. The property counts as unchanged; one of the
//!   node's transitions that runs goes on to where it was going, at its pace.
//! - **A transition above** ([`Reference::Value`]): the value is the one that
//!   transition ends at. So a node that transitions the same property heads
//!   there once, and not to each frame's sample. As in Chrome 159 it sets out
//!   on the first frame the transition above has moved in.
//! - **What the node works out from such a value** (a `currentcolor` border,
//!   an `em` width) follows the same reference: the node's rules are cascaded
//!   with those values in place of the samples
//!   ([`RinchDocument::cascade_with_inherited`]). Only where a property of
//!   that kind is in question; a frame that brings nothing but samples whose
//!   transitions are under way costs no more than an ordinary restyle.
//! - **A `currentcolor` of a colour the node does not transition** is what the
//!   sample is on each frame, also as a transition's target
//!   ([`RinchDocument::follow_colour`]).
//!
//! When a transition of the node is over, it shows what it inherits then
//! (`ActiveTransition::ends_at`).
//!
//! One thing follows the samples, as in Chrome: an `em` length on a node that
//! does not transition the `font-size` it inherits turns to a new target on
//! each frame of a `font-size` *transition* above, and so does a `font-size`
//! in `em`.
//!
//! `color`, `font-size` and SVG's paint properties reach a descendant through
//! the cascade (`animated_cascade`). `visibility` has a hand-down of its own,
//! with the same rule for animations
//! (`transition::propagate_inherited_visibility`).

use crate::RinchDocument;
use crate::animation::visible::presented;
use crate::computed_style::ComputedStyle;
use crate::node::{NodeTree, RawNodeId};
use crate::style_resolution::BeforeChange;
use crate::style_resolution::child_cascade::{ChildCascade, child_cascade};
use crate::transition::{
    AnimatableValue, PropertyChange, TransitionProperty, TransitionSpec, apply_value_to_style,
    diff_animatable, find_matching_spec, follows_parent, is_inherited,
};

use super::TaffySyncPass;
use super::transitions::add_retargeted;

/// A node whose style on this pass, or before it, has samples of its own.
pub(super) struct Sampled {
    node: RawNodeId,
    /// What its animations have a sample of.
    properties: Vec<TransitionProperty>,
    /// What its transitions have one of, or had before this pass.
    transitions: Vec<TransitionProperty>,
    /// Whether the rules' part of its style is as before for its children.
    same_rules: bool,
    /// Whether nothing but samples from further up reached it
    /// ([`FromAbove::Samples`]).
    from_above: bool,
}

/// What of a node's change on this pass is the progress of an animation or
/// transition above it.
pub(super) enum FromAbove {
    Nothing,
    /// All of it, and the node's own transitions are on their way already:
    /// none starts or turns.
    Samples,
    /// These properties, on a node with other reasons to be restyled, or with
    /// a transition to start or to turn.
    Of(Vec<(TransitionProperty, Reference)>),
}

/// What an inherited sample counts as in the after-change style.
#[derive(Clone)]
pub(super) enum Reference {
    /// What the node had before, or where its own transition of the property
    /// goes: no change.
    Shown,
    /// This, the end of the transition it is a sample of.
    Value(AnimatableValue),
}

/// A transition of an inherited property, as its node hands it down.
enum HandedDown<'a> {
    /// It shows, on its way here; and whether it has moved from its start.
    To(&'a AnimatableValue, bool),
    /// An animation of the node hides it. On the pass that starts that one,
    /// what was inherited still is the transition's sample.
    Hidden,
}

impl FromAbove {
    pub(super) fn any(&self) -> bool {
        !matches!(self, Self::Nothing)
    }

    fn holds(&self, property: TransitionProperty) -> bool {
        match self {
            Self::Nothing => false,
            Self::Samples => true,
            Self::Of(properties) => properties.iter().any(|(p, _)| *p == property),
        }
    }
}

/// Whether what `property` is decides others that `diff_animatable` compares:
/// `currentcolor` ones, `em` ones.
fn has_dependents(property: TransitionProperty) -> bool {
    matches!(
        property,
        TransitionProperty::Color | TransitionProperty::FontSize
    )
}

/// The properties whose `currentcolor` is the colour of the moment, also as
/// the target of a transition: as in Chrome, one that goes to `currentcolor`
/// while the inherited colour moves goes to where that is on each frame.
const FOLLOWS_COLOUR: [TransitionProperty; 5] = [
    TransitionProperty::BackgroundColor,
    TransitionProperty::BorderTopColor,
    TransitionProperty::BorderRightColor,
    TransitionProperty::BorderBottomColor,
    TransitionProperty::BorderLeftColor,
];

fn follows_colour(property: TransitionProperty) -> bool {
    FOLLOWS_COLOUR.contains(&property)
}

impl NodeTree {
    /// Whether a running transition on `node_id` is of a property that its
    /// element children inherit through the cascade.
    pub(super) fn hands_transition_down(&self, node_id: RawNodeId) -> bool {
        self.animations
            .active_transitions
            .get(&node_id)
            .is_some_and(|running| running.keys().any(|p| p.inherits_by_cascade()))
            && self.nodes.contains(node_id)
            && self.colour_reaches_children(node_id)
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
            for (p, _) in &base.samples.transitions {
                if !transitions.contains(p) {
                    transitions.push(*p);
                }
            }
            properties.extend(base.samples.animations.iter().map(|(p, _)| *p));
        }
        if properties.is_empty() && transitions.is_empty() {
            return;
        }
        let same_rules = match (before, base) {
            (Some(before), Some(base)) => {
                child_cascade(Some(&before.style), &base.style) < ChildCascade::Cascade
            }
            _ => self.tree.animations.recascaded.contains(&node_id),
        };
        pass.sampled.push(Sampled {
            node: node_id,
            properties,
            transitions,
            same_rules,
            from_above: false,
        });
    }

    /// The running transition of `property` on `node_id`, as it hands it down.
    /// `None` where there is none, or the node's own `!important` value shows.
    fn transition_handed_down(
        &self,
        node_id: RawNodeId,
        property: TransitionProperty,
        now: f64,
    ) -> Option<HandedDown<'_>> {
        let animations = &self.tree.animations;
        let t = animations
            .active_transitions
            .get(&node_id)?
            .get(&property)?;
        if animations
            .hidden_transitions(node_id, now)
            .contains(&property)
        {
            let important = animations.held_by_important(node_id, now);
            return (!important.contains(&property)).then_some(HandedDown::Hidden);
        }
        let moved = t
            .value_at(now)
            .is_some_and(|v| !v.same_computed_value(&t.from));
        Some(HandedDown::To(&t.to, moved))
    }

    /// What of `node_id`'s change on this pass comes from the samples of the
    /// nodes above it. Nothing is asked while no such node is there, or of a
    /// node that declares no `transition`.
    pub(super) fn what_comes_from_above(
        &self,
        node_id: RawNodeId,
        new_style: &ComputedStyle,
        pass: &mut TaffySyncPass,
    ) -> FromAbove {
        if self.tree.nodes[node_id].transition_specs().is_empty() {
            return FromAbove::Nothing;
        }
        let handed_down = *pass.transition_handed_down.get_or_insert_with(|| {
            let running = &self.tree.animations.active_transitions;
            running
                .keys()
                .any(|&id| self.tree.hands_transition_down(id))
        });
        if pass.sampled.is_empty() && !handed_down {
            return FromAbove::Nothing;
        }
        if self.only_samples_reach(node_id, new_style, pass) {
            // Its own entry, if it has samples too, is the last one.
            if let Some(own) = pass.sampled.last_mut().filter(|s| s.node == node_id) {
                own.from_above = true;
            }
            return FromAbove::Samples;
        }
        let of = self.sampled_properties(node_id, pass);
        if of.is_empty() {
            FromAbove::Nothing
        } else {
            FromAbove::Of(of)
        }
    }

    /// Whether nothing but samples reached `node_id` and none of them asks
    /// its transitions for anything ([`FromAbove::Samples`]).
    fn only_samples_reach(
        &self,
        node_id: RawNodeId,
        new_style: &ComputedStyle,
        pass: &TaffySyncPass,
    ) -> bool {
        let animations = &self.tree.animations;
        let specs = self.tree.nodes[node_id].transition_specs();
        let own = animations.active_transitions.get(&node_id);
        // What a transition between here and `node_id` decides.
        let mut taken: Vec<TransitionProperty> = Vec::new();
        let mut cur = node_id;
        while animations.recascaded.contains(&cur) {
            let Some(parent) = self.tree.nodes[cur].parent else {
                return false;
            };
            if let Some(above) = pass.sampled.iter().rev().find(|s| s.node == parent) {
                for &p in &above.transitions {
                    if taken.contains(&p) {
                        continue;
                    }
                    taken.push(p);
                    if find_matching_spec(specs, p).is_none() {
                        // Its `em` lengths follow a `font-size` sample.
                        if p == TransitionProperty::FontSize {
                            return false;
                        }
                        continue;
                    }
                    let own = own.and_then(|m| m.get(&p));
                    let on_its_way =
                        match self.transition_handed_down(parent, p, pass.current_time_ms) {
                            Some(HandedDown::Hidden) => true,
                            Some(HandedDown::To(to, moved)) => match own {
                                Some(own) => own.to.same_computed_value(to),
                                None => !moved,
                            },
                            None => own.is_some_and(|own| {
                                presented(new_style, p)
                                    .is_some_and(|v| own.to.same_computed_value(&v))
                            }),
                        };
                    if !on_its_way {
                        return false;
                    }
                }
                if above.same_rules {
                    return true;
                }
                if !above.from_above {
                    return false;
                }
            }
            cur = parent;
        }
        false
    }

    /// The properties `node_id` inherits a sample of, each with what it
    /// counts as ([`FromAbove::Of`]).
    fn sampled_properties(
        &self,
        node_id: RawNodeId,
        pass: &TaffySyncPass,
    ) -> Vec<(TransitionProperty, Reference)> {
        let animations = &self.tree.animations;
        let now = pass.current_time_ms;
        let specs = self.tree.nodes[node_id].transition_specs();
        let own = animations.active_transitions.get(&node_id);
        let handed_down = pass.transition_handed_down == Some(true);
        let mut of: Vec<(TransitionProperty, Reference)> = Vec::new();
        // The nodes from `node_id` up. Any of them may declare a property
        // itself, one that this pass brought only inherited values too.
        let mut path = Vec::new();
        // What a transition between them and `node_id` decides.
        let mut taken: Vec<TransitionProperty> = Vec::new();
        let mut cur = node_id;
        loop {
            path.push(cur);
            let parent = self.tree.nodes[cur].parent;
            let Some(parent) = parent.filter(|&p| self.tree.nodes.contains(p)) else {
                break;
            };
            let inherited = |p| path.iter().all(|&id| is_inherited(&self.tree, id, p));
            // Under an animation a `2em` that the rules gave before too moves
            // as the sample does, and is no more a change than that one.
            let follows = |p| {
                path.iter().all(|&id| {
                    is_inherited(&self.tree, id, p)
                        || (animations.recascaded.contains(&id)
                            && follows_parent(&self.tree, id, p))
                })
            };
            let above = pass.sampled.iter().rev().find(|s| s.node == parent);
            if let Some(above) = above {
                for &p in &above.properties {
                    if !taken.contains(&p) && follows(p) {
                        of.push((p, Reference::Shown));
                    }
                }
            }
            // Those that run, and those that ended before this pass.
            let running = handed_down
                .then(|| animations.active_transitions.get(&parent))
                .flatten();
            let of_transitions = running
                .into_iter()
                .flat_map(|m| m.keys().copied().filter(|p| p.inherits_by_cascade()))
                .chain(
                    above
                        .into_iter()
                        .flat_map(|a| a.transitions.iter().copied()),
                );
            for p in of_transitions.collect::<Vec<_>>() {
                if taken.contains(&p) || of.iter().any(|(q, _)| *q == p) {
                    continue;
                }
                taken.push(p);
                let reference = if find_matching_spec(specs, p).is_none() {
                    // A `currentcolor` is the same value whatever the colour.
                    (p == TransitionProperty::Color).then_some(Reference::Shown)
                } else {
                    let own_runs = own.is_some_and(|m| m.contains_key(&p));
                    self.transition_handed_down(parent, p, now)
                        .map(|down| match down {
                            HandedDown::To(to, moved) if own_runs || moved => {
                                Reference::Value(to.clone())
                            }
                            _ => Reference::Shown,
                        })
                };
                if let Some(reference) = reference
                    && inherited(p)
                {
                    of.push((p, reference));
                }
            }
            cur = parent;
        }
        of
    }

    /// Say where each running transition of `node_id` leaves it: at the
    /// sample in `new_style` for a property that is one, else at the
    /// transition's own end. One that goes to a sample's `currentcolor`
    /// ([`follows_colour`]) goes to the new sample from here.
    pub(super) fn set_transition_ends(
        &mut self,
        node_id: RawNodeId,
        new_style: &ComputedStyle,
        from_above: &FromAbove,
    ) {
        let animations = &mut self.tree.animations;
        if animations.active_transitions.is_empty() {
            return;
        }
        let Some(running) = animations.active_transitions.get_mut(&node_id) else {
            return;
        };
        let own_colour = running.contains_key(&TransitionProperty::Color);
        for (&property, transition) in running {
            if matches!(from_above, FromAbove::Samples) && !own_colour && follows_colour(property) {
                transition.ends_at = None;
                if let Some(value) = presented(new_style, property) {
                    transition.to = value;
                }
                continue;
            }
            transition.ends_at = from_above
                .holds(property)
                .then(|| presented(new_style, property))
                .flatten();
        }
    }

    /// `node_id`'s after-change style where `new_style`, what it was cascaded
    /// to, has samples from above: `of`, each at what it counts as, and what
    /// the node works out from them. `old_style` is its before-change style.
    fn after_change_style(
        &mut self,
        node_id: RawNodeId,
        old_style: &ComputedStyle,
        new_style: &ComputedStyle,
        of: &[(TransitionProperty, Reference)],
    ) -> ComputedStyle {
        let specs: &[TransitionSpec] = self.tree.nodes[node_id].transition_specs();
        let running = self.tree.animations.active_transitions.get(&node_id);
        // `old_style` has a running transition's value of now, which is no
        // value to work out others from.
        let goes_to = |p| Some(running?.get(&p)?.to.clone());
        let values: Vec<(TransitionProperty, AnimatableValue)> = of
            .iter()
            .filter_map(|(p, reference)| match reference {
                Reference::Shown => Some((*p, goes_to(*p).or_else(|| presented(old_style, *p))?)),
                Reference::Value(v) => Some((*p, v.clone())),
            })
            .collect();
        let colour_is_a_sample = goes_to(TransitionProperty::Color).is_none()
            && of
                .iter()
                .any(|(p, r)| *p == TransitionProperty::Color && matches!(r, Reference::Shown));
        let of_values = |p: &TransitionProperty| values.iter().any(|(q, _)| q == p);
        // Whether anything a transition could be about is worked out from
        // them: most lists name the inherited property alone.
        let dependents = values.iter().any(|(p, _)| has_dependents(*p))
            && (running.is_some_and(|m| m.keys().any(|p| !of_values(p)))
                || diff_animatable(old_style, new_style).iter().any(|d| {
                    !of_values(&d.property) && find_matching_spec(specs, d.property).is_some()
                }));
        let mut after = match dependents
            .then(|| self.cascade_with_inherited(node_id, &values))
            .flatten()
        {
            Some(cascaded) => {
                let mut after = self.animated_style(node_id, &cascaded);
                after.visibility = new_style.visibility;
                after
            }
            None => new_style.clone(),
        };
        for (p, value) in &values {
            apply_value_to_style(&mut after, *p, value);
        }
        if colour_is_a_sample {
            self.follow_colour(node_id, old_style, new_style, &mut after);
        }
        after
    }

    /// In `after`, whose `currentcolor` is the sample `node_id` had before,
    /// put the new one where a transition goes to it or is to start. One that
    /// is under way keeps its clock. What shows `currentcolor` already is left
    /// alone, being unchanged.
    fn follow_colour(
        &mut self,
        node_id: RawNodeId,
        old_style: &ComputedStyle,
        new_style: &ComputedStyle,
        after: &mut ComputedStyle,
    ) {
        let mut running = self.tree.animations.active_transitions.get_mut(&node_id);
        for p in FOLLOWS_COLOUR {
            let (Some(before), Some(now)) = (presented(after, p), presented(new_style, p)) else {
                continue;
            };
            if before.same_computed_value(&now) {
                continue;
            }
            match running.as_mut().and_then(|m| m.get_mut(&p)) {
                Some(t) if t.to.same_computed_value(&before) => t.to = now.clone(),
                Some(_) => {}
                None if presented(old_style, p).is_some_and(|v| v.same_computed_value(&before)) => {
                    continue;
                }
                None => {}
            }
            apply_value_to_style(after, p, &now);
        }
    }

    /// What changed for `node_id`'s transitions: its before-change style
    /// `old_style` against its after-change style, which is `new_style` but
    /// for what comes from above. Second, where the two part and what
    /// `new_style` has there: what a transition of it leaves the node at
    /// ([`Self::leave_at`]).
    pub(super) fn transition_changes(
        &mut self,
        node_id: RawNodeId,
        old_style: &ComputedStyle,
        new_style: &ComputedStyle,
        from_above: &FromAbove,
    ) -> (Vec<PropertyChange>, Vec<PropertyChange>) {
        let after = match from_above {
            FromAbove::Samples => return (Vec::new(), Vec::new()),
            FromAbove::Nothing => None,
            FromAbove::Of(of) => Some(self.after_change_style(node_id, old_style, new_style, of)),
        };
        let parted = after
            .as_ref()
            .map_or_else(Vec::new, |after| diff_animatable(after, new_style));
        let after = after.as_ref().unwrap_or(new_style);
        let mut changes = diff_animatable(old_style, after);
        if let Some(running) = self.tree.animations.active_transitions.get(&node_id) {
            let unchanged = |p| match from_above {
                FromAbove::Of(of) => of
                    .iter()
                    .any(|(q, r)| *q == p && matches!(r, Reference::Shown)),
                _ => false,
            };
            add_retargeted(running, after, unchanged, &mut changes);
        }
        (changes, parted)
    }

    /// Have each transition of `node_id` in `parted` leave it at the value
    /// there. No later cascade need bring it: a node with nothing but text is
    /// not cascaded when its `color` arrives, and its `currentcolor` border
    /// would stay at the target worked out from an older sample.
    pub(super) fn leave_at(&mut self, node_id: RawNodeId, parted: Vec<PropertyChange>) {
        let running = &mut self.tree.animations.active_transitions;
        let Some(running) = running.get_mut(&node_id).filter(|_| !parted.is_empty()) else {
            return;
        };
        for change in parted {
            if let Some(t) = running.get_mut(&change.property) {
                t.ends_at = Some(change.new_value);
            }
        }
    }
}
