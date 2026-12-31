//! CSS Transitions engine.
//!
//! Handles parsing transition specs from Stylo, detecting property changes,
//! interpolating values over time, and writing intermediate values into ComputedStyle.

mod apply;
mod diff;
pub(crate) mod layout_props;
mod property;
mod tick;
pub mod transform;
pub mod types;
mod value;

pub use apply::apply_value_to_style;
pub use diff::diff_animatable;
#[cfg(test)]
pub(crate) use property::_ALL_ANIMATABLE;
pub use tick::tick_transitions;
pub use transform::{
    Affine, TransformOp, compose, compose_about_origin_z, compose_matrices, interpolate_lists,
};
pub use types::*;

use std::collections::HashMap;

use style::properties::{CSSWideKeyword, PropertyDeclaration, PropertyDeclarationId};

use crate::node::{DirtyFlags, NodeTree, RawNodeId};

/// Find a matching TransitionSpec for a property change.
///
/// The **last** item of `transition-property` that names the property —
/// itself, through a shorthand that contains it, or through `all` — decides
/// its duration, delay and easing (css-transitions-1 §2.1). This used to take
/// the first exact match and fall back to `all`, so `transition: width 1s,
/// all 2s` gave `width` 1s where Chrome gives it 2s, and, once shorthands
/// expanded (#3399), `transition: padding 1s, padding-left 2s` would have
/// given `padding-left` 1s.
pub fn find_matching_spec(
    specs: &[TransitionSpec],
    property: TransitionProperty,
) -> Option<&TransitionSpec> {
    specs
        .iter()
        .rev()
        .find(|spec| spec.property == property || spec.property == TransitionProperty::All)
}

/// Start, retarget, reverse or leave alone a transition for each changed
/// property — css-transitions-1 §3, "Starting of transitions".
///
/// Returns the properties that are transitioning, which is what tells the
/// caller to keep the *interpolated* value rather than the after-change one it
/// has just assigned into `computed_style`. A property whose running transition
/// is left untouched is still on that list: the caller assigns the whole
/// after-change style in the same breath, so dropping the property from it
/// would snap the box to its end value for a frame (#489 needed only one).
///
/// **A running transition whose end value still equals the after-change value
/// is left exactly as it is** (#652). It used to be replaced unconditionally,
/// and since the caller diffs `computed_style` — which holds the interpolated
/// value while a transition runs — against the freshly resolved target, *every*
/// restyle of a transitioning node restarted its transition with a new clock.
/// A declared 150ms animation then ran for as long as restyles kept arriving:
/// measured on one UI Zoo navigation, the `--lg` checkbox's width transition
/// restarted nine times and crawled toward its target instead of arriving.
///
/// §3's *transitionability* precondition, in item 1 and again in item 4.2,
/// is [`AnimatableValue::transitionable`] (#3320): a pair of values that
/// cannot be interpolated (`auto` against a length, SVG `d` paths of
/// different commands, `none` against a colour paint) starts no transition
/// and cancels a running one, so the after-change value stands at once, as
/// browsers do without `transition-behavior: allow-discrete`. Such a pair used
/// to get an `ActiveTransition` that held the before-change value through its
/// whole delay (its fill backwards) and then idled for its duration, writing
/// nothing; a delayed `d` transition kept the old path on screen until the
/// delay ran out. (A length against a percentage interpolates as a `calc()`
/// since #767, and is transitionable.)
///
/// §3 item 3 — cancel a running transition whose property has stopped
/// matching `transition-property` — is done in two places (#693). Here, a
/// changed property with no matching spec is removed from the map; the
/// cascade additionally sweeps the whole running set with
/// [`cancel_unmatched_transitions`] before it gets here, since the item applies
/// whether or not the property changed and a node that stopped declaring any
/// `transition` never reaches this function at all.
pub fn start_transitions(
    active_transitions: &mut HashMap<TransitionProperty, ActiveTransition>,
    specs: &[TransitionSpec],
    changes: &[PropertyChange],
    current_time_ms: f64,
) -> Vec<TransitionProperty> {
    let mut transitioning = Vec::new();

    for change in changes {
        let spec = match find_matching_spec(specs, change.property) {
            Some(s) => s,
            // §3 item 3 (#693): a running transition whose property no longer
            // matches `transition-property` is cancelled, so the after-change
            // value stands. The caller also sweeps the properties that did not
            // change on this restyle ([`cancel_unmatched_transitions`]); this
            // arm keeps a direct caller of this function honest too.
            None => {
                active_transitions.remove(&change.property);
                continue;
            }
        };

        // §3 calls `duration + delay` the *combined duration*. An item of `0s`
        // has none, and a negative `transition-delay` can drive it below zero
        // (`transition: width 150ms linear -200ms`); `extract_from_stylo` keeps
        // both kinds of item, since they still match their property (#3416).
        // The spec then wants no transition at all: item 1 declines to start
        // one, item 4.2 cancels a running one. Both leave the after-change value standing, which is
        // what the property snaps to.
        let combined_duration_ms = spec.duration_ms + spec.delay_ms;

        // Cloned rather than borrowed so the cancelling arms below can remove
        // the entry. One clone per changed property per restyle, of a value
        // `diff_animatable` only ever builds out of scalars.
        let existing = active_transitions.get(&change.property).cloned();

        let started = match existing {
            // §3 item 1: nothing was transitioning this property, so start from
            // the before-change value over the declared duration.
            None if combined_duration_ms <= 0.0 => continue,
            // §3 item 1 again: the two values must be transitionable.
            None if !change.old_value.transitionable(&change.new_value) => continue,
            None => ActiveTransition::starting(
                change.property,
                change.old_value.clone(),
                change.new_value.clone(),
                spec,
                current_time_ms,
            ),

            // §3: a running transition whose end value still equals the
            // after-change value is left alone — same target, same clock.
            Some(ref existing) if existing.to.same_computed_value(&change.new_value) => {
                transitioning.push(change.property);
                continue;
            }

            Some(existing) => {
                let current = existing
                    .value_at(current_time_ms)
                    .unwrap_or_else(|| change.old_value.clone());

                // §3 item 4.1: the running transition has already arrived at
                // the new target, so cancel it and start nothing. Leaving the
                // property off `transitioning` lets the caller's after-change
                // value stand — which is the value the box is already at.
                //
                // §3 item 4.2 is the other cancel: no combined duration left in
                // which to reach the new target, or a current value that is not
                // transitionable with it (#3320).
                if current.same_computed_value(&change.new_value)
                    || combined_duration_ms <= 0.0
                    || !current.transitionable(&change.new_value)
                {
                    active_transitions.remove(&change.property);
                    continue;
                }

                // §3 item 4.3: a reversal — the new target is the value this
                // transition would reverse back to — is shortened in proportion
                // to how far it had got. §3 item 4.4 is everything else: cancel
                // and restart from the current value over the full duration.
                // (4.2 has already taken the zero-combined-duration case, which
                // is the other half of 4.3's precondition.)
                let is_reversal = existing
                    .reversing_adjusted_start_value
                    .same_computed_value(&change.new_value);

                if is_reversal {
                    existing.reversing(current, change.new_value.clone(), spec, current_time_ms)
                } else {
                    ActiveTransition::starting(
                        change.property,
                        current,
                        change.new_value.clone(),
                        spec,
                        current_time_ms,
                    )
                }
            }
        };

        active_transitions.insert(change.property, started);
        transitioning.push(change.property);
    }

    transitioning
}

/// css-transitions-1 §3 item 3 (#693): cancel every running transition whose
/// property no longer matches any of `specs`.
///
/// Swept over the whole running set, not only the properties the restyle found
/// a change in: the item applies whether or not the property also changed. The
/// cascade assigns the after-change style over `computed_style` on the same
/// pass, so a cancelled property lands on its target rather than being left at
/// an interpolated value — and, having left the map, it is not written back by
/// the next tick. Before this, the tick did write it back: measured on a 20px →
/// 30px 150ms transition, 30px on the restyle and 26.67px one tick later.
///
/// This is what makes the canonical overlay spelling safe — a hidden state
/// carrying `transition: visibility 0s linear 300ms` and a shown state carrying
/// no `visibility` transition: reopening before the delay ends cancels the
/// close, where leaving it running hid the reopened overlay 300ms later.
///
/// Returns whether a `visibility` transition was among the cancelled, which the
/// caller needs for [`propagate_inherited_visibility`].
pub fn cancel_unmatched_transitions(
    active_transitions: &mut HashMap<RawNodeId, HashMap<TransitionProperty, ActiveTransition>>,
    node_id: RawNodeId,
    specs: &[TransitionSpec],
) -> bool {
    let Some(map) = active_transitions.get_mut(&node_id) else {
        return false;
    };
    let mut cancelled_visibility = false;
    map.retain(|prop, _| {
        let keep = find_matching_spec(specs, *prop).is_some();
        if !keep && *prop == TransitionProperty::Visibility {
            cancelled_visibility = true;
        }
        keep
    });
    if map.is_empty() {
        active_transitions.remove(&node_id);
    }
    cancelled_visibility
}

/// Whether `node_id`'s `visibility` is **inherited** — no rule it matched
/// declares one, or the winning declaration is `inherit` / `unset` (or a
/// `revert`, which reaches the UA origin, and the UA sheet declares none).
///
/// Read from the node's Stylo rule chain, which lists the matched rules from
/// the highest-priority down: the first `visibility` declaration found at a
/// rule's own importance is the one the cascade used. An element with no
/// style data yet — never cascaded — has nothing of its own and inherits.
///
/// Asked only while a `visibility` transition is being propagated, so it costs
/// nothing to a document with none running.
pub(crate) fn visibility_is_inherited(tree: &NodeTree, node_id: RawNodeId) -> bool {
    let data = tree.nodes[node_id].stylo_element_data.borrow();
    let Some(primary) = data.as_ref().and_then(|d| d.styles.get_primary()) else {
        return true;
    };

    // Fast path: Stylo shares an inherited style struct with the parent until
    // a declaration in it is applied, so a node whose `InheritedBox` *is* its
    // parent's declared nothing in it — `visibility` included. That answers
    // the common case without reading a single rule; the rule walk below is
    // for a node that declared some other property of the struct, or whose
    // parent was re-cascaded into a fresh struct without it.
    if let Some(parent) = tree.nodes[node_id]
        .parent
        .and_then(|p| tree.nodes.get_live(p))
    {
        let parent_data = parent.stylo_element_data.borrow();
        if let Some(parent_primary) = parent_data.as_ref().and_then(|d| d.styles.get_primary())
            && std::ptr::eq(
                primary.get_inherited_box(),
                parent_primary.get_inherited_box(),
            )
        {
            return true;
        }
    }
    drop(data);
    is_inherited(tree, node_id, TransitionProperty::Visibility)
}

/// Whether `node_id` takes `property`, one that inherits, from its parent:
/// [`visibility_is_inherited`] for any of them, by the rules alone.
pub(crate) fn is_inherited(
    tree: &NodeTree,
    node_id: RawNodeId,
    property: TransitionProperty,
) -> bool {
    with_own_declaration(tree, node_id, property, |own| own.is_none_or(inherits))
}

/// Whether `node_id` works its `property`, one that inherits, out from its
/// parent's: it inherits it, or has a `font-size` in `em` or `%`.
pub(crate) fn follows_parent(
    tree: &NodeTree,
    node_id: RawNodeId,
    property: TransitionProperty,
) -> bool {
    use style::values::specified::length::LengthUnit;
    use style::values::specified::{FontSize, LengthPercentage};
    with_own_declaration(tree, node_id, property, |own| match own {
        Some(PropertyDeclaration::FontSize(size)) => match size {
            FontSize::Length(LengthPercentage::Length(l)) => l.length_unit() == LengthUnit::Em,
            FontSize::Length(LengthPercentage::Percentage(_)) => true,
            size => matches!(size, FontSize::Smaller | FontSize::Larger),
        },
        own => own.is_none_or(inherits),
    })
}

/// Whether a declaration of a property that inherits says `inherit`, which on
/// `color` is also what `currentcolor` means.
fn inherits(declaration: &PropertyDeclaration) -> bool {
    if let PropertyDeclaration::Color(color) = declaration {
        return matches!(color.0, style::values::specified::Color::CurrentColor);
    }
    matches!(
        declaration.get_css_wide_keyword(),
        Some(
            CSSWideKeyword::Inherit
                | CSSWideKeyword::Unset
                | CSSWideKeyword::Revert
                | CSSWideKeyword::RevertLayer
        )
    )
}

/// `read` of the declaration of `property` that won on `node_id`, by the rules
/// alone; `None` when no rule it matched has one.
fn with_own_declaration<R>(
    tree: &NodeTree,
    node_id: RawNodeId,
    property: TransitionProperty,
    read: impl FnOnce(Option<&PropertyDeclaration>) -> R,
) -> R {
    let node = &tree.nodes[node_id];
    let data = node.stylo_element_data.borrow();
    // Beside samples in the cascade, the rules' own style is kept apart.
    let style = match &node.base_style {
        Some(base) => Some(&base.style),
        None => data.as_ref().and_then(|d| d.styles.get_primary()),
    };
    let Some(rules) = style.and_then(|s| s.rules.as_ref()) else {
        return read(None);
    };
    let guard = tree.guard.read();
    for rule in rules.self_and_ancestors() {
        let Some(source) = rule.style_source() else {
            continue;
        };
        let important = rule.cascade_level().is_important();
        for (decl, importance) in source.read(&guard).declaration_importance_iter() {
            let PropertyDeclarationId::Longhand(longhand) = decl.id() else {
                continue;
            };
            if importance.important() == important
                && TransitionProperty::from_css_name(longhand.name()) == Some(property)
            {
                return read(Some(decl));
            }
        }
    }
    read(None)
}

/// The `visibility` an inheriting `node_id` inherits right now, **animated**:
/// that of its nearest ancestor that either runs a `visibility` transition or
/// animation or declares a `visibility` of its own — the ancestor the value actually comes
/// from. `None` when no such ancestor exists (the value is Stylo's).
///
/// Walks past inheriting ancestors because their `computed_style` may still
/// hold Stylo's after-change value on the pass that is being cascaded: the
/// hand-down that corrects them runs after the cascade loop. Asked only for a
/// node that declares its own `visibility` transition, while one runs, and by
/// `RinchDocument::property_value`.
///
/// The nodes in `without` count without their animations: a cascade that
/// starts one compares what inherits it with the value under it, and the
/// sample reaches it by the hand-down, which starts no transition (#3971).
pub(crate) fn animated_inherited_visibility(
    tree: &NodeTree,
    node_id: RawNodeId,
    now: f64,
    without: &[RawNodeId],
) -> Option<crate::computed_style::VisibilityValue> {
    let mut cur = tree.nodes.get(node_id)?.parent;
    while let Some(id) = cur {
        let node = tree.nodes.get(id)?;
        if !node.is_element() {
            return None;
        }
        if without.contains(&id) {
            if !visibility_is_inherited(tree, id) {
                return None;
            }
            cur = node.parent;
            continue;
        }
        let transitioning = tree
            .animations
            .active_transitions
            .get(&id)
            .is_some_and(|m| m.contains_key(&TransitionProperty::Visibility));
        if transitioning
            || tree.animations.animated_visibility(id, now).is_some()
            || !visibility_is_inherited(tree, id)
        {
            return Some(node.computed_style.visibility);
        }
        cur = node.parent;
    }
    None
}

/// Whether the `visibility` of `node_id` is that of a running transition or
/// an animation, its own or the one it inherits from.
pub(crate) fn shows_held_visibility(tree: &NodeTree, node_id: RawNodeId, now: f64) -> bool {
    let mut cur = Some(node_id);
    while let Some(id) = cur.filter(|&id| tree.nodes.contains(id)) {
        let transitions = tree.animations.active_transitions.get(&id);
        if transitions.is_some_and(|m| m.contains_key(&TransitionProperty::Visibility))
            || tree.animations.animated_visibility(id, now).is_some()
        {
            return true;
        }
        if !tree.nodes[id].is_element() || !visibility_is_inherited(tree, id) {
            return false;
        }
        cur = tree.nodes[id].parent;
    }
    false
}

/// Hand `from`'s current `visibility` down to every descendant that inherits
/// it (#759).
///
/// `visibility` inherits, and CSS inherits the **animated** value: while a
/// closing overlay's root is held `visible` by its transition, everything
/// under it that does not declare a `visibility` of its own is visible too.
/// rinch's descendants take their style from Stylo, which knows nothing of
/// rinch's transitions and computes them from the root's *after-change* value
/// — so without this the panel of a closing `Drawer` vanished on the first
/// frame of the close, under a root that was still on screen.
///
/// The walk stops at a descendant that declares its own `visibility`
/// (`visibility_is_inherited`) — a closed `Popover` inside a closing drawer
/// stays hidden. One running a `visibility` transition of its own hands that
/// transition's value on instead; the transition itself turns to a new value
/// as §3 says, or takes a sample as [`ActiveTransition::ends_at`]. Text nodes
/// are skipped: paint reads a text run's visibility from its parent element.
///
/// Called by the cascade after a pass that touched a node with a `visibility`
/// transition (every cascade of a descendant resets it to Stylo's value), and
/// by [`tick_transitions`] whenever a tick changes such a node's value — which
/// for a closing overlay is once, at the end. When no transition is running the
/// value handed down equals the one Stylo computed, so a call is a no-op in
/// effect; it is simply never made then.
/// **A descendant that declares its own `visibility` transition** (a
/// `Checkbox`'s `transition: all 150ms`) is not written: the change reaches it
/// as a *change of its inherited value*, which is exactly what starts a
/// transition in CSS, so one is started for it here at `now` and its animated
/// value is what its own descendants inherit. That is Chrome's order of events
/// for a closing drawer holding a checkbox: the checkbox inherits the held
/// `visible` for the drawer's 300ms and runs its own 150ms hide only once the
/// drawer's value flips (review of #991, F1). The cascade keeps it from starting
/// one any earlier — see `apply_stylo_styles_to_taffy`, which gives an
/// inheriting node its parent's *animated* visibility, not Stylo's.
///
/// **From an animated `visibility`** (`@keyframes`, #3971) no such transition
/// starts or turns while the animation gives the value: Chrome 159 hands the
/// sample down as it is, and starts one only when the animation is gone. One
/// that runs goes on and shows the sample when it is over. A
/// descendant that animates its own `visibility` keeps its sample, worked out
/// again where the value under the animation is the inherited one.
///
/// Nothing starts below a box that is not rendered (`display: none`).
pub fn propagate_inherited_visibility(tree: &mut NodeTree, from: RawNodeId, now: f64) {
    hand_down_visibility(tree, from, now, &[]);
}

/// [`propagate_inherited_visibility`] by a cascade, which found the nodes in
/// `was_hidden` at `display: none`: a box first rendered by it has no
/// before-change style, and starts nothing either (css-transitions-1 §3).
pub(crate) fn hand_down_visibility(
    tree: &mut NodeTree,
    from: RawNodeId,
    now: f64,
    was_hidden: &[RawNodeId],
) {
    use crate::computed_style::{DisplayValue, VisibilityValue};

    if !tree.nodes.contains(from) {
        return;
    }
    let shut = |tree: &NodeTree, id: RawNodeId| {
        tree.nodes[id].computed_style.display == DisplayValue::None || was_hidden.contains(&id)
    };
    let value = tree.nodes[from].computed_style.visibility;
    let from_animation = tree.animations.animated_visibility(from, now).is_some();
    let mut stack: Vec<(RawNodeId, VisibilityValue)> = tree.nodes[from]
        .children
        .iter()
        .map(|&c| (c, value))
        .collect();
    let mut changed = false;

    while let Some((id, inherited)) = stack.pop() {
        let Some(node) = tree.nodes.get(id) else {
            continue;
        };
        if !node.is_element() {
            continue;
        }
        if tree.animations.visibility_animated.contains(&id) {
            let inherits = visibility_is_inherited(tree, id);
            if inherits {
                tree.animations.rebase_inherited_visibility(id, inherited);
            }
            if let Some(value) = tree.animations.animated_visibility(id, now) {
                if inherits && set_visibility(tree, id, value) {
                    changed = true;
                    stack.extend(tree.nodes[id].children.iter().map(|&c| (c, value)));
                }
                continue;
            }
        }
        let old = tree.nodes[id].computed_style.visibility;
        let running = tree
            .animations
            .active_transitions
            .get(&id)
            .is_some_and(|m| m.contains_key(&TransitionProperty::Visibility));
        // Already at the handed-down value: whether it inherits or declared
        // that same value, what its children inherit is the same, so it needs
        // neither the rule read nor a write. (The common case on an open.)
        if old == inherited && !running {
            stack.extend(tree.nodes[id].children.iter().map(|&c| (c, inherited)));
            continue;
        }
        if !visibility_is_inherited(tree, id) {
            if old == inherited {
                stack.extend(tree.nodes[id].children.iter().map(|&c| (c, inherited)));
            }
            continue;
        }
        if running
            && let Some(t) = tree
                .animations
                .active_transitions
                .get_mut(&id)
                .and_then(|m| m.get_mut(&TransitionProperty::Visibility))
        {
            t.ends_at = from_animation.then_some(AnimatableValue::Visibility(inherited));
        }
        let mut value = if running && from_animation {
            old
        } else {
            inherited
        };
        let node = &tree.nodes[id];
        let starts = tree.animations.transitions_enabled
            && find_matching_spec(node.transition_specs(), TransitionProperty::Visibility)
                .is_some()
            && {
                let mut cur = Some(id);
                loop {
                    match cur {
                        None => break true,
                        Some(up) if shut(tree, up) => break false,
                        Some(up) => cur = tree.nodes[up].parent,
                    }
                }
            };
        if !from_animation && (running || starts) {
            // A running one is told of a value it is not heading for: it
            // turns, or is cancelled where it shows that value already (§3
            // item 4.1: a two-way `transition: visibility` root reopened
            // while a `Checkbox` under it runs its own hide, round-3 review
            // of #991).
            let specs = node.transition_specs().to_vec();
            let change = PropertyChange {
                property: TransitionProperty::Visibility,
                old_value: AnimatableValue::Visibility(old),
                new_value: AnimatableValue::Visibility(inherited),
            };
            let map = tree.animations.active_transitions.entry(id).or_default();
            start_transitions(map, &specs, std::slice::from_ref(&change), now);
            if let Some(AnimatableValue::Visibility(v)) = map
                .get(&TransitionProperty::Visibility)
                .and_then(|t| t.value_at(now))
            {
                value = v;
            }
            if map.is_empty() {
                tree.animations.active_transitions.remove(&id);
            }
        }
        changed |= set_visibility(tree, id, value);
        stack.extend(tree.nodes[id].children.iter().map(|&c| (c, value)));
    }

    // `visibility` is a hit-test input (`HitStyleKey`), and the ticking node's
    // own key check does not see its descendants.
    if changed {
        tree.hit_cache.invalidate();
    }
}

/// Write a handed-down `visibility`. Answers whether it was another one.
fn set_visibility(
    tree: &mut NodeTree,
    id: RawNodeId,
    value: crate::computed_style::VisibilityValue,
) -> bool {
    let node = &mut tree.nodes[id];
    if node.computed_style.visibility == value {
        return false;
    }
    node.computed_style.make_mut().visibility = value;
    node.dirty.insert(DirtyFlags::PAINT);
    tree.damage.paint_dirty_nodes.push(id);
    true
}
