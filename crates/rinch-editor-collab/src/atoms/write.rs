//! Writing an atom's value over its char, and its per-attribute changes.

use std::sync::Arc;

use yrs::types::Attrs as YAttrs;
use yrs::{Any, Map, Out, ReadTxn, Text, TextRef, TransactionMut, WriteTxn};

use rinch_editor_core::{AttrValue, Attrs};

use super::overlay::note_entry;
use super::scan::{AtomChar, char_id, scan_text};
use super::{ATOM_FOR, ATOM_ID, ATOM_STAMP, ATOMS};
use crate::attr_value::{attr_to_any, encode_mark_value};
use crate::projection::{ATOM_MARK, ATOM_TYPE, CONTENT, RESERVED_PREFIX};

/// A fresh identity, unique across replicas: the writer's client id and the clock its
/// next write takes. Prefixed so it can never equal a char's id.
fn fresh_identity(txn: &TransactionMut) -> String {
    let client = txn.doc().client_id();
    let clock = txn.state_vector().get(&client);
    format!("n{client}:{clock}")
}

/// Write `value` as the `@atom` of the char at UTF-16 offset `u16`, under `identity`
/// (or none) and [`ATOM_FOR`] that char.
pub(super) fn write_value(
    txn: &mut TransactionMut,
    text: &TextRef,
    u16: u32,
    value: &Attrs,
    identity: Option<&str>,
) {
    let value = match (identity, char_id(txn, text, u16)) {
        (Some(id), Some(own)) => value
            .with(ATOM_ID, AttrValue::from(id))
            .with(ATOM_FOR, AttrValue::from(own)),
        _ => value.clone(),
    };
    text.format(
        txn,
        u16,
        1,
        YAttrs::from([(Arc::from(ATOM_MARK), encode_mark_value(&value))]),
    );
}

/// Write `value` as the `@atom` of a new atom's char, named for that char
/// ([`ATOM_FOR`], no [`ATOM_ID`]: it carries no identity), so that no two atoms ever
/// share formatting markers (issue #1851).
///
/// yrs coalesces equal formatting: two equal atoms side by side (two hard breaks, a
/// picture inserted twice) share one start and one end marker, and a char inserted
/// right after an equal atom gets no marker of its own at all. yrs's `remove` and its
/// transaction cleanup delete markers they find redundant, and a concurrent edit of the
/// other peer that relied on them loses its atom: a break inserted after a break whose
/// line a peer deletes, or the second of two pictures when a peer deletes the text
/// between them while another types there, read back as a literal U+FFFC. Named for
/// its own char, every atom's value differs from every other's, so each has markers
/// of its own. Every build that reads [`ATOM_FOR`] (#1503 on) reads the value as the
/// atom; a build from before refuses it (see *What a build from before reads*).
pub(crate) fn write_own_value(txn: &mut TransactionMut, text: &TextRef, u16: u32, value: &Attrs) {
    let value = match char_id(txn, text, u16) {
        Some(own) => value.with(ATOM_FOR, AttrValue::from(own)),
        None => value.clone(),
    };
    text.format(
        txn,
        u16,
        1,
        YAttrs::from([(Arc::from(ATOM_MARK), encode_mark_value(&value))]),
    );
}

/// Bring the atom at char `atom.index` from `have` (its merged value) to `want`, both
/// carrying [`ATOM_TYPE`]: an **attr change** of an atom the text diff kept in place
/// (`projection::reconcile_text`): one [`ATOMS`] entry per attr that changed, under
/// its identity. An atom whose identity another live char also carries (two peers
/// moved it at once) is edited apart: its value is rewritten with a fresh identity and
/// its attrs **as written** (never the changed ones: a value can leak onto a char a
/// peer inserts beside it at once), and the change is entries under the fresh one.
///
/// Writing entries also marks the char with [`ATOM_STAMP`], so a build from before
/// per-attribute merging refuses the document loudly rather than silently miss them
/// (review of #1503, F5). Two peers marking one char at once write equal values.
pub(crate) fn write_atom_change(
    txn: &mut TransactionMut,
    text: &TextRef,
    atom: &AtomChar,
    have: &Attrs,
    want: &Attrs,
) {
    let same_type = have.get(ATOM_TYPE) == want.get(ATOM_TYPE);
    if !same_type || !atom.placeholder {
        // Never reached through the text diff, which matches an atom only with one of
        // its own type; written whole for safety.
        let fresh = fresh_identity(txn);
        write_value(txn, text, atom.u16, want, Some(&fresh));
        return;
    }
    let identity = atom.identity(txn, text);
    let carries = atom.carries(txn, text);
    // A carried identity can be held by two chars: two peers who moved one image at
    // once (both pressed Enter before it) each wrote a copy carrying it. Both read the
    // same, on every replica; a change made to one of them here must not reach the
    // other, so the one changed takes an identity of its own. An identity that is the
    // char's own id is held by no other live char: a copy that carries it was written
    // by a move that deleted this char.
    let (identity, base) = match identity.filter(|id| !carries || claims(txn, id) < 2) {
        Some(identity) => (identity, have.clone()),
        None => {
            let fresh = fresh_identity(txn);
            write_value(txn, text, atom.u16, &atom.value, Some(&fresh));
            (fresh, atom.value.clone())
        }
    };
    let have = &base;
    text.format(
        txn,
        atom.u16,
        1,
        YAttrs::from([(Arc::from(ATOM_STAMP), Any::Bool(true))]),
    );
    let map = txn.get_or_insert_map(ATOMS);
    let put = |txn: &mut TransactionMut, k: &str, any: Any| {
        note_entry(&identity, k, &any);
        map.insert(txn, format!("{identity}/{k}"), any);
    };
    for (k, v) in want.iter() {
        if k.starts_with(RESERVED_PREFIX) || have.get(k) == Some(v) {
            continue;
        }
        put(txn, k, attr_to_any(v).unwrap_or(Any::Null));
    }
    for (k, _) in have.iter() {
        if !k.starts_with(RESERVED_PREFIX) && want.get(k).is_none() {
            put(txn, k, Any::Undefined);
        }
    }
}

/// How many live atom chars in the whole document hold the carried identity `id`. Reads
/// every block's text, so it is asked only when a moved atom's attrs change.
fn claims<T: ReadTxn>(txn: &T, id: &str) -> usize {
    fn count<T: ReadTxn>(txn: &T, value: Out, id: &str) -> usize {
        use yrs::Array;
        match value {
            Out::YText(text) => scan_text(txn, &text).map_or(0, |s| {
                s.atoms
                    .iter()
                    .filter(|a| {
                        a.placeholder && a.carries(txn, &text) && a.carried.as_deref() == Some(id)
                    })
                    .count()
            }),
            Out::YMap(map) => map.iter(txn).map(|(_, v)| count(txn, v, id)).sum(),
            Out::YArray(array) => array.iter(txn).map(|v| count(txn, v, id)).sum(),
            _ => 0,
        }
    }
    use yrs::Array;
    let Some(content) = txn.get_array(CONTENT) else {
        return 0;
    };
    content.iter(txn).map(|v| count(txn, v, id)).sum()
}
