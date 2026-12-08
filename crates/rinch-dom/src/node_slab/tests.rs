//! `NodeSlab`'s unit tests.

use super::*;

#[test]
fn packing_round_trips() {
    let id = pack(7, 3);
    assert_eq!(slot_of(id), 7);
    assert_eq!(generation_of(id), 3);
    assert_eq!(pack(7, 0), 7, "generation 0 is just the slot");
    let public = rinch_core::dom::NodeId::new(7, 3);
    assert_eq!(public.0, id, "the same packing as the public NodeId");
}

/// The tree's own `<body>`, and the same slot one generation on: what a
/// handle kept from before the slot was freed and reused would hold.
fn body_and_stale() -> (crate::node::NodeTree, RawNodeId, RawNodeId) {
    let tree = crate::node::NodeTree::new();
    let body = tree.body_id;
    assert_eq!(generation_of(body), 0, "every id is issued at generation 0");
    (tree, body, pack(slot_of(body), 1))
}

#[test]
fn a_stale_generation_names_nothing() {
    let (mut tree, body, stale) = body_and_stale();
    assert!(tree.nodes.get(body).is_some());
    assert!(tree.nodes.contains(body));
    assert!(
        tree.nodes.get(stale).is_none(),
        "the slot is live, the id is not"
    );
    assert!(!tree.nodes.contains(stale));
    assert!(tree.nodes.get_mut(stale).is_none());
    // A vacant slot answers the same.
    let vacant = pack(tree.nodes.slot_bound() + 10, 0);
    assert!(tree.nodes.get(vacant).is_none());
    // Iteration hands back each node's own id.
    assert!(tree.nodes.iter().any(|(id, n)| id == body && n.id == body));
}

#[test]
#[should_panic(expected = "stale node id: slot 2 generation 1 is now held by generation 0")]
fn indexing_with_a_stale_generation_panics_with_the_slot_and_both_generations() {
    let (tree, body, stale) = body_and_stale();
    assert_eq!(slot_of(body), 2, "root, html, body");
    let _ = &tree.nodes[stale];
}

#[test]
#[should_panic(expected = "stale node id")]
fn indexing_mutably_with_a_stale_generation_panics() {
    let (mut tree, _, stale) = body_and_stale();
    tree.nodes[stale].scroll_offset = (1.0, 1.0);
}

/// The debug assert in `get_live` is what makes a site that hands it an
/// id from outside the tree fail the tests (#723 PR 2's safety net), so it
/// is pinned. A release build does not compare (see the next test).
#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "stale node id: slot 2 generation 1 is now held by generation 0")]
fn get_live_with_a_stale_generation_panics_in_debug() {
    let (tree, body, stale) = body_and_stale();
    assert!(tree.nodes.get_live(body).is_some(), "positive control");
    let _ = tree.nodes.get_live(stale);
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "stale node id")]
fn get_live_mut_with_a_stale_generation_panics_in_debug() {
    let (mut tree, body, stale) = body_and_stale();
    assert!(tree.nodes.get_live_mut(body).is_some(), "positive control");
    let _ = tree.nodes.get_live_mut(stale);
}

/// The release half of the contract: no compare, the slot's node.
#[test]
#[cfg(not(debug_assertions))]
fn get_live_does_not_compare_the_generation_in_release() {
    let (mut tree, body, stale) = body_and_stale();
    assert_eq!(tree.nodes.get_live(stale).map(|n| n.id), Some(body));
    assert_eq!(tree.nodes.get_live_mut(stale).map(|n| n.id), Some(body));
}

/// A comment node in a fresh slot of `tree`.
fn insert_comment(tree: &mut crate::node::NodeTree) -> RawNodeId {
    let id = tree.nodes.vacant_key();
    let node = crate::node::Node::comment(id, "x", tree.guard.clone());
    tree.nodes.insert(node)
}

#[test]
fn freeing_a_slot_moves_its_generation_on() {
    let mut tree = crate::node::NodeTree::new();
    let first = insert_comment(&mut tree);
    assert_eq!(generation_of(first), 0, "a slot never freed: generation 0");
    tree.nodes.remove(first);
    assert!(!tree.nodes.contains(first));
    let second = insert_comment(&mut tree);
    assert_eq!(
        slot_of(second),
        slot_of(first),
        "the free list reuses the slot"
    );
    assert_eq!(generation_of(second), 1, "#723: under the next generation");
    assert!(tree.nodes.contains(second));
    assert!(!tree.nodes.contains(first), "the old id names nothing");
    assert!(tree.nodes.get(first).is_none());
}

/// The wire decision (#723): the generation wraps at 21 bits, so every id
/// is below 2^53 and an `f64` holds it exactly.
#[test]
fn the_generation_wraps_at_21_bits_so_every_id_fits_an_f64() {
    assert_eq!(next_generation(0), 1);
    assert_eq!(next_generation(MAX_GENERATION - 1), MAX_GENERATION);
    assert_eq!(next_generation(MAX_GENERATION), 0, "wraps");
    let largest = pack(u32::MAX as usize, MAX_GENERATION);
    assert!(largest < 1u64 << 53, "the largest id is below 2^53");
    assert_eq!(largest as f64 as u64, largest, "and survives an f64");
    let mut tree = crate::node::NodeTree::new();
    let id = insert_comment(&mut tree);
    // A node above it, so its slot is not the last and is not dropped.
    insert_comment(&mut tree);
    let slot = slot_of(id);
    tree.nodes.remove(id);
    tree.nodes.generations[slot] = MAX_GENERATION;
    let last = insert_comment(&mut tree);
    assert_eq!(generation_of(last), MAX_GENERATION);
    tree.nodes.remove(last);
    let wrapped = insert_comment(&mut tree);
    assert_eq!((slot_of(wrapped), generation_of(wrapped)), (slot, 0));
}

#[test]
#[should_panic(expected = "a node must be inserted under the id vacant_key() gave it")]
fn a_node_carrying_another_id_is_refused() {
    let mut tree = crate::node::NodeTree::new();
    let wrong = pack(tree.nodes.slot_bound() + 5, 0);
    let node = crate::node::Node::comment(wrong, "x", tree.guard.clone());
    tree.nodes.insert(node);
}

/// `n` comment nodes in fresh slots of `tree`, in slot order.
fn insert_comments(tree: &mut crate::node::NodeTree, n: usize) -> Vec<RawNodeId> {
    (0..n).map(|_| insert_comment(tree)).collect()
}

/// #3231: freeing the nodes at the end drops their slots, and the slot
/// `Vec` gives its capacity back once under a quarter of it is used.
#[test]
fn freeing_the_tail_drops_its_slots_and_gives_capacity_back() {
    let mut tree = crate::node::NodeTree::new();
    let start = tree.nodes.slot_bound();
    let ids = insert_comments(&mut tree, 4000);
    assert_eq!(tree.nodes.slot_bound(), start + 4000);
    let peak = tree.nodes.heap_bytes();
    // Freed front to back, as `remove_subtree` frees a tree: the tail is
    // vacant only once the last one goes.
    for &id in &ids {
        tree.nodes.remove(id);
    }
    assert_eq!(
        tree.nodes.slot_bound(),
        start,
        "every slot past the tree's own went"
    );
    assert_eq!(tree.nodes.len(), start);
    assert!(
        tree.nodes.slots.capacity() <= MIN_SHRINK_SLOTS.max(start * 2),
        "capacity {} given back",
        tree.nodes.slots.capacity()
    );
    assert!(
        tree.nodes.generations[start..start + 4000]
            .iter()
            .all(|&g| g == 1),
        "the dropped slots keep their generations, so their old ids stay stale"
    );
    assert!(
        tree.nodes.heap_bytes() * 20 < peak,
        "{} bytes after, {peak} at the peak",
        tree.nodes.heap_bytes()
    );
}

/// The lowest vacant slot is filled first, so live nodes gather at the low
/// slots and the high ones can empty.
#[test]
fn the_lowest_vacant_slot_is_reused_first() {
    let mut tree = crate::node::NodeTree::new();
    let ids = insert_comments(&mut tree, 10);
    // Free out of order, leaving the last one live.
    for i in [7, 2, 5] {
        tree.nodes.remove(ids[i]);
    }
    let order: Vec<usize> = insert_comments(&mut tree, 4)
        .into_iter()
        .map(slot_of)
        .collect();
    let s = |i: usize| slot_of(ids[i]);
    assert_eq!(order, vec![s(2), s(5), s(7), s(9) + 1]);
}

/// A slot dropped from the end keeps its generation's place: a handle kept
/// from before names nothing once the slot is used again, and neither does
/// a handle to any slot that went with it.
#[test]
fn a_dropped_slot_used_again_does_not_answer_a_stale_handle() {
    let mut tree = crate::node::NodeTree::new();
    let ids = insert_comments(&mut tree, 3);
    // Move the middle slot's generation on, then free all three (the last
    // frees the tail, dropping all three slots).
    tree.nodes.remove(ids[1]);
    let again = insert_comment(&mut tree);
    assert_eq!((slot_of(again), generation_of(again)), (slot_of(ids[1]), 1));
    for id in [ids[0], again, ids[2]] {
        tree.nodes.remove(id);
    }
    assert_eq!(tree.nodes.slot_bound(), slot_of(ids[0]));
    let fresh = insert_comments(&mut tree, 3);
    for (old, new) in [ids[0], again, ids[2]].into_iter().zip(&fresh) {
        assert_eq!(slot_of(old), slot_of(*new), "the same slots again");
        assert_eq!(
            generation_of(*new),
            next_generation(generation_of(old)),
            "each slot goes on from its own generation, as if never dropped"
        );
        assert!(
            tree.nodes.get(old).is_none(),
            "the old handle names nothing"
        );
        assert!(tree.nodes.get(*new).is_some());
    }
    assert!(
        tree.nodes.get(ids[1]).is_none(),
        "nor does the middle slot's first handle"
    );
}

/// The last slot, freed and filled again and again, dropped each time, walks
/// its generations through the wrap like any other slot: no id comes back
/// before 2^21 frees of that slot. (A single floor for dropped slots, held at
/// the largest generation dropped, stuck at `MAX_GENERATION` and gave the
/// slot the id it had just freed, every time.)
#[test]
fn a_dropped_last_slot_wraps_like_any_other() {
    let mut tree = crate::node::NodeTree::new();
    let first = insert_comment(&mut tree);
    let slot = slot_of(first);
    tree.nodes.remove(first);
    assert_eq!(tree.nodes.slot_bound(), slot, "the slot was dropped");
    tree.nodes.generations[slot] = MAX_GENERATION - 1;
    let mut seen = Vec::new();
    for _ in 0..4 {
        let id = insert_comment(&mut tree);
        assert_eq!(slot_of(id), slot);
        assert!(
            !seen.contains(&id),
            "{id:#x} came back after {} frees",
            seen.len()
        );
        for old in &seen {
            assert!(
                tree.nodes.get(*old).is_none(),
                "a stale handle names nothing"
            );
        }
        tree.nodes.remove(id);
        assert_eq!(tree.nodes.slot_bound(), slot, "dropped again");
        seen.push(id);
    }
    let generations: Vec<u32> = seen.iter().map(|&id| generation_of(id)).collect();
    assert_eq!(generations, [MAX_GENERATION - 1, MAX_GENERATION, 0, 1]);
}

/// A vacant slot under a live node costs a pointer, not a node.
#[test]
fn a_slot_is_a_pointer() {
    assert_eq!(
        std::mem::size_of::<Option<Box<crate::node::Node>>>(),
        std::mem::size_of::<usize>()
    );
}
