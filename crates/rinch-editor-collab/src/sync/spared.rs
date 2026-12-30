//! The deletions that are not made while what replaces the deleted value is missing.
//!
//! Changing the value of a map's key is an insertion and a deletion, and the two can arrive
//! apart. A node whose `type` is deleted, and the new one not there, does not read. This crate
//! never takes such a key out for good: a deletion of its value always has a new value to it.
//!
//! So it is with the `@atom` formatting that makes a character a picture or a line break. In
//! its absence that is the character U+FFFC, and an edit made then would write it as one.

use yrs::block::BlockRange;
use yrs::{Any, ClientID, ID, IdSet, ReadTxn};

use crate::atoms::ATOM_FOR;
use crate::projection::{ATOM_MARK, ATOM_PLACEHOLDER, ATTRS, CONTENT, TEXT, TYPE};
use crate::table::{CELLS, COLS, ID as LINE_ID, ROWS};

/// The keys a node, a table's row or column, or a cell does not read without.
const NEEDED: [&str; 7] = [TYPE, TEXT, CONTENT, ROWS, COLS, CELLS, LINE_ID];

/// The current values which an update deletes, and which stay until they are replaced.
#[derive(Debug, Default)]
pub(crate) struct Spared {
    pub ids: IdSet,
    /// Those of them the document would not read without.
    pub needed: IdSet,
}

/// What is known of insertions that are not here yet, to tell which deletions wait for them.
pub(crate) struct Missing<R> {
    /// Whether one of them is a new value in the place of the one with this id.
    pub replaces: R,
    /// Whether one of them makes a character an atom.
    pub atom_marks: bool,
}

impl Spared {
    /// Take out of `deletes` what is to stay: the value of a key in [`NEEDED`], one that
    /// something `missing` replaces, and what makes a character an atom.
    pub(crate) fn take_from<T: ReadTxn, R: Fn(ClientID, u32) -> bool>(
        txn: &T,
        deletes: &mut IdSet,
        missing: &Missing<R>,
    ) -> Spared {
        let mut spared = Spared::default();
        if deletes.is_empty() {
            return spared;
        }
        for entry in txn.live_map_entries(deletes) {
            let BlockRange { client, clock, len } = entry.block;
            let needed = is_needed(entry.map_key.as_deref(), &entry.key);
            if !needed && !(clock..clock + len).any(|clock| (missing.replaces)(client, clock)) {
                continue;
            }
            let ids = take(deletes, &entry.block);
            if needed {
                spared.needed.merge_with(ids.clone());
            }
            spared.ids.merge_with(ids);
        }
        for format in txn.live_formats(deletes, ATOM_MARK, ATOM_PLACEHOLDER) {
            // An atom can also have the formatting written for the one beside it, over which yrs
            // extended it. That can be taken out for good, so it stays only while there is some
            // to come.
            let own = |id| own_atom(txn, id) == Some(true);
            if missing.atom_marks || format.chars.iter().any(own) {
                spared.ids.merge_with(take(deletes, &format.block));
            }
        }
        spared
    }
}

/// Whether a node does not read without a value of `key`, in the map that is the value of
/// `map_key` if it is in a map.
pub(crate) fn is_needed(map_key: Option<&str>, key: &str) -> bool {
    // In these two maps a key is a name, not a part of the node.
    !matches!(map_key, Some(ATTRS | CELLS)) && NEEDED.contains(&key)
}

/// Move what `deletes` has of `block` out of it.
fn take(deletes: &mut IdSet, block: &BlockRange) -> IdSet {
    let mut ids = IdSet::new();
    ids.insert(ID::new(block.client, block.clock), block.len);
    ids.intersect_with(deletes);
    deletes.remove_range(block);
    ids
}

/// Whether the character `id` has the formatting of an atom that is its own, or one written for
/// another. `None` if it has none.
pub(crate) fn own_atom<T: ReadTxn>(txn: &T, id: &ID) -> Option<bool> {
    let value = txn.format_at(id, ATOM_MARK)?;
    Some(named_atom(&value).is_none_or(|named| named == *id))
}

/// The character an atom's formatting was written for, if it says so.
pub(crate) fn named_atom(value: &Any) -> Option<ID> {
    let Any::Map(value) = value else {
        return None;
    };
    let Some(Any::String(named)) = value.get(ATOM_FOR) else {
        return None;
    };
    let (client, clock) = named.split_once(':')?;
    let client: u64 = client.parse().ok().filter(|client| *client < 1 << 53)?;
    Some(ID::new(ClientID::new(client), clock.parse().ok()?))
}
