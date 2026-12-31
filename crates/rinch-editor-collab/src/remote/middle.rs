//! The changed middle of a block diff: matching its leaf block atoms, so a
//! change to only their attributes becomes attribute steps, not a replace.

use rinch_editor_core::{AttrValue, Node};

use super::atoms::{
    AtomIds, InlineIds, block_atoms, holds_an_inline_atom_twice, inline_atoms, is_block_atom,
    is_inline_atom,
};
use super::block_diff::BlockDiff;

/// One attribute a remote change sets (`Some`) or removes (`None`) on the node
/// that starts at a position of the old document.
pub(super) type AttrChange = (usize, String, Option<AttrValue>);

/// How a pair of leaf block atoms at one place, of one type, is told apart.
#[derive(Clone, Copy)]
pub(super) enum AtomMatch<'a> {
    /// By their CRDT blocks: the same block is the same atom (its attributes may
    /// differ); another block is another atom, equal values or not.
    Ids(&'a AtomIds<'a>),
    /// By place alone: an atom whose attributes differ is that atom changed —
    /// right for asking whether any position moved, wrong for identity.
    Positional,
}

/// One change [`changed_middle`] found, at a position of the old document.
pub(super) enum Edit {
    /// Replace the node `was`, which starts at `from`, with `node`.
    Replace { from: usize, was: Node, node: Node },
    /// Set or remove attributes of the leaf block atom at a position.
    Attrs(Vec<AttrChange>),
}

/// The changes that turn `old`'s changed middle (`diff`) into `target`'s, child by
/// child: a changed textblock (or any node that changed shape) is replaced on its
/// own, a container of the same shape is walked into, a leaf block atom that is the
/// same atom ([`AtomMatch`]) gets its attributes set, and one that is another atom —
/// even an equal one — is replaced, so a view drawn for the old one is remounted.
/// `None` when the middle's top-level block count changed: then the whole middle is
/// one replace.
pub(super) fn changed_middle(
    old: &Node,
    target: &Node,
    diff: &BlockDiff,
    atoms: AtomMatch,
) -> Option<Vec<Edit>> {
    let (on, nn) = (old.child_count(), target.child_count());
    if on != nn {
        return None;
    }
    // Nothing to count in documents that hold no atom (#1241): every count is zero.
    let none = matches!(atoms, AtomMatch::Ids(ids) if ids.none);
    let count = |f: fn(&Node) -> usize| -> usize {
        if none {
            0
        } else {
            (0..diff.prefix).map(|i| f(old.child(i))).sum()
        }
    };
    let before = count(block_atoms);
    let inline = match atoms {
        AtomMatch::Ids(ids) => ids.inline_fitting(old, target),
        AtomMatch::Positional => None,
    };
    // A model holding one picture `Rc` at two places (an in-editor copy and paste,
    // in two blocks or one) cannot say which of the two a char is: a patch of
    // attributes would keep the shared `Rc` alive where the whole-block replace
    // splits it, and the next local edit's identity match pairs the wrong char
    // (seed 975 of `atom_identity_identical_pictures`). Replace instead.
    let inline = inline.filter(|_| none || !holds_an_inline_atom_twice(old));
    let inline_before = count(inline_atoms);
    // An identity two chars carry (two copies of one picture that split apart:
    // `docs/internals/editor.md`, the *What is left* passage of "An atom's attrs
    // merge per attribute" (#1503), pinned by
    // `atom_attr_merge::two_copies_from_concurrent_splits_are_edited_apart`)
    // names neither of them.
    let shared = inline
        .map(|i| {
            let mut seen = std::collections::HashSet::new();
            let mut shared = std::collections::HashSet::new();
            for list in [i.old, i.new] {
                seen.clear();
                for id in list.iter().flatten() {
                    if !seen.insert(id.as_str()) {
                        shared.insert(id.clone());
                    }
                }
            }
            shared
        })
        .unwrap_or_default();
    let mut walk = MiddleWalk {
        none,
        shared,
        edits: Vec::new(),
        atoms,
        ko: before,
        kn: before,
        inline,
        io: inline_before,
        in_: inline_before,
    };
    let mut pos = diff.start;
    for i in diff.prefix..on - diff.suffix {
        let (a, b) = (old.child(i), target.child(i));
        walk.pair(a, b, pos);
        pos += a.node_size();
    }
    Some(walk.edits)
}

/// The walk behind [`changed_middle`].
struct MiddleWalk<'a> {
    /// Neither document holds an atom ([`AtomIds::none`]): nothing is counted.
    none: bool,
    edits: Vec<Edit>,
    atoms: AtomMatch<'a>,
    /// The document-order index of the next leaf block atom, old and new.
    ko: usize,
    kn: usize,
    /// The inline atoms' identities, when known, and the index of the next one,
    /// old and new.
    inline: Option<InlineIds<'a>>,
    io: usize,
    in_: usize,
    /// Identities more than one inline atom carries, on either side.
    shared: std::collections::HashSet<String>,
}

impl MiddleWalk<'_> {
    /// Whether the leaf block atoms of `a` and `b` (counted `ca`, `cb`) are the same
    /// atoms, in order.
    fn same_atoms(&self, ca: usize, cb: usize) -> bool {
        match self.atoms {
            AtomMatch::Ids(ids) => {
                ca == cb && ids.old[self.ko..self.ko + ca] == ids.new[self.kn..self.kn + cb]
            }
            AtomMatch::Positional => ca == cb,
        }
    }

    /// Whether the inline atoms of `a` and `b` (counted `ia`, `ib`) are not shown
    /// to be other atoms: no pair of them is two known, different identities.
    fn same_inline(&self, ia: usize, ib: usize) -> bool {
        let Some(inline) = self.inline else {
            return true;
        };
        ia == ib
            && (0..ia).all(
                |k| match (&inline.old[self.io + k], &inline.new[self.in_ + k]) {
                    (Some(x), Some(y)) => x == y,
                    _ => true,
                },
            )
    }

    /// The attribute changes that turn textblock `a` into `b` when the two differ
    /// only in the attributes of inline atoms each **known** to be the same atom
    /// on both sides (identity). `None` otherwise.
    fn inline_attr_changes(&self, a: &Node, b: &Node, pos: usize) -> Option<Vec<AttrChange>> {
        let inline = self.inline?;
        if !(a.is_textblock()
            && a.type_name() == b.type_name()
            && a.marks() == b.marks()
            && a.attrs() == b.attrs()
            && a.child_count() == b.child_count())
        {
            return None;
        }
        // One node twice in the block (a picture copied and moved in one editor:
        // the two copies are one `Rc`) is no atom the model can tell from the
        // other; the projection cannot either, so the next local edit of either
        // may write the other's char. Replaced, the block is read afresh.
        let atoms: Vec<&Node> = (0..a.child_count())
            .map(|i| a.child(i))
            .filter(|c| is_inline_atom(c))
            .collect();
        if atoms
            .iter()
            .enumerate()
            .any(|(i, x)| atoms[..i].iter().any(|y| y.same_ref(x)))
        {
            return None;
        }
        let mut changes = Vec::new();
        let mut child_pos = pos + 1;
        let mut k = 0;
        for i in 0..a.child_count() {
            let (x, y) = (a.child(i), b.child(i));
            if is_inline_atom(x) {
                if !is_inline_atom(y) || x.type_name() != y.type_name() || x.marks() != y.marks() {
                    return None;
                }
                let (Some(ox), Some(ny)) = (&inline.old[self.io + k], &inline.new[self.in_ + k])
                else {
                    if x == y {
                        k += 1;
                        child_pos += 1;
                        continue;
                    }
                    return None;
                };
                if ox != ny || self.shared.contains(ox) {
                    return None;
                }
                for (key, value) in y.attrs().iter() {
                    if x.attrs().get(key) != Some(value) {
                        changes.push((child_pos, key.to_string(), Some(value.clone())));
                    }
                }
                for (key, _) in x.attrs().iter() {
                    if y.attrs().get(key).is_none() {
                        changes.push((child_pos, key.to_string(), None));
                    }
                }
                k += 1;
            } else if x != y {
                return None;
            }
            child_pos += x.node_size();
        }
        (!changes.is_empty()).then_some(changes)
    }

    fn pair(&mut self, a: &Node, b: &Node, pos: usize) {
        let ((ca, cb), (ia, ib)) = if self.none {
            ((0, 0), (0, 0))
        } else {
            (
                (block_atoms(a), block_atoms(b)),
                (inline_atoms(a), inline_atoms(b)),
            )
        };
        if (a.same_ref(b) || a == b) && self.same_atoms(ca, cb) && self.same_inline(ia, ib) {
            self.ko += ca;
            self.kn += cb;
            self.io += ia;
            self.in_ += ib;
            return;
        }
        if let Some(changes) = self.inline_attr_changes(a, b, pos) {
            self.edits.push(Edit::Attrs(changes));
            self.io += ia;
            self.in_ += ib;
            return;
        }
        let same_shape = a.type_name() == b.type_name() && a.marks() == b.marks();
        if same_shape && is_block_atom(a) && is_block_atom(b) && self.same_atoms(1, 1) {
            let mut changes = Vec::new();
            for (key, value) in b.attrs().iter() {
                if a.attrs().get(key) != Some(value) {
                    changes.push((pos, key.to_string(), Some(value.clone())));
                }
            }
            for (key, _) in a.attrs().iter() {
                if b.attrs().get(key).is_none() {
                    changes.push((pos, key.to_string(), None));
                }
            }
            self.edits.push(Edit::Attrs(changes));
        } else if same_shape
            && !a.is_leaf()
            && !a.is_textblock()
            && !b.is_textblock()
            && a.attrs() == b.attrs()
            && a.child_count() == b.child_count()
        {
            // With no atom to count, the children the two share (`Rc` for `Rc`, at
            // either end) are skipped by a pointer compare each: a peer's keystroke in
            // one cell of a big table walks one row and one cell (#1241).
            let n = a.child_count();
            let (from, to) = if self.none {
                let (prefix, suffix) = crate::projection::identity_runs(a, b);
                (prefix, n - suffix)
            } else {
                (0, n)
            };
            let mut child_pos = pos + 1 + (0..from).map(|i| a.child(i).node_size()).sum::<usize>();
            for i in from..to {
                let ca = a.child(i);
                self.pair(ca, b.child(i), child_pos);
                child_pos += ca.node_size();
            }
            return; // the children advanced the counts
        } else {
            self.edits.push(Edit::Replace {
                from: pos,
                was: a.clone(),
                node: b.clone(),
            });
        }
        self.ko += ca;
        self.kn += cb;
        self.io += ia;
        self.in_ += ib;
    }
}
