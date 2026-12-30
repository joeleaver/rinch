//! Ticking CSS transitions: [`tick_transitions`].
//!
//! A tick writes a node's transition samples only when one of them would be
//! drawn differently from the frame on screen (#3344), judged exactly as an
//! animation's sample is (`crate::animation::visible`, #3318). A transition
//! that moves a dash end along an arc by less than a quarter of a device
//! pixel between two vsyncs leaves the frame as it is, and the shell sleeps
//! until the look-ahead ([`Animations::transitions_due_ms`]) says the next
//! visible change is due. The tick at a transition's end always writes its
//! end value, so a transition still ends exactly on it, on time.
//!
//! [`Animations::transitions_due_ms`]: crate::Animations::transitions_due_ms

use crate::animation::schedule::{SCAN_HORIZON_MS, first_change_ms};
use crate::animation::visible::Judge;
use crate::node::{DirtyFlags, NodeTree, RawNodeId};

use super::{
    ActiveTransition, AnimatableValue, TransitionProperty, apply_value_to_style,
    propagate_inherited_visibility,
};

/// Advance all active transitions. Returns true if any transitions are still
/// active.
///
/// For each node with active transitions:
/// 1. Sample each transition (its end value when it is complete);
/// 2. Judge the samples against what `computed_style` holds (`Judge::differs`).
///    When none would be drawn differently and no transition ended, the node
///    is left alone: nothing is written, nothing is dirtied;
/// 3. Otherwise write every sample and mark the node dirty (PAINT, and LAYOUT
///    if layout-affecting), and record it in
///    [`Animations::transitions_ticked`](crate::Animations::transitions_ticked);
/// 4. Remove completed transitions, and look ahead to when what is left next
///    changes the frame or reaches a boundary.
///
/// A transition that an animation hides behind the node's own `!important`
/// value (#3958) is not written. The tick on which that begins is owed a
/// restyle of the node, which puts the own value there:
/// `RinchDocument::tick_transitions` asks for it, and a caller of this
/// function alone owns it.
pub fn tick_transitions(tree: &mut NodeTree, current_time_ms: f64) -> bool {
    // A `color` / `font-size` sample goes through the cascade (#777, #787):
    // its node is cascaded again by the next `resolve_layout`. Read before
    // the tick, which removes a transition the moment it completes; owed only
    // where the tick wrote.
    let cascade_candidates = tree.transition_cascade_nodes();
    tree.animations.transitions_ticked.clear();
    tree.animations.transitions_due_ms = None;
    let node_ids: Vec<RawNodeId> = tree.animations.active_transitions.keys().copied().collect();
    let mut any_active = false;
    let mut ended_beside_samples = Vec::new();

    for node_id in node_ids {
        if !tree.nodes.contains(node_id) {
            tree.animations.active_transitions.remove(&node_id);
            continue;
        }
        // How many it runs; none if an ancestor ticked before it took its
        // `visibility` one away.
        let running = |tree: &NodeTree| {
            let of_node = tree.animations.active_transitions.get(&node_id);
            of_node.map_or(0, |m| m.len())
        };
        let before = running(tree);
        if tick_node(tree, node_id, current_time_ms) {
            any_active = true;
        }
        // A transition ends at the value the rules give, and an `em` length
        // beside an animated `font-size` is another one: only the cascade
        // knows it (#3919).
        if running(tree) < before && tree.nodes[node_id].base_style.is_some() {
            ended_beside_samples.push(node_id);
        }
    }

    let mut cascade_nodes: Vec<RawNodeId> = cascade_candidates
        .into_iter()
        .filter(|id| tree.animations.transitions_ticked.contains(id))
        .collect();
    cascade_nodes.extend(ended_beside_samples);
    if !cascade_nodes.is_empty() {
        // A style change is owed: a host that skips a clean frame
        // (`RinchApp::resolve_and_repaint`) must still run the cascade.
        tree.invalidation.styles_dirty = true;
        tree.animations.animated_recascade.extend(cascade_nodes);
    }

    any_active
}

/// One node's tick: [`tick_transitions`] for `node_id`. Answers whether a
/// transition of it is still active.
fn tick_node(tree: &mut NodeTree, node_id: RawNodeId, now_ms: f64) -> bool {
    let Some(transitions) = tree.animations.active_transitions.get(&node_id) else {
        return false;
    };
    let transitions = transitions.clone();

    let visibility_before = transitions
        .contains_key(&TransitionProperty::Visibility)
        .then(|| tree.nodes[node_id].computed_style.visibility);
    let mut any_active = false;
    let mut completed = Vec::new();
    let mut writes: Vec<(TransitionProperty, AnimatableValue)> = Vec::new();
    // Hidden by an animation, and it by the node's own `!important` value
    // (#3958). Where the last cascade did not know that yet, the node still
    // shows a sample and `RinchDocument::tick_transitions` restyles it; one
    // that ends on this very tick writes its end value, which is that own
    // value, so what inherits it follows.
    let held = tree.animations.held_by_important(node_id, now_ms);
    let shows_own = tree.animations.held_at_last_cascade(node_id);
    for (prop, transition) in &transitions {
        if transition.is_complete(now_ms) {
            completed.push(*prop);
            writes.push((*prop, transition.to.clone()));
        } else {
            if let Some(value) = transition.value_at(now_ms) {
                writes.push((*prop, value));
            }
            any_active = true;
        }
    }
    writes.retain(|(prop, _)| {
        !held.contains(prop) || (completed.contains(prop) && !shows_own.contains(prop))
    });

    let judge = Judge::of(tree, node_id);
    // A transition that ends writes its end value whatever the judge says:
    // the end is exact. The node's samples are written together, so what it
    // shows is always one moment of its transitions.
    let moving = !completed.is_empty() || {
        let style = &tree.nodes[node_id].computed_style;
        writes
            .iter()
            .any(|(prop, value)| judge.differs(style, *prop, value))
    };

    if moving {
        write_samples(tree, node_id, &writes, &completed);
        tree.animations.transitions_ticked.push(node_id);
    }

    // Remove completed
    if let Some(map) = tree.animations.active_transitions.get_mut(&node_id) {
        for prop in &completed {
            map.remove(prop);
        }
        if map.is_empty() {
            tree.animations.active_transitions.remove(&node_id);
        }
    }

    // When this node next needs a tick, judged against what it now shows.
    if let Some(left) = tree.animations.active_transitions.get(&node_id) {
        let due = next_change_ms(left.values(), &judge, tree, node_id, now_ms);
        let next = &mut tree.animations.transitions_due_ms;
        *next = Some(next.map_or(due, |n: f64| n.min(due)));
    }

    // A `visibility` step reaches the descendants that inherit it (#759) —
    // after the removal above, so a finished transition no longer shields
    // its own node from an ancestor's walk.
    if let Some(before) = visibility_before
        && tree.nodes[node_id].computed_style.visibility != before
    {
        propagate_inherited_visibility(tree, node_id, now_ms);
    }

    any_active
}

/// Write `node_id`'s samples `writes` (the end values of `completed`
/// among them) and dirty what they move.
fn write_samples(
    tree: &mut NodeTree,
    node_id: RawNodeId,
    writes: &[(TransitionProperty, AnimatableValue)],
    completed: &[TransitionProperty],
) {
    let hit_key = crate::hit_cache::HitStyleKey::of(&tree.nodes[node_id].computed_style);
    let was_identity = tree.nodes[node_id].computed_style.transform.is_identity;
    let region_key = crate::hit_cache::region_paint_key(&tree.nodes[node_id].computed_style);
    let mut needs_layout = false;
    let mut moves = false;
    for (prop, value) in writes {
        apply_value_to_style(tree.nodes[node_id].computed_style.make_mut(), *prop, value);
        // A finished transition leaves the cascaded value, and a transform
        // transition back to `none` leaves `none` — no stacking context, no
        // containing block (Chrome 153 reports `none` once it has finished,
        // #415). `to_style` writes every other transform value as not
        // `none`, which is right for the frames of a run and for an
        // animation's fill, so the end of a transition is the one place to
        // say it.
        if completed.contains(prop)
            && let AnimatableValue::Transform(t) = value
            && t.functions.is_empty()
        {
            tree.nodes[node_id].computed_style.make_mut().transform =
                crate::computed_style::TransformValue::default();
        }
        moves |= *prop == TransitionProperty::Transform;
        needs_layout |= prop.affects_layout_of(&tree.nodes[node_id]);
    }

    // A colour or opacity fade leaves every hit-test input alone; only a
    // write that changes one costs the next pointer move its memo.
    if hit_key != crate::hit_cache::HitStyleKey::of(&tree.nodes[node_id].computed_style) {
        tree.hit_cache.invalidate();
    }
    // A scroll range that counts this box may be kept (#3934).
    tree.out_of_flow
        .kept_extents
        .note_tick(&tree.nodes[node_id].computed_style, was_identity);
    // An input region moves with every transform frame (the hit cache
    // sees only `none` or not) and with a colour fade across alpha 0
    // (#2741; `NodeTree::region_generation`).
    if moves
        || region_key != crate::hit_cache::region_paint_key(&tree.nodes[node_id].computed_style)
    {
        tree.region_generation += 1;
    }

    tree.nodes[node_id].dirty.insert(DirtyFlags::PAINT);
    tree.damage.paint_dirty_nodes.push(node_id);
    if needs_layout {
        tree.nodes[node_id]
            .dirty
            .insert(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        tree.invalidation.dirty_nodes.insert(node_id);
    }
}

/// The time, after `now_ms`, at which the node's running `transitions` next
/// need a tick: their samples are drawn differently from what the node
/// shows now, or one of them begins (the end of its delay) or ends. The end
/// is a tick of its own whatever the samples do: it writes the end value.
fn next_change_ms<'a>(
    transitions: impl Iterator<Item = &'a ActiveTransition> + Clone,
    judge: &Judge,
    tree: &NodeTree,
    node_id: RawNodeId,
    now_ms: f64,
) -> f64 {
    let mut due = now_ms + SCAN_HORIZON_MS;
    for t in transitions.clone() {
        let begin = t.start_time_ms + t.delay_ms;
        if begin > now_ms {
            due = due.min(begin);
        }
        due = due.min(begin + t.duration_ms.max(0.0));
    }
    if let Some(hides) = tree.animations.next_hiding_ms(node_id, now_ms) {
        due = due.min(hides);
    }
    let style = &tree.nodes[node_id].computed_style;
    // One the node does not show changes nothing; when its animation ends is
    // that animation's to say.
    let held = tree.animations.held_by_important(node_id, now_ms);
    first_change_ms(now_ms, due, |at| {
        transitions.clone().any(|t| {
            !held.contains(&t.property)
                && t.value_at(at)
                    .is_some_and(|v| judge.differs(style, t.property, &v))
        })
    })
}
