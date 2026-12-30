//! The layout tree's edits are `TaffyTree`'s, quirks included (checked
//! against one built beside it, [`super::oracle`]), and the check names each
//! way the tree and the ids around it can go wrong.

use super::oracle::Mirrored;
use super::{LayoutBoxId, LayoutTree};
use crate::node::{NodeContext, NodeTree, RawNodeId};

fn new_box(tree: &mut Mirrored, id: RawNodeId) -> taffy::NodeId {
    tree.new_box(
        LayoutBoxId::node(id),
        taffy::Style::default(),
        Some(NodeContext::Element(id)),
    )
    .unwrap()
}

/// Every box's parent and children are `TaffyTree`'s, and the check finds
/// nothing.
#[track_caller]
fn assert_agrees(tree: &Mirrored, nodes: &[taffy::NodeId]) {
    assert_eq!(tree.disagreements(), Vec::<String>::new());
    for &n in nodes {
        if tree.box_of(n).is_none() {
            continue;
        }
        assert_eq!(tree.parent(n), tree.their_parent(n), "parent of {n:?}");
        assert_eq!(tree.children(n).unwrap(), tree.their_children(n));
        assert_eq!(tree.child_count(n), tree.their_children(n).len());
    }
}

#[test]
fn add_child_leaves_the_child_listed_by_its_old_parent_as_taffy_does() {
    let mut tree = Mirrored::new();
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
    let mut tree = Mirrored::new();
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
    let mut tree = Mirrored::new();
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
    let mut tree = Mirrored::new();
    let [a, b] = [1, 2].map(|i| new_box(&mut tree, i));
    assert!(tree.insert_child_at_index(a, 1, b).is_err());
    assert_eq!(tree.parent(b), None);
    assert!(tree.child_at_index(a, 0).is_err());
    assert_agrees(&tree, &[a, b]);
}

#[test]
fn a_measure_leaf_is_a_box_beside_its_roots() {
    let mut tree = Mirrored::new();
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
    let mut tree = Mirrored::new();
    let a = new_box(&mut tree, 1);
    tree.tree
        .compute_layout_with_block_measure(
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
    let mut tree = Mirrored::new();
    let [a, b] = [1, 2].map(|i| new_box(&mut tree, i));
    tree.add_child(a, b).unwrap();
    let mut seen = Vec::new();
    tree.tree
        .compute_layout_with_block_measure(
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
    let mut tree = Mirrored::new();
    let mut ids: Vec<Option<taffy::NodeId>> =
        (0..N).map(|i| Some(new_box(&mut tree, i as u64))).collect();
    // A parent always comes before its child in `ids`, so no edit makes a
    // cycle (Taffy's `mark_dirty` walks up the parents).
    let pair = |next: &mut dyn FnMut(usize) -> usize| {
        let p = next(N - 1);
        (p, p + 1 + next(N - 1 - p))
    };
    // Whether `c` can be taken out of `p`'s list. It must be in it (Taffy
    // panics), and once: of a child listed twice Taffy takes the first place
    // out and rinch the one nearest the last removal (`LastRemoved`). Rinch
    // lists none twice (each attach asserts it has no parent, #591).
    let listed_once = |tree: &Mirrored, p: taffy::NodeId, c: taffy::NodeId| {
        let children = tree.their_children(p);
        children.iter().filter(|&&k| k == c).count() == 1
    };
    // Whether `c` may join a new list: Taffy's `set_children` takes it from
    // the parent it names, which must list it.
    let movable = |tree: &Mirrored, c: taffy::NodeId| {
        tree.their_parent(c).is_none_or(|p| listed_once(tree, p, c))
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
                let index = next(tree.their_children(pt).len() + 2);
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
                    .their_children(pt)
                    .iter()
                    .all(|&k| tree.box_of(k).is_some());
                if old_ok && kids.iter().all(|&k| movable(&tree, k)) {
                    tree.set_children(pt, &kids).unwrap();
                }
            }
            3 => {
                if listed_once(&tree, pt, ct) {
                    tree.remove_child(pt, ct).unwrap();
                }
            }
            4 => {
                // Remove `ct` only if no list but its parent's names it:
                // Taffy would keep a removed node listed (a dangling id).
                let listed_elsewhere = ids.iter().flatten().any(|&o| {
                    Some(o) != tree.their_parent(ct) && tree.their_children(o).contains(&ct)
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

/// Boxes of equal style hold one style between them, a box of the default
/// style holds none, and a removed box lets go of its own.
#[test]
fn equal_styles_are_held_once() {
    let mut tree = LayoutTree::new();
    let row = taffy::Style {
        display: taffy::Display::Block,
        ..taffy::Style::default()
    };
    let rows: Vec<taffy::NodeId> = (1..=50)
        .map(|i| {
            tree.new_box(LayoutBoxId::node(i), row.clone(), None)
                .unwrap()
        })
        .collect();
    let text = tree
        .new_box(LayoutBoxId::node(99), taffy::Style::default(), None)
        .unwrap();
    assert_eq!(tree.boxes.style_count(), 1);
    assert_eq!(*tree.style(text).unwrap(), taffy::Style::DEFAULT);
    let mut one = row.clone();
    one.display = taffy::Display::Grid;
    tree.set_base_style(rows[0], one).unwrap();
    assert_eq!(tree.boxes.style_count(), 2);
    tree.remove(rows[0]).unwrap();
    assert_eq!(tree.boxes.style_count(), 1);
    for &r in &rows[1..] {
        tree.remove(r).unwrap();
    }
    assert_eq!(tree.boxes.style_count(), 0);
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
fn a_parent_that_does_not_list_its_child_is_named() {
    let mut tree = NodeTree::new();
    let (html, body) = (
        LayoutBoxId::node(tree.html_id),
        LayoutBoxId::node(tree.body_id),
    );
    tree.taffy.boxes.expect_mut(html).parent = body;
    assert_eq!(lines_starting(&tree, "L parent"), 1);
}

#[test]
fn a_context_naming_another_node_is_named() {
    let mut tree = NodeTree::new();
    let body_taffy = tree.taffy.taffy_of_node(tree.body_id).unwrap();
    let html_id = tree.html_id;
    tree.taffy
        .set_node_context(body_taffy, Some(NodeContext::Element(html_id)))
        .unwrap();
    assert_eq!(lines_starting(&tree, "L names"), 1);
}

#[test]
fn a_box_that_outlives_its_node_is_named() {
    let mut tree = NodeTree::new();
    let body_id = tree.body_id;
    tree.nodes.remove(body_id);
    assert_eq!(lines_starting(&tree, "L freed"), 1);
}

#[test]
fn a_measure_leaf_that_outlives_its_root_is_named() {
    let mut tree = NodeTree::new();
    let body_id = tree.body_id;
    tree.taffy
        .new_box(
            LayoutBoxId::measure_leaf(body_id),
            taffy::Style::default(),
            Some(NodeContext::InlineRoot(body_id)),
        )
        .unwrap();
    assert_eq!(tree.layout_tree_violations(), Vec::<String>::new());
    assert_eq!(
        tree.taffy.measure_leaf_roots().collect::<Vec<_>>(),
        [body_id]
    );
    tree.nodes.remove(body_id);
    // The body's own box and its measure leaf, each named once.
    assert_eq!(lines_starting(&tree, "L freed"), 2);
}

#[test]
fn a_node_s_box_is_found_by_the_node_s_id() {
    let mut tree = NodeTree::new();
    let body_id = tree.body_id;
    let body_taffy = tree.taffy.taffy_of_node(body_id).unwrap();
    assert_eq!(
        tree.taffy.box_of(body_taffy),
        Some(LayoutBoxId::node(body_id))
    );
    assert_eq!(tree.taffy.measure_leaf_of(body_id), None);
    tree.taffy.remove(body_taffy).unwrap();
    assert_eq!(tree.taffy.taffy_of_node(body_id), None);
}

/// Every node slot pays one entry, a box or not (`docs/internals/memory.md`,
/// "The layout tree beside Taffy"): since stage 3 the slot holds its box
/// boxed, so a slot with no box (a text node inside an IFC, a freed slot)
/// pays a pointer.
#[test]
fn a_slot_entry_is_8_bytes() {
    assert_eq!(std::mem::size_of::<Option<Box<super::LayoutBox>>>(), 8);
}

/// What a box pays, in its own allocation: its links, context and style
/// handle (64 bytes: stage 4 traded the `TaffyTree` node's id for the style)
/// and its layout state (216, below). A field that grows it is paid by every
/// box.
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
