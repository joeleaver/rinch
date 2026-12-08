//! The layout tree's edits keep it equal to Taffy's, quirks included, and
//! the check names each way the two (and the ids around them) can disagree.

use super::{LayoutBoxId, LayoutTree};
use crate::node::{NodeContext, NodeTree, RawNodeId};

fn new_box(tree: &mut LayoutTree, id: RawNodeId) -> taffy::NodeId {
    tree.new_box(
        LayoutBoxId::node(id),
        taffy::Style::default(),
        Some(NodeContext::Element(id)),
    )
    .unwrap()
}

/// Every box's parent and children, read through the shadowing reads, are
/// Taffy's own, and the check finds nothing.
#[track_caller]
fn assert_agrees(tree: &LayoutTree, nodes: &[taffy::NodeId]) {
    assert_eq!(tree.disagreements(), Vec::<String>::new());
    let raw = tree.raw();
    for &n in nodes {
        if tree.box_of(n).is_none() {
            continue;
        }
        assert_eq!(tree.parent(n), raw.parent(n), "parent of {n:?}");
        assert_eq!(tree.children(n).unwrap(), raw.children(n).unwrap());
        assert_eq!(tree.child_count(n), raw.children(n).unwrap().len());
    }
}

#[test]
fn add_child_leaves_the_child_listed_by_its_old_parent_as_taffy_does() {
    let mut tree = LayoutTree::new();
    let [a, b, c] = [1, 2, 3].map(|i| new_box(&mut tree, i));
    tree.add_child(a, c).unwrap();
    tree.add_child(b, c).unwrap();
    assert_eq!(tree.children(a).unwrap(), vec![c]);
    assert_eq!(tree.children(b).unwrap(), vec![c]);
    assert_eq!(tree.parent(c), Some(b));
    assert_agrees(&tree, &[a, b, c]);
}

#[test]
fn set_children_takes_each_child_from_its_old_parent() {
    let mut tree = LayoutTree::new();
    let [a, b, c, d] = [1, 2, 3, 4].map(|i| new_box(&mut tree, i));
    tree.set_children(a, &[c, d]).unwrap();
    tree.set_children(b, &[d]).unwrap();
    assert_eq!(tree.children(a).unwrap(), vec![c]);
    assert_eq!(tree.children(b).unwrap(), vec![d]);
    assert_eq!(tree.parent(d), Some(b));
    assert_agrees(&tree, &[a, b, c, d]);
}

#[test]
fn remove_detaches_the_children_and_leaves_its_parent() {
    let mut tree = LayoutTree::new();
    let [a, b, c] = [1, 2, 3].map(|i| new_box(&mut tree, i));
    tree.add_child(a, b).unwrap();
    tree.add_child(b, c).unwrap();
    tree.remove(b).unwrap();
    assert_eq!(tree.children(a).unwrap(), vec![]);
    assert_eq!(tree.parent(c), None);
    assert_eq!(tree.box_of(b), None);
    assert_eq!(tree.box_count(), 2);
    assert_agrees(&tree, &[a, c]);
}

#[test]
fn an_index_taffy_refuses_changes_neither_tree() {
    let mut tree = LayoutTree::new();
    let [a, b] = [1, 2].map(|i| new_box(&mut tree, i));
    assert!(tree.insert_child_at_index(a, 1, b).is_err());
    assert_eq!(tree.parent(b), None);
    assert!(tree.child_at_index(a, 0).is_err());
    assert_agrees(&tree, &[a, b]);
}

#[test]
fn a_measure_leaf_is_a_box_beside_its_roots() {
    let mut tree = LayoutTree::new();
    let root = new_box(&mut tree, 5);
    let leaf = tree
        .new_box(
            LayoutBoxId::measure_leaf(5),
            taffy::Style::default(),
            Some(NodeContext::InlineRoot(5)),
        )
        .unwrap();
    tree.insert_child_at_index(root, 0, leaf).unwrap();
    assert_eq!(tree.box_of(leaf), Some(LayoutBoxId::measure_leaf(5)));
    assert_eq!(
        tree.get_node_context(leaf),
        Some(&NodeContext::InlineRoot(5))
    );
    assert_eq!(tree.get_node_context(root), Some(&NodeContext::Element(5)));
    assert_eq!(
        tree.layout_children(LayoutBoxId::node(5)),
        &[LayoutBoxId::measure_leaf(5)]
    );
    assert_agrees(&tree, &[root, leaf]);
}

#[test]
fn set_node_context_dirties_the_node_as_taffy_did() {
    let mut tree = LayoutTree::new();
    let a = new_box(&mut tree, 1);
    tree.compute_layout_with_block_measure(
        a,
        taffy::Size {
            width: taffy::AvailableSpace::MaxContent,
            height: taffy::AvailableSpace::MaxContent,
        },
        |_, _, _, _, _| taffy::LayoutOutput::HIDDEN,
        |_, _| false,
    )
    .unwrap();
    assert!(!tree.dirty(a).unwrap());
    tree.set_node_context(a, Some(NodeContext::InlineRoot(1)))
        .unwrap();
    assert!(tree.dirty(a).unwrap());
    assert_eq!(tree.get_node_context(a), Some(&NodeContext::InlineRoot(1)));
}

#[test]
fn the_measure_gets_each_box_s_context() {
    let mut tree = LayoutTree::new();
    let [a, b] = [1, 2].map(|i| new_box(&mut tree, i));
    tree.add_child(a, b).unwrap();
    let mut seen = Vec::new();
    tree.compute_layout_with_block_measure(
        a,
        taffy::Size {
            width: taffy::AvailableSpace::MaxContent,
            height: taffy::AvailableSpace::MaxContent,
        },
        |_, node, context, _, _| {
            seen.push((node, context.cloned()));
            taffy::LayoutOutput::HIDDEN
        },
        |_, _| false,
    )
    .unwrap();
    assert!(
        seen.contains(&(b, Some(NodeContext::Element(2)))),
        "{seen:?}"
    );
}

/// Random edits, each one Taffy accepts without panicking, keep the two
/// trees equal after every step.
#[test]
fn random_edits_keep_the_trees_equal() {
    const N: usize = 12;
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = move |bound: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % bound as u64) as usize
    };
    let mut tree = LayoutTree::new();
    let mut ids: Vec<Option<taffy::NodeId>> =
        (0..N).map(|i| Some(new_box(&mut tree, i as u64))).collect();
    // A parent always comes before its child in `ids`, so no edit makes a
    // cycle (Taffy's `mark_dirty` walks up the parents).
    let pair = |next: &mut dyn FnMut(usize) -> usize| {
        let p = next(N - 1);
        (p, p + 1 + next(N - 1 - p))
    };
    // Whether `c` may join a new list: Taffy's `set_children` takes it from
    // the parent it names, which must list it.
    let movable = |tree: &LayoutTree, c: taffy::NodeId| {
        tree.raw()
            .parent(c)
            .is_none_or(|p| tree.raw().children(p).unwrap().contains(&c))
    };
    for step in 0..4000 {
        let (p, c) = pair(&mut next);
        let (Some(pt), Some(ct)) = (ids[p], ids[c]) else {
            // Bring a removed box back.
            for (i, id) in ids.iter_mut().enumerate() {
                if id.is_none() {
                    *id = Some(new_box(&mut tree, i as u64));
                }
            }
            continue;
        };
        match next(6) {
            0 => tree.add_child(pt, ct).unwrap(),
            1 => {
                let index = next(tree.raw().children(pt).unwrap().len() + 2);
                let _ = tree.insert_child_at_index(pt, index, ct);
            }
            2 => {
                let kids: Vec<taffy::NodeId> = ids[p + 1..]
                    .iter()
                    .flatten()
                    .copied()
                    .filter(|_| next(3) == 0)
                    .collect();
                // Taffy's own precondition: every old child it unparents and
                // every new child it moves must be where it says it is.
                let old_ok = tree
                    .raw()
                    .children(pt)
                    .unwrap()
                    .iter()
                    .all(|&k| tree.box_of(k).is_some());
                if old_ok && kids.iter().all(|&k| movable(&tree, k)) {
                    tree.set_children(pt, &kids).unwrap();
                }
            }
            3 => {
                if tree.raw().children(pt).unwrap().contains(&ct) {
                    tree.remove_child(pt, ct).unwrap();
                }
            }
            4 => {
                // Remove `ct` only if no list but its parent's names it:
                // Taffy would keep a removed node listed (a dangling id).
                let listed_elsewhere = ids.iter().flatten().any(|&o| {
                    Some(o) != tree.raw().parent(ct)
                        && tree.raw().children(o).unwrap().contains(&ct)
                });
                if !listed_elsewhere {
                    tree.remove(ct).unwrap();
                    ids[c] = None;
                }
            }
            _ => {
                let _ = tree.mark_dirty(ct);
            }
        }
        let live: Vec<taffy::NodeId> = ids.iter().flatten().copied().collect();
        assert_eq!(tree.disagreements(), Vec::<String>::new(), "step {step}");
        assert_agrees(&tree, &live);
    }
}

// ---- The check names each disagreement ----------------------------------

fn lines_starting(tree: &NodeTree, prefix: &str) -> usize {
    tree.layout_tree_violations()
        .iter()
        .filter(|l| l.starts_with(prefix))
        .count()
}

#[test]
fn a_fresh_tree_has_no_violations() {
    assert_eq!(
        NodeTree::new().layout_tree_violations(),
        Vec::<String>::new()
    );
}

#[test]
fn a_taffy_node_that_is_no_box_is_named() {
    let mut tree = NodeTree::new();
    tree.taffy.taffy.new_leaf(taffy::Style::default()).unwrap();
    assert_eq!(lines_starting(&tree, "L count"), 1);
}

#[test]
fn a_child_list_taffy_does_not_have_is_named() {
    let mut tree = NodeTree::new();
    let (html, body) = (
        LayoutBoxId::node(tree.html_id),
        LayoutBoxId::node(tree.body_id),
    );
    tree.taffy.boxes.add_child(body, html);
    assert_eq!(lines_starting(&tree, "L children"), 1);
    assert_eq!(lines_starting(&tree, "L parent"), 1);
}

#[test]
fn a_taffy_node_naming_another_box_is_named() {
    let mut tree = NodeTree::new();
    let body_taffy = tree.nodes[tree.body_id].taffy_id.unwrap();
    let html = LayoutBoxId::node(tree.html_id);
    tree.taffy.boxes.lead_back_to(body_taffy, html);
    assert_eq!(lines_starting(&tree, "L context"), 1);
}

#[test]
fn a_context_naming_another_node_is_named() {
    let mut tree = NodeTree::new();
    let body_taffy = tree.nodes[tree.body_id].taffy_id.unwrap();
    let html_id = tree.html_id;
    tree.taffy
        .set_node_context(body_taffy, Some(NodeContext::Element(html_id)))
        .unwrap();
    assert_eq!(lines_starting(&tree, "L names"), 1);
}

#[test]
fn a_taffy_id_that_is_not_the_node_s_box_is_named() {
    let mut tree = NodeTree::new();
    let html_taffy = tree.nodes[tree.html_id].taffy_id;
    let body_id = tree.body_id;
    tree.nodes[body_id].taffy_id = html_taffy;
    // Both ways round: the body's box is not its node's, and the body's
    // `taffy_id` lays out the html element's box.
    assert_eq!(lines_starting(&tree, "L taffy_id"), 2);
}

#[test]
fn a_box_that_outlives_its_node_is_named() {
    let mut tree = NodeTree::new();
    let body_id = tree.body_id;
    tree.nodes.remove(body_id);
    assert_eq!(lines_starting(&tree, "L freed"), 1);
}

#[test]
fn a_measure_leaf_the_ifc_state_does_not_list_is_named() {
    let mut tree = NodeTree::new();
    let body_id = tree.body_id;
    let leaf = tree
        .taffy
        .new_box(
            LayoutBoxId::measure_leaf(body_id),
            taffy::Style::default(),
            Some(NodeContext::InlineRoot(body_id)),
        )
        .unwrap();
    assert_eq!(lines_starting(&tree, "L leaf"), 1);
    tree.ifc.ifc_measure_leaves.insert(body_id, leaf);
    assert_eq!(tree.layout_tree_violations(), Vec::<String>::new());
    // And the reverse: an entry whose Taffy node is no measure leaf.
    let html_taffy = tree.nodes[tree.html_id].taffy_id.unwrap();
    tree.ifc.ifc_measure_leaves.insert(body_id, html_taffy);
    assert_eq!(lines_starting(&tree, "L leaf"), 2);
}

/// Every node slot pays one entry, a box or not (`docs/internals/memory.md`,
/// "The layout tree beside Taffy"): since stage 3 the slot holds its box
/// boxed, so a slot with no box (a text node inside an IFC, a freed slot)
/// pays a pointer.
#[test]
fn a_slot_entry_is_8_bytes() {
    assert_eq!(std::mem::size_of::<Option<Box<super::LayoutBox>>>(), 8);
}

/// What a box pays, in its own allocation: its links and context (64
/// bytes; 56 once stage 4 removes the `taffy` field) and its layout state
/// (216, below). A field that grows it is paid by every box.
#[test]
fn a_box_is_280_bytes() {
    assert_eq!(std::mem::size_of::<super::LayoutBox>(), 280);
}

/// Every box (not every slot) pays one layout state: Taffy's `Cache`, the
/// unrounded `Layout` and the parent's rounding origin, the per-box bytes
/// `docs/design/taffy-own-storage.md` counts as staying after the port
/// (212, padded to 216 by the cache's alignment).
#[test]
fn a_layout_state_is_216_bytes() {
    assert_eq!(std::mem::size_of::<super::results::BoxLayoutState>(), 216);
}
