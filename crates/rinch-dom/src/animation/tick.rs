//! Ticking CSS animations: [`tick_animations`].

use crate::node::{DirtyFlags, NodeTree, RawNodeId};
use crate::transition::{
    AnimatableValue, TransitionProperty, apply_value_to_style, propagate_inherited_visibility,
};

use super::rebase_node_stops;
use super::schedule::next_change_ms;
use super::types::AnimationResult;
use super::visible::Judge;

/// Advance all active animations by one frame. Returns true if any running
/// animation is still active — i.e. whether the caller should keep polling.
///
/// For each active animation:
/// 1. Compute interpolated values
/// 2. Write to node's computed_style
/// 3. Mark node dirty (PAINT, and LAYOUT if layout-affecting)
/// 4. Keep completed animations as settled entries (see below)
///
/// **A paused animation is kept, and is not counted and not marked dirty**
/// (#763). Its elapsed time is frozen, so its sample is the one the cascade
/// already wrote into `computed_style` when it paused, and the tick has nothing
/// to advance. Counting it made the frame clock schedule a frame every frame,
/// forever; marking its node dirty did the same by a second route, since a
/// `LAYOUT`-dirty node is resolved and repainted. The sample is still
/// re-applied, so a paused animation keeps the same precedence over a
/// transition on the same property that a running one has: a transition that
/// finishes on this tick writes its end value first, and has marked the node
/// dirty itself.
///
/// **A finished `forwards`/`both` animation is the same shape once its fill is
/// written** (#782): the tick that finishes it writes the fill and dirties the
/// node, and every later tick re-applies it the same quiet way — see
/// [`ActiveAnimation::settled`](super::ActiveAnimation::settled). **A finished one without a fill is kept too**
/// (#783), as a settled marker with no sample: the tick that finishes it
/// pushes its node onto [`Animations::ended_animations`](crate::Animations::ended_animations), which
/// `RinchDocument::tick_animations` turns into a restyle of the node so its
/// cascaded values replace the last sample, and moves the entry to
/// [`Animations::finished_animations`](crate::Animations::finished_animations), which no tick walks. A caller of this
/// function alone owns that restyle.
pub fn tick_animations(tree: &mut NodeTree, current_time_ms: f64) -> bool {
    // The twin of `tick_transitions`' (#777, #787): a moved `color` or
    // `font-size` sample is cascaded to what inherits it. Read before the
    // tick, which settles an animation that fills the moment it finishes:
    // read after it, the finishing tick is missed and what inherits keeps the
    // sample before the end (#3912).
    let cascade_candidates = tree.animation_cascade_nodes();
    let mut node_ids: Vec<RawNodeId> = tree.animations.active_animations.keys().copied().collect();
    // A stop relative to the parent is resolved against the value the parent
    // shows, so the parent's tick has to have written this frame's (#3914).
    if node_ids.len() > 1 && any_stop_reads_the_parent(tree) {
        node_ids.sort_by_cached_key(|&id| depth(tree, id));
    }
    let mut any_active = false;
    tree.animations.ticked.clear();
    tree.animations.next_tick_due_ms = None;

    for node_id in node_ids {
        if !tree.nodes.contains(node_id) {
            tree.animations.active_animations.remove(&node_id);
            continue;
        }
        if tick_node(tree, node_id, current_time_ms) {
            any_active = true;
        }
    }

    // Owed only by the nodes whose sample this tick wrote: one judged
    // unchanged (#3318) hands down what it handed down before.
    let cascade_nodes: Vec<RawNodeId> = cascade_candidates
        .into_iter()
        .filter(|id| tree.animations.ticked.contains(id))
        .collect();
    if !cascade_nodes.is_empty() {
        // A style change is owed: a host that skips a clean frame
        // (`RinchApp::resolve_and_repaint`) must still run the cascade.
        tree.invalidation.styles_dirty = true;
        tree.animations.animated_recascade.extend(cascade_nodes);
    }

    any_active
}

/// Whether a keyframe stop of any active animation reads its element's
/// parent: a `font-size` in `em`, a `color: currentcolor`.
fn any_stop_reads_the_parent(tree: &NodeTree) -> bool {
    tree.animations.active_animations.values().any(|anims| {
        anims.iter().any(|a| {
            let read = a.stop_inputs.basis().read();
            read.parent_em || read.parent_color
        })
    })
}

/// How many ancestors `node_id` has.
fn depth(tree: &NodeTree, node_id: RawNodeId) -> usize {
    let parent = |id: RawNodeId| tree.nodes.get(id).and_then(|n| n.parent);
    std::iter::successors(parent(node_id), |&id| parent(id)).count()
}

/// One node's tick: [`tick_animations`] for `node_id`. Answers whether a
/// running animation of it is still active.
///
/// The node's samples are merged first (the last animation to write a
/// property wins, as when they are applied in order; one the node's own
/// `!important` value holds is left out, #3958) and judged against what
/// `computed_style` holds (`Judge::differs`, #3318). When none would be
/// drawn differently, and nothing else forces the write (a fill reached on
/// this tick, an animation ending, stops rebased), the running samples are
/// not written and the node is not dirtied: the frame on screen is already
/// this one. The samples of paused and settled animations are constant and
/// are re-applied quietly as before. Either way the node's next due time
/// (`next_change_ms`) joins [`Animations::next_tick_due_ms`](crate::Animations::next_tick_due_ms).
fn tick_node(tree: &mut NodeTree, node_id: RawNodeId, current_time_ms: f64) -> bool {
    let Some(animations) = tree.animations.active_animations.get(&node_id) else {
        return false;
    };
    let mut animations = animations.clone();
    // Stops computed at this sample (#2056, #2058). A stop that moved
    // dirties the node even for a paused or filling animation, whose
    // sample is otherwise constant.
    let rebased = {
        let guard = tree.guard.read();
        rebase_node_stops(&mut animations, tree, node_id, &guard, current_time_ms)
    };

    let mut any_active = false;
    // Whether a write this tick must be drawn whatever the judge says: a
    // fill reached, an end, stops rebased.
    let mut forced = rebased;
    let mut needs_layout = false;
    let mut ended = Vec::new();
    let mut kept_animations = Vec::new();
    // Every sample in application order, with whether it is constant (a
    // paused or settled animation's), which is re-applied quietly.
    let mut writes: Vec<(TransitionProperty, AnimatableValue, bool)> = Vec::new();
    let push = |writes: &mut Vec<(TransitionProperty, AnimatableValue, bool)>,
                values: Vec<(TransitionProperty, AnimatableValue)>,
                constant: bool| {
        for (prop, value) in values {
            writes.retain(|(p, _, _)| *p != prop);
            writes.push((prop, value, constant));
        }
    };

    for anim in &animations {
        if anim.is_paused() {
            if let AnimationResult::Values(values) = anim.applied_values_at(current_time_ms) {
                push(&mut writes, values, true);
            }
            kept_animations.push(anim.clone());
            continue;
        }

        // A finished animation that fills has a constant sample, exactly
        // like a paused one (#782). The tick that finishes it writes the
        // fill and dirties the node, because that frame shows the end;
        // every later tick re-applies it quietly. It is never counted: the
        // finishing tick is presented through K23's "was there anything to
        // tick" guard, as a finishing animation without a fill is.
        if anim.is_filling(current_time_ms) {
            let newly_finished = !anim.settled;
            if let AnimationResult::Values(values) = anim.applied_values_at(current_time_ms) {
                if newly_finished && !values.is_empty() {
                    forced = true;
                    needs_layout |= values
                        .iter()
                        .any(|(p, _)| p.affects_layout_of(&tree.nodes[node_id]));
                }
                push(&mut writes, values, !newly_finished);
            }
            let mut settled = anim.clone();
            settled.settled = true;
            kept_animations.push(settled);
            continue;
        }

        match anim.applied_values_at(current_time_ms) {
            AnimationResult::Values(values) => {
                needs_layout |= values
                    .iter()
                    .any(|(p, _)| p.affects_layout_of(&tree.nodes[node_id]));
                push(&mut writes, values, false);
                // Keep this animation if it's not complete (a filling one
                // was handled above)
                if !anim.is_complete(current_time_ms) {
                    kept_animations.push(anim.clone());
                    any_active = true;
                }
            }
            AnimationResult::NoValues => {
                // Still in delay — keep it
                kept_animations.push(anim.clone());
                any_active = true;
            }
            AnimationResult::Complete => {
                // Finished with no fill to hold (#783). The entry is kept,
                // settled, as a marker in `finished_animations`: the next
                // cascade of the node finds it by name, applies nothing
                // and does not start the still-declared animation again
                // from t=0. The tick that finishes it cannot put the
                // cascaded values back itself — `computed_style` holds the
                // last sample and nothing under it — so it asks for a
                // restyle of the node. Later ticks never see it.
                let mut settled = anim.clone();
                settled.settled = true;
                ended.push(settled);
            }
        }
    }

    let judge = Judge::of(tree, node_id);
    let moving = forced || {
        let style = &tree.nodes[node_id].computed_style;
        writes
            .iter()
            .any(|(prop, value, constant)| !constant && judge.differs(style, *prop, value))
    };
    let visibility_before = tree.nodes[node_id].computed_style.visibility;
    let hit_key = crate::hit_cache::HitStyleKey::of(&tree.nodes[node_id].computed_style);
    let was_identity = tree.nodes[node_id].computed_style.transform.is_identity;
    let region_key = crate::hit_cache::region_paint_key(&tree.nodes[node_id].computed_style);
    let moves = moving
        && animations
            .iter()
            .any(|a| a.applies(TransitionProperty::Transform));
    let needs_paint = moving;
    if rebased {
        needs_layout |= animations
            .iter()
            .any(|a| a.applies_any(|p| p.affects_layout_of(&tree.nodes[node_id])));
    }
    let needs_layout = needs_layout && (moving || rebased);
    for (prop, value, constant) in &writes {
        if moving || *constant {
            apply_value_to_style(tree.nodes[node_id].computed_style.make_mut(), *prop, value);
        }
    }
    if moving || !ended.is_empty() {
        tree.animations.ticked.push(node_id);
    }

    if !ended.is_empty() {
        tree.animations
            .finished_animations
            .entry(node_id)
            .or_default()
            .extend(ended);
        if !tree.animations.ended_animations.contains(&node_id) {
            tree.animations.ended_animations.push(node_id);
        }
    }

    // A colour or opacity animation (a `Loader`, a shimmer) leaves every
    // hit-test input alone, so it must not cost every pointer move its
    // memo; a `transform` or `visibility` step does (`HitStyleKey`).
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

    // Mark dirty
    if needs_paint {
        tree.nodes[node_id].dirty.insert(DirtyFlags::PAINT);
        tree.damage.paint_dirty_nodes.push(node_id);
    }
    if needs_layout {
        tree.nodes[node_id]
            .dirty
            .insert(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        tree.invalidation.dirty_nodes.insert(node_id);
    }

    // When this node next needs a tick, judged against what it now shows.
    if let Some(due) = next_change_ms(
        &kept_animations,
        &judge,
        &tree.nodes[node_id].computed_style,
        current_time_ms,
    ) {
        let next = &mut tree.animations.next_tick_due_ms;
        *next = Some(next.map_or(due, |n: f64| n.min(due)));
    }

    // Update or remove
    if kept_animations.is_empty() {
        tree.animations.active_animations.remove(&node_id);
    } else {
        tree.animations
            .active_animations
            .insert(node_id, kept_animations);
    }

    // What inherits an animated `visibility` follows it (#3971). An end that
    // hands the own value back is the restyle's to pass on.
    if tree.nodes[node_id].computed_style.visibility != visibility_before {
        propagate_inherited_visibility(tree, node_id, current_time_ms);
    }

    any_active
}
