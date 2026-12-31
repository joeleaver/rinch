//! What `insert_before`, `insert_child` and `insert_after` do at their edges,
//! one table of cases run by every backend's tests (`test-util`, #4000): the
//! mock here, `RinchDocument` on the desktop, the browser's DOM on `rinch-web`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::{DomDocument, NodeHandle, NodeId, on_child_inserted, on_child_removed};

/// The call a case makes. Nodes are named as in [`check_insertions`].
#[derive(Debug, Clone, Copy)]
enum Op {
    /// `insert_before(p, node, reference)`.
    Before(&'static str, &'static str),
    /// `insert_child(p, node, index)`.
    At(&'static str, usize),
    /// `anchor.insert_after(node)`, through the handles.
    After(&'static str, &'static str),
}
use Op::{After, At, Before};

/// Each case starts from `p = [a b c]`, `q = [x]` and a detached `d`, and
/// names what `p` and `q` hold afterwards, and whether anything changed.
const CASES: &[(Op, &str, &str, bool)] = &[
    // A reference that is no child of `p` changes nothing.
    (Before("d", "x"), "abc", "x", false),
    (Before("a", "d"), "abc", "x", false),
    (Before("x", "d"), "abc", "x", false),
    // Before itself, or where it is already.
    (Before("b", "b"), "abc", "x", false),
    (Before("c", "c"), "abc", "x", false),
    (Before("x", "x"), "abc", "x", false),
    (Before("a", "b"), "abc", "x", false),
    (Before("d", "b"), "adbc", "x", true),
    (Before("c", "a"), "cab", "x", true),
    (Before("a", "c"), "bac", "x", true),
    (Before("x", "b"), "axbc", "", true),
    // The index is where the node ends up.
    (At("a", 0), "abc", "x", false),
    (At("b", 1), "abc", "x", false),
    (At("c", 2), "abc", "x", false),
    (At("c", 3), "abc", "x", false),
    (At("c", 99), "abc", "x", false),
    (At("a", 1), "bac", "x", true),
    (At("a", 2), "bca", "x", true),
    (At("a", 99), "bca", "x", true),
    (At("c", 0), "cab", "x", true),
    (At("b", 0), "bac", "x", true),
    (At("d", 1), "adbc", "x", true),
    (At("d", 99), "abcd", "x", true),
    (At("x", 1), "axbc", "", true),
    // `insert_after` of the node itself, or of the one already there.
    (After("a", "b"), "abc", "x", false),
    (After("b", "c"), "abc", "x", false),
    (After("b", "b"), "abc", "x", false),
    (After("c", "a"), "bca", "x", true),
];

/// Run every case against `doc`, panicking on the first that differs.
/// `changed` answers whether the backend's tree was written to since it was
/// last asked (dirty nodes on the desktop, mutation records in a browser).
///
/// Each case runs twice: with the `DomDocument` call itself, and, for the
/// verbs a [`NodeHandle`] has, through the handles, where the child observers
/// are told only of a change.
pub fn check_insertions(doc: &Rc<RefCell<dyn DomDocument>>, changed: &mut dyn FnMut() -> bool) {
    for &(op, in_p, in_q, changes) in CASES {
        for through_handles in [false, true] {
            if match op {
                At(..) => through_handles,
                After(..) => !through_handles,
                Before(..) => false,
            } {
                continue;
            }
            let case = format!("{op:?}, through handles: {through_handles}");
            let fixture = Fixture::new(doc);
            let inserted = Rc::new(Cell::new(0));
            let removed = Rc::new(Cell::new(0));
            for root in [fixture.id("p"), fixture.id("q")] {
                let handle = fixture.handle(root);
                let count = inserted.clone();
                on_child_inserted(&handle, move |_| count.set(count.get() + 1));
                let count = removed.clone();
                on_child_removed(&handle, move |_| count.set(count.get() + 1));
            }
            changed();
            match op {
                Before(node, reference) if through_handles => fixture
                    .handle(fixture.id("p"))
                    .insert_before(&fixture.named(node), &fixture.named(reference)),
                Before(node, reference) => doc.borrow_mut().insert_before(
                    fixture.id("p"),
                    fixture.id(node),
                    fixture.id(reference),
                ),
                At(node, index) => {
                    doc.borrow_mut()
                        .insert_child(fixture.id("p"), fixture.id(node), index)
                }
                After(anchor, node) => fixture.named(anchor).insert_after(&fixture.named(node)),
            }
            assert_eq!(changed(), changes, "{case}: the tree written to");
            assert_eq!(fixture.names("p"), in_p, "{case}: p's children");
            assert_eq!(fixture.names("q"), in_q, "{case}: q's children");
            let d = doc.borrow();
            for (parent, held) in [("p", in_p), ("q", in_q)] {
                for name in held.chars() {
                    let node = fixture.id(&name.to_string());
                    assert_eq!(
                        d.parent_node(node),
                        Some(fixture.id(parent)),
                        "{case}: {name}"
                    );
                }
            }
            if through_handles {
                let left_q = changes && in_q.is_empty();
                assert_eq!(inserted.get(), usize::from(changes), "{case}: insertions");
                assert_eq!(removed.get(), usize::from(left_q), "{case}: removals");
            }
            drop(d);
            // Their observers go with them.
            for name in ["p", "q", "d"] {
                fixture.named(name).discard();
            }
        }
    }
}

/// The nodes of one case, by name.
struct Fixture {
    doc: Rc<RefCell<dyn DomDocument>>,
    nodes: Vec<(&'static str, NodeId)>,
}

impl Fixture {
    fn new(doc: &Rc<RefCell<dyn DomDocument>>) -> Fixture {
        let mut d = doc.borrow_mut();
        let body = d.body();
        let nodes: Vec<_> = ["p", "q", "a", "b", "c", "x", "d"]
            .into_iter()
            .map(|name| {
                let id = d.create_element("div");
                d.set_attribute(id, "data-name", name);
                (name, id)
            })
            .collect();
        let id = |i: usize| nodes[i].1;
        for (parent, child) in [(body, 0), (body, 1)] {
            d.append_child(parent, id(child));
        }
        for (parent, child) in [(0, 2), (0, 3), (0, 4), (1, 5)] {
            d.append_child(id(parent), id(child));
        }
        drop(d);
        Fixture {
            doc: doc.clone(),
            nodes,
        }
    }

    fn id(&self, name: &str) -> NodeId {
        let found = self.nodes.iter().find(|(n, _)| *n == name);
        found.expect("a node of the fixture").1
    }

    fn handle(&self, id: NodeId) -> NodeHandle {
        NodeHandle::new(id, Rc::downgrade(&self.doc))
    }

    fn named(&self, name: &str) -> NodeHandle {
        self.handle(self.id(name))
    }

    fn names(&self, parent: &str) -> String {
        let d = self.doc.borrow();
        d.get_children(self.id(parent))
            .into_iter()
            .filter_map(|child| d.get_attribute(child, "data-name"))
            .collect()
    }
}
