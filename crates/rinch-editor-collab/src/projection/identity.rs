//! Atom and node identity across a local change: the model atom scope, where a text
//! splice may start and end, the caller's proof about kept atoms, and the identity runs.

use std::cell::RefCell;
use std::collections::HashSet;

use rinch_editor_core::{Attrs, Node};

use crate::atoms::ModelAtom;
use crate::table::TABLE;

use super::*;

/// What [`model_atom_scope`] holds: the keys ([`node_key`]) of every inline atom in
/// the blocks a local change touches, before and after it, and whether the two
/// documents are one document edited (`related`).
type ModelAtomSets = (HashSet<usize>, HashSet<usize>, bool);

thread_local! {
    /// While a [`model_atom_scope`] is held: the change's [`ModelAtomSets`].
    static MODEL_ATOMS: RefCell<Option<ModelAtomSets>> = const { RefCell::new(None) };
}

/// While the returned guard lives, [`text_splice_bounds`] asks whether an atom is in
/// the change at all against these sets (the whole change's, so an atom moved to
/// another block counts as kept) rather than against its own block's, and trusts the
/// model's identities only when `related` (see [`text_splice_bounds`]).
pub(crate) fn model_atom_scope(
    before: &[ModelAtom],
    after: &[ModelAtom],
    related: bool,
) -> ModelAtomScope {
    let set = |v: &[ModelAtom]| v.iter().map(|a| node_key(&a.node)).collect();
    let prev = MODEL_ATOMS.with(|c| c.replace(Some((set(before), set(after), related))));
    ModelAtomScope(prev)
}

/// The guard [`model_atom_scope`] returns; restores the previous sets on drop.
pub(crate) struct ModelAtomScope(Option<ModelAtomSets>);

impl Drop for ModelAtomScope {
    fn drop(&mut self) {
        let prev = self.0.take();
        MODEL_ATOMS.with(|c| *c.borrow_mut() = prev);
    }
}

/// Whether `before` and `after` have a child in common (`Node::same_ref`): one pass
/// over each by [`node_key`] (pair by pair for a short list). Comparing every pair cost (children × children) for a
/// change that rewrote both the first and the last child (#2526).
pub(crate) fn shares_a_child(before: &Node, after: &Node) -> bool {
    let (b, a) = (before.content().children(), after.content().children());
    // A short list (a cell's blocks) is cheaper compared pair by pair.
    if b.len() * a.len() <= 64 {
        crate::steps::count_work(b.len() * a.len());
        return a.iter().any(|y| b.iter().any(|x| x.same_ref(y)));
    }
    crate::steps::count_work(b.len());
    let keys: crate::steps::KeySet = b.iter().map(node_key).collect();
    a.iter().any(|c| {
        crate::steps::count_work(1);
        keys.contains(&node_key(c))
    })
}

/// A key for a model node's identity: two nodes have one key exactly when they are
/// `Node::same_ref`, while both live. (The address of the attrs inside the node's
/// shared allocation; the model exposes no pointer of its own.)
pub(crate) fn node_key(node: &Node) -> usize {
    std::ptr::from_ref(node.attrs()) as usize
}

/// The inline atoms of `node` in document order, each with its projected value,
/// descending through containers but not into tables (see `atoms::find_atoms`).
pub(crate) fn model_atoms(node: &Node, out: &mut Vec<ModelAtom>) {
    if node.type_name() == TABLE {
        return;
    }
    if node.is_textblock() {
        for i in 0..node.child_count() {
            let child = node.child(i);
            if child.text().is_none()
                && is_inline_atom(child.node_type())
                && let Ok(value) = atom_attrs(child)
            {
                out.push(ModelAtom {
                    node: child.clone(),
                    value,
                });
            }
        }
        return;
    }
    for i in 0..node.child_count() {
        model_atoms(node.child(i), out);
    }
}

/// The common leading and trailing runs of the text `o`, whose spans are `old_marks`, and `n`,
/// whose spans are `target`, by [`SameChars`].
pub(super) fn text_splice_bounds(
    o: &[char],
    old_marks: &[SpanMark],
    n: &[char],
    target: &[SpanMark],
    model: Model<'_>,
) -> (usize, usize) {
    SameChars::of((o, old_marks), (n, target), model).runs()
}

/// Which chars of the text `o` a splice that turns it into `n` can keep as which of `n`:
/// those that are equal, where an inline atom's placeholder equals another only
/// when it is **the same atom** (review of #1503, F2). Every atom is the same U+FFFC,
/// so a diff by chars alone lines a picture inserted right before another up with that
/// other: the old char would hold the new picture and a new char the old one, and the
/// identity (the char's id), with every attr a peer changes under it, would go to the
/// wrong picture.
///
/// The same atom is told from the model (`model`, the block before and after): the
/// editor keeps the `Rc` of an atom an edit does not rebuild, so an atom `same_ref` to
/// one before it is that atom. An atom changed in place (its attrs set: a new node) is
/// `same_ref` to nothing; it is taken to be the atom at its place before when that one
/// is `same_ref` to no atom after the change either, both have one type and both the
/// same `src` (or neither has one), and — when the caller proves which atoms the change
/// only set attributes of ([`kept_atoms_scope`], what an editor does) — it is one of
/// those: an attr change, kept in place. Anything else makes a new atom, and a peer's
/// concurrent change of the old one is lost rather than shown on another picture: a
/// `src` change (the reason is with `same_place` below), and, with the proof, a picture
/// pasted over a selected one, `src` and all (decision (f)). Without a
/// model that reads as the CRDT's text, or when the before and after share no node (a
/// load, a re-base: two documents, not one edited), an atom matches only one with an
/// equal value: an attr change there replaces the atom (a peer's concurrent change of
/// it is lost), and two equal copies of one picture cannot be told apart.
pub(super) struct SameChars<'a, F> {
    o: &'a [char],
    n: &'a [char],
    /// For two placeholders, when both texts have one.
    atoms: Option<F>,
}

impl<'a> SameChars<'a, ()> {
    pub(super) fn of(
        (o, old_marks): (&'a [char], &[SpanMark]),
        (n, target): (&'a [char], &[SpanMark]),
        model: Model<'_>,
    ) -> SameChars<'a, impl Fn(usize, usize) -> bool + use<>> {
        let has_atoms = o.contains(&ATOM_PLACEHOLDER) && n.contains(&ATOM_PLACEHOLDER);
        SameChars {
            o,
            n,
            atoms: has_atoms.then(|| same_atoms((o, old_marks), (n, target), model)),
        }
    }
}

impl<F: Fn(usize, usize) -> bool> SameChars<'_, F> {
    /// Whether char `i` of the old text can be char `j` of the new one.
    pub(super) fn is(&self, i: usize, j: usize) -> bool {
        self.o[i] == self.n[j]
            && (self.o[i] != ATOM_PLACEHOLDER || self.atoms.as_ref().is_none_or(|same| same(i, j)))
    }

    /// Whether the chars `i` of the old text can be the chars `j` of the new one.
    pub(super) fn are(&self, i: std::ops::Range<usize>, j: std::ops::Range<usize>) -> bool {
        self.o[i.clone()] == self.n[j.clone()]
            && (self.atoms.is_none() || i.zip(j).all(|(i, j)| self.is(i, j)))
    }

    /// The common leading and trailing runs of the two texts.
    pub(super) fn runs(&self) -> (usize, usize) {
        let (o, n) = (self.o, self.n);
        match self.atoms {
            None => common_runs(o.len(), n.len(), |i, j| o[i] == n[j]),
            Some(_) => common_runs(o.len(), n.len(), |i, j| self.is(i, j)),
        }
    }
}

/// [`SameChars`] for two chars that are both [`ATOM_PLACEHOLDER`].
fn same_atoms(
    (o, old_marks): (&[char], &[SpanMark]),
    (n, target): (&[char], &[SpanMark]),
    model: Model<'_>,
) -> impl Fn(usize, usize) -> bool + use<> {
    let values = |marks: &[SpanMark], len: usize| -> Vec<Option<Attrs>> {
        let mut v = vec![None; len];
        for m in marks.iter().filter(|m| m.name == ATOM_MARK) {
            for slot in &mut v[m.start.min(len)..m.end.min(len)] {
                *slot = Some(m.attrs.clone());
            }
        }
        v
    };
    let (ov, nv) = (values(old_marks, o.len()), values(target, n.len()));
    // Each placeholder's model node, when the model's block reads as this text.
    let nodes = |block: &Node, chars: &[char]| -> Option<Vec<Option<Node>>> {
        let data = read_block(block).ok()?;
        if data.text.chars().ne(chars.iter().copied()) {
            return None;
        }
        let mut atoms = Vec::new();
        model_atoms(block, &mut atoms);
        let mut atoms = atoms.into_iter();
        let mut out = Vec::with_capacity(chars.len());
        for (i, c) in chars.iter().enumerate() {
            let is_atom = *c == ATOM_PLACEHOLDER
                && data
                    .marks
                    .iter()
                    .any(|m| m.name == ATOM_MARK && m.start <= i && i < m.end);
            out.push(if is_atom {
                Some(atoms.next()?.node)
            } else {
                None
            });
        }
        Some(out)
    };
    let scoped = MODEL_ATOMS.with(|c| c.borrow().clone());
    // Two documents that share no node (a load, a re-base) say nothing about which
    // atom is which: every atom would be "changed in place".
    let related = |before: &Node, after: &Node| match &scoped {
        Some((_, _, related)) => *related,
        None => (0..before.child_count())
            .any(|i| (0..after.child_count()).any(|j| before.child(i).same_ref(after.child(j)))),
    };
    let pair = match model {
        Some((before, after)) if related(before, after) => nodes(before, o).zip(nodes(after, n)),
        _ => None,
    };
    let (before_set, after_set): (HashSet<usize>, HashSet<usize>) = match (scoped, &pair) {
        (Some((before, after, _)), _) => (before, after),
        (None, Some((on, nn))) => (
            on.iter().flatten().map(node_key).collect(),
            nn.iter().flatten().map(node_key).collect(),
        ),
        (None, None) => Default::default(),
    };
    // An atom changed in place is the same atom only with the same type and the same
    // `src`. Chosen by Joe (2026-10-09): a wrong attribution is worse than a lost one —
    // app data keyed to a picture would show on the wrong picture. An app that inserts
    // a picture only once its final `src` is known, and writes a fresh copy rather than
    // changing a live picture's `src`, loses nothing to it. The rejected alternative,
    // type alone, kept a picture's identity through a `src` change (and a peer's
    // concurrent change of another attr with it), but the model cannot tell a `src`
    // change from a picture pasted over a selected one (both put a new node where the
    // old one was), so a peer's concurrent app attribute on the old picture then showed
    // on the pasted one.
    let same_place =
        |a: &Attrs, b: &Attrs| a.get(ATOM_TYPE) == b.get(ATOM_TYPE) && a.get("src") == b.get("src");
    // An editor that proves which nodes a change only set attributes of
    // (`CollabSession::record_local_edit`, the `SetNodeAttrStep`s of its
    // transaction) keeps an atom's identity for those alone (decision (f), Joe
    // 2026-10-19): any other new node at the old one's place — a picture pasted over
    // another with the same `src` included — is a new char, so a peer's node view
    // drawn for the old picture is remounted rather than handed the pasted one, and a
    // peer's concurrent change of the old picture is lost rather than shown on it.
    // Without that proof (`CollabSession::record_local`) the `src` rule alone decides.
    let proven_in_place = |p: &Node, q: &Node| !kept_atoms_known() || is_kept_pair(p, q);
    move |i, j| {
        let (Some(a), Some(b)) = (&ov[i], &nv[j]) else {
            return ov[i].is_none() && nv[j].is_none();
        };
        match &pair {
            Some((on, nn)) => match (&on[i], &nn[j]) {
                (Some(p), Some(q)) => {
                    // A pair the editor proved with its old node is its own char even
                    // where the model holds one of the two `Rc`s twice (an in-editor
                    // copy): the set checks below would refuse it and write the
                    // proved edit as a new char, beside a peer's concurrent paste over
                    // the same picture, which is a new char too — two pictures where
                    // there was one (review 2 of #1595, G2, identical-pictures seed 785).
                    p.same_ref(q)
                        || (has_old_proof(q) && is_kept_pair(p, q) && same_place(a, b))
                        || (!after_set.contains(&node_key(p))
                            && !before_set.contains(&node_key(q))
                            && same_place(a, b)
                            && proven_in_place(p, q))
                }
                _ => false,
            },
            None => a == b,
        }
    }
}

/// The model's before and after of the node being reconciled, when the caller has
/// them (`None` otherwise).
///
/// A child list is diffed by a common leading and trailing run of **unchanged**
/// children. Unchanged is a question of identity, not value: a model edit keeps the
/// `Rc` of every node it does not touch (the editor's transactions share untouched
/// subtrees, table commands included — `table_commands_keep_every_row_and_cell_they_do_not_touch`),
/// so a child the edit left alone is `same_ref` before and after, and one it rebuilt
/// is not, however equal. Matching by value instead attributes an edit among **equal**
/// siblings to the wrong one — three empty paragraphs in a quote, the first deleted,
/// reads as the *last* deleted — and a peer's concurrent typing in the sibling nobody
/// touched goes with it (#1240). The document's top level has always matched by
/// identity ([`project_change`](CollabDoc::project_change)); this carries it down.
///
/// Identity needs each model sibling to be its own `Rc`: a model that shared one node
/// between two siblings would make them indistinguishable again (nothing in the editor
/// or the projection's read does). And it needs the before and after to be **related**:
/// a load while collaborating, or the re-base of a stalled outbound on the CRDT's
/// read-back, hands over two documents that share no node, and identity would pair
/// every child by index. A level whose before and after share no child therefore
/// matches by value, and still hands the model down, since a level below may share.
pub(crate) type Model<'a> = Option<(&'a Node, &'a Node)>;

/// What the caller of a change proved about its atoms ([`kept_atoms_scope`],
/// [`kept_pairs_scope`]).
#[derive(Clone)]
pub(crate) struct Proof {
    /// The atoms — leaf block atoms and inline atoms — of the change's `after`
    /// document that are the **same atom** as the node standing at their place before
    /// it (an attribute change the editor proved with a `SetNodeAttrStep`), each with
    /// that old node when the caller knows it. A pair with its old node matches only
    /// that old node (review 2 of #1595, G1: proved by its new half alone, a kept atom
    /// right after a deleted one was paired with the deleted one's char or block).
    pairs: Vec<(Option<Node>, Node)>,
    /// The before and after are one document edited (a transaction), not two
    /// documents (a load): see [`proof_is_an_edit`].
    edit: bool,
}

thread_local! {
    /// The [`Proof`] held now, if any. See [`changed_atom_identity`] and
    /// [`text_splice_bounds`].
    static KEPT_ATOMS: RefCell<Option<Proof>> = const { RefCell::new(None) };
}

/// Restores [`KEPT_ATOMS`] when dropped.
pub(crate) struct KeptAtomsScope(Option<Proof>);

impl Drop for KeptAtomsScope {
    fn drop(&mut self) {
        let previous = self.0.take();
        KEPT_ATOMS.with(|k| *k.borrow_mut() = previous);
    }
}

/// While the returned guard lives, a reconcile pairing a leaf block atom of the
/// model's `after` with a **different** model node at its place writes it as a new
/// CRDT block unless it is one of `kept` ([`changed_atom_identity`]), and a picture
/// likewise as a new char. `kept` names only the new nodes, so each one matches
/// whatever node stood at its place. `None` is the positional rule a change always
/// had: the pair is reconciled in place.
pub(crate) fn kept_atoms_scope(kept: Option<&[Node]>) -> KeptAtomsScope {
    set_proof(kept.map(|k| Proof {
        pairs: k.iter().map(|n| (None, n.clone())).collect(),
        edit: false,
    }))
}

/// [`kept_atoms_scope`] for an editor's transaction: each kept atom with the node it
/// was before the change, and the before and after one document edited.
pub(crate) fn kept_pairs_scope(kept: &[(Node, Node)]) -> KeptAtomsScope {
    set_proof(Some(Proof {
        pairs: kept
            .iter()
            .map(|(o, n)| (Some(o.clone()), n.clone()))
            .collect(),
        edit: true,
    }))
}

fn set_proof(proof: Option<Proof>) -> KeptAtomsScope {
    KeptAtomsScope(KEPT_ATOMS.with(|k| k.replace(proof)))
}

/// While the returned guard lives, the proof held now is weakened for a re-base on
/// the CRDT's read-back (a stalled outbound, #220): that `before` holds none of the
/// caller's old nodes, so each pair keeps its new node only, and the two documents
/// are not one edited.
pub(crate) fn rebase_proof_scope() -> KeptAtomsScope {
    let now = KEPT_ATOMS.with(|k| {
        k.borrow().as_ref().map(|p| Proof {
            pairs: p.pairs.iter().map(|(_, n)| (None, n.clone())).collect(),
            edit: false,
        })
    });
    set_proof(now)
}

/// Whether a [`kept_atoms_scope`] with `Some` is held now: the change's caller
/// proved which atoms it only set attributes of.
pub(crate) fn kept_atoms_known() -> bool {
    KEPT_ATOMS.with(|k| k.borrow().is_some())
}

/// Whether the proof held now says the change's before and after are one document
/// edited ([`kept_pairs_scope`]). A level that shares no node is still matched by
/// value then (pairing it by index would move a peer's concurrent typing when a lone
/// paragraph is split at its start — the round-3 review of #1595, F1), but an atom
/// compares equal only to itself or a kept pair ([`equal_under_proof`]), so an
/// equal fresh copy of a picture is a change, not "no change" (review 2 of #1595,
/// G3). At the top level the model's atom pairing is kept for the changed run too.
/// A load is not an edit: there an equal atom stays its old char, or every load
/// while collaborating would rewrite every picture as a new char.
pub(crate) fn proof_is_an_edit() -> bool {
    KEPT_ATOMS.with(|k| k.borrow().as_ref().is_some_and(|p| p.edit))
}

/// Equality by value for the value rule of a level that shares no node ([`Model`]),
/// except that under an editor's proof ([`proof_is_an_edit`]) an atom (a leaf that
/// is not text) is equal only to the same node or to the node a kept pair names it
/// as ([`is_kept_pair`]): an equal fresh copy of a picture or an embed is a change
/// there, so its CRDT char or block is written anew (review 2 of #1595, G3), while a
/// paragraph split at its start still finds its text again by value (the round-3
/// review of #1595, F1). Plain `==` for every other caller.
pub(crate) fn equal_under_proof(b: &Node, a: &Node) -> bool {
    if b.same_ref(a) {
        return true;
    }
    if !proof_is_an_edit() || b.is_text() {
        return b == a;
    }
    if b.is_leaf() {
        return b == a && is_kept_pair(b, a);
    }
    b.type_name() == a.type_name()
        && b.attrs() == a.attrs()
        && b.marks() == a.marks()
        && b.child_count() == a.child_count()
        && (0..b.child_count()).all(|i| equal_under_proof(b.child(i), a.child(i)))
}

/// Whether the proof held now names `node`: the editor proved it is the atom that
/// stood at its place before the change, with other attributes.
pub(crate) fn is_kept_atom(node: &Node) -> bool {
    KEPT_ATOMS.with(|k| {
        k.borrow()
            .as_ref()
            .is_some_and(|p| p.pairs.iter().any(|(_, n)| n.same_ref(node)))
    })
}

/// Whether the proof held now pairs `old` (a node before the change) with `new` (one
/// after it): it names `new`, with `old` as its old node or with no old node.
pub(crate) fn is_kept_pair(old: &Node, new: &Node) -> bool {
    KEPT_ATOMS.with(|k| {
        k.borrow().as_ref().is_some_and(|p| {
            p.pairs
                .iter()
                .any(|(o, n)| n.same_ref(new) && o.as_ref().is_none_or(|o| o.same_ref(old)))
        })
    })
}

/// Whether the proof held now names `new` together with its old node.
fn has_old_proof(new: &Node) -> bool {
    KEPT_ATOMS.with(|k| {
        k.borrow()
            .as_ref()
            .is_some_and(|p| p.pairs.iter().any(|(o, n)| o.is_some() && n.same_ref(new)))
    })
}

/// Whether reconciling the model pair `model` (a node before and after the change,
/// at one place) would hand a leaf block atom's CRDT block to **another atom**: the
/// two are different model nodes, and the editor did not prove the new one is the
/// old one with other attributes ([`kept_atoms_scope`]). An embed a peer's view keys
/// an app's state to must never take another embed's attributes in place — a move
/// (delete and insert) would read, position by position, exactly like an attribute
/// change, and the receiver could not tell them apart. Such a pair is replaced, so
/// the new atom is a new block on every replica.
pub(super) fn changed_atom_identity(model: Model<'_>) -> bool {
    let Some((before, after)) = model else {
        return false;
    };
    if !(after.is_leaf() && after.is_block()) || before.same_ref(after) {
        return false;
    }
    kept_atoms_known() && !is_kept_pair(before, after)
}

/// The `i`-th children of a [`Model`] pair, given the before and after index.
pub(crate) fn model_child<'a>(model: Model<'a>, before: usize, after: usize) -> Model<'a> {
    model.map(|(b, a)| (b.child(before), a.child(after)))
}

/// A common leading and trailing run of `bn` before and `an` after items under `same`:
/// the lengths of the two runs, never overlapping.
pub(crate) fn common_runs(
    bn: usize,
    an: usize,
    same: impl Fn(usize, usize) -> bool,
) -> (usize, usize) {
    let mut prefix = 0;
    while prefix < bn && prefix < an && same(prefix, prefix) {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < bn - prefix && suffix < an - prefix && same(bn - 1 - suffix, an - 1 - suffix) {
        suffix += 1;
    }
    (prefix, suffix)
}

/// [`common_runs`] by identity over two child lists: their common leading and
/// trailing runs of the same `Rc`s. Walks the slices directly — a keystroke in a long
/// document pays it once per top-level block, and the index-based closure cost about
/// two more instructions per block (`editor::collab_keystroke`).
pub(crate) fn identity_runs(before: &Node, after: &Node) -> (usize, usize) {
    let (b, a) = (before.content().children(), after.content().children());
    let prefix = b.iter().zip(a).take_while(|(x, y)| x.same_ref(y)).count();
    let suffix = b[prefix..]
        .iter()
        .rev()
        .zip(a[prefix..].iter().rev())
        .take_while(|(x, y)| x.same_ref(y))
        .count();
    (prefix, suffix)
}
