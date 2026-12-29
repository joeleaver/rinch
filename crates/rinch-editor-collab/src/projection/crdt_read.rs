//! Reading the CRDT: char/UTF-16 offset conversion, the structural read helpers any
//! transaction can use, the visible child list, and a CRDT node read back as `NodeData`.

use yrs::{Any, Array, ArrayRef, Map, MapRef, Out, ReadTxn, TextRef};

use rinch_editor_core::{Attrs, Node};

use crate::atoms::{merged_atoms, scan_text};
use crate::attr_value::read_attrs;
use crate::depth::Level;
use crate::error::{CollabError, Result};
use crate::mark_key::parse_key;
use crate::table::{TABLE, is_table_map, read_table_data, table_map_is_void};

use super::*;

// --- offset conversion ----------------------------------------------------------

/// The UTF-16 code-unit offset of char offset `chars` inside `s`.
///
/// The model counts chars, yrs counts UTF-16 code units ([`OffsetKind::Utf16`](yrs::OffsetKind::Utf16)), so
/// every index handed to a `Text` goes through here. A char offset past the end clamps
/// to the end: [`Text::remove_range`](yrs::Text::remove_range) **panics** on an out-of-range index (automerge
/// returned an error), and a panic here would take the whole app down.
pub(crate) fn u16_offset(s: &str, chars: usize) -> u32 {
    s.chars().take(chars).map(|c| c.len_utf16() as u32).sum()
}

/// A char range as a UTF-16 `(index, len)` pair inside `s`.
pub(super) fn u16_span(s: &str, start: usize, end: usize) -> (u32, u32) {
    let at = u16_offset(s, start);
    let to = u16_offset(s, end.max(start));
    (at, to - at)
}

// --- structural read helpers (any transaction) ----------------------------------

thread_local! {
    /// How many CRDT nodes this thread has examined — one per [`read_map_data`] (a node
    /// read back with its text and children) and one per [`map_is_void`] (a node's shape
    /// checked). Read by [`crate::testing::node_reads`] so a test can pin that a local
    /// keystroke reads O(changed) nodes, not the whole document. A thread-local `Cell`
    /// increment is all it costs, so it is compiled into every build.
    static NODE_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn count_node_read() {
    NODE_READS.with(|c| c.set(c.get() + 1));
}

/// Run `f` leaving this thread's work counts as they were: a check that a test turns
/// on (`testing::set_incremental_read_check`) costs nothing the counts pin.
pub(crate) fn uncounted<R>(f: impl FnOnce() -> R) -> R {
    let reads = NODE_READS.with(|c| c.get());
    let atoms = crate::atoms::counts();
    let out = f();
    NODE_READS.with(|c| c.set(reads));
    crate::atoms::set_counts(atoms);
    out
}

/// A block's identity in the CRDT: its node map's yrs item id `(client, clock)`.
pub(crate) type BlockId = (u64, u32);

/// The [`BlockId`] of a node map, `None` for a root map (never a block).
fn block_id(node: &MapRef) -> Option<BlockId> {
    match AsRef::<yrs::branch::Branch>::as_ref(node).id() {
        yrs::branch::BranchID::Nested(id) => Some((id.client.get(), id.clock)),
        yrs::branch::BranchID::Root(_) => None,
    }
}

thread_local! {
    /// While [`CollabDoc::to_doc_with_atom_ids`] reads: the [`BlockId`] of every
    /// leaf block atom [`build_block`] builds, in document order (the order the
    /// model is built in, so a table's cells and fillers cannot reorder it), or
    /// `Err` once one had no id.
    pub(super) static ATOM_IDS: std::cell::RefCell<Option<std::result::Result<Vec<BlockId>, ()>>> =
        const { std::cell::RefCell::new(None) };
}

/// A read with its atoms' identities: the document, its leaf block atoms' CRDT
/// blocks and its inline atoms' identities ([`CollabDoc::to_doc_with_all_atom_ids`]).
pub(crate) type AllAtomIds = (Node, Option<Vec<BlockId>>, Option<Vec<Option<String>>>);

thread_local! {
    /// While [`CollabDoc::to_doc_with_all_atom_ids`] reads: the identity of every
    /// inline atom [`build_block`] builds, in document order.
    pub(super) static INLINE_IDS: std::cell::RefCell<Option<Vec<Option<String>>>> =
        const { std::cell::RefCell::new(None) };
}

/// Whether [`INLINE_IDS`] records (the read then looks inline atoms' identities up).
pub(super) fn inline_ids_recording() -> bool {
    INLINE_IDS.with(|ids| ids.borrow().is_some())
}

/// Note an inline atom's identity while [`INLINE_IDS`] records.
pub(super) fn note_inline_id(id: Option<String>) {
    INLINE_IDS.with(|ids| {
        if let Some(list) = ids.borrow_mut().as_mut() {
            list.push(id);
        }
    });
}

/// Note a leaf block atom's id while [`ATOM_IDS`] records.
pub(super) fn note_atom_id(id: Option<BlockId>) {
    ATOM_IDS.with(|ids| {
        if let Some(record) = ids.borrow_mut().as_mut() {
            match (id, record) {
                (Some(id), Ok(list)) => list.push(id),
                (None, record) => *record = Err(()),
                (_, Err(())) => {}
            }
        }
    });
}

/// The running count behind `crate::testing::node_reads`.
#[cfg_attr(not(feature = "test-util"), allow(dead_code))]
pub(crate) fn node_reads() -> u64 {
    NODE_READS.with(|c| c.get())
}

/// The map object of the child at `index` of a content array (the root `content` or a
/// container's nested `content`).
pub(crate) fn child_map<T: ReadTxn>(txn: &T, list: &ArrayRef, index: u32) -> Option<MapRef> {
    // A lookup by index walks the array from its start.
    crate::steps::count_work(index as usize + 1);
    match list.get(txn, index) {
        Some(Out::YMap(m)) => Some(m),
        _ => None,
    }
}

/// Whether finding `count` children of an array, at ascending indices from `first`
/// to `last`, costs less in one pass over it ([`child_maps`]) than by a lookup each
/// ([`child_map`], which walks the array from its start): a lookup per child of a
/// change that rewrites every child cost (children × children) (#2526). A pass's step
/// reads the child's value where a lookup's only skips it, about seven times the cost
/// (221 instructions a child against 31, a keystroke in the middle of 2,000 paragraphs
/// under Callgrind), so a few children, or ones near the start, are looked up.
pub(crate) fn one_pass_cheaper(count: usize, first: u32, last: u32) -> bool {
    let lookups = count as u64 * (u64::from(first) + u64::from(last) + 2) / 2;
    count > 1 && lookups > 8 * (u64::from(last) + 1)
}

/// The node maps of the children at `indices` (ascending) of `list`, in one
/// sequential pass up to the last of them (see [`one_pass_cheaper`]). `None` for an
/// index that holds no node map, or is past the end.
pub(crate) fn child_maps<T: ReadTxn>(
    txn: &T,
    list: &ArrayRef,
    indices: &[u32],
) -> Vec<Option<MapRef>> {
    debug_assert!(indices.is_sorted(), "child_maps: indices out of order");
    let mut out = Vec::with_capacity(indices.len());
    let mut children = list.iter(txn).enumerate();
    for &want in indices {
        let found = children.by_ref().find_map(|(i, child)| {
            crate::steps::count_work(1);
            (i as u32 >= want).then_some((i as u32, child))
        });
        match found {
            Some((i, Out::YMap(m))) if i == want => out.push(Some(m)),
            Some(_) | None => {
                // Past the end, or not a map: no later index can be found either way
                // but by its own lookup.
                out.push(None);
                out.extend(
                    indices[out.len()..]
                        .iter()
                        .map(|&i| child_map(txn, list, i)),
                );
                return out;
            }
        }
    }
    out
}

/// Whether the node map `node` is a void container ([`is_void`]) — read off the map's
/// shape alone, without reading any text: a node with no `text` whose `content` holds
/// only void nodes. A node with neither is not void (it is corrupt, and the read-back
/// reports it), and nor is a container nested deeper than the read goes
/// ([`crate::depth`]), which the read-back refuses.
pub(crate) fn map_is_void<T: ReadTxn>(txn: &T, node: &MapRef) -> bool {
    count_node_read();
    if block_text(txn, node).is_some() {
        return false;
    }
    if is_table_map(txn, node) {
        return table_map_is_void(txn, node);
    }
    let Some(content) = node_content(txn, node) else {
        return false;
    };
    let Some(_level) = Level::try_enter(1) else {
        return false;
    };
    content
        .iter(txn)
        .all(|child| matches!(child, Out::YMap(m) if map_is_void(txn, &m)))
}

/// Whether any child of `list` is a void container ([`map_is_void`]): one sequential
/// pass over the children's shapes, reading no text.
pub(crate) fn holds_void<T: ReadTxn>(txn: &T, list: &ArrayRef) -> bool {
    list.iter(txn)
        .any(|child| matches!(child, Out::YMap(m) if map_is_void(txn, &m)))
}

/// The raw index of every **visible** child of `list` (void containers skipped, as
/// [`read_children`] skips them), read off the children's shapes alone in one
/// sequential pass. A child that is not a node map at all is kept: it is not void, and
/// reading it back fails loud.
pub(crate) fn visible_indices<T: ReadTxn>(txn: &T, list: &ArrayRef) -> Vec<u32> {
    list.iter(txn)
        .enumerate()
        .filter_map(|(i, child)| match child {
            Out::YMap(m) if map_is_void(txn, &m) => None,
            _ => Some(i as u32),
        })
        .collect()
}

/// Where each **visible** child of a content array lives in it: the raw index a write
/// to visible child `i` addresses.
#[derive(Clone, Copy)]
pub(crate) enum RawIndex<'a> {
    /// The array holds no void container, so visible child `i` is raw child `i`. Carries
    /// the array's length, so the index past the last child is known without a read.
    Identity(u32),
    /// Visible child `i` is raw child `raw[i]`.
    Mapped(&'a [u32]),
}

impl RawIndex<'_> {
    /// The raw index of visible child `i`, `None` past the last one.
    pub(crate) fn get(self, i: usize) -> Option<u32> {
        match self {
            RawIndex::Identity(len) => u32::try_from(i).ok().filter(|&i| i < len),
            RawIndex::Mapped(raw) => raw.get(i).copied(),
        }
    }

    /// How many visible children there are.
    pub(crate) fn len(self) -> usize {
        match self {
            RawIndex::Identity(len) => len as usize,
            RawIndex::Mapped(raw) => raw.len(),
        }
    }
}

/// The `text` Text object of a text-block node.
pub(crate) fn block_text<T: ReadTxn>(txn: &T, node: &MapRef) -> Option<TextRef> {
    match node.get(txn, TEXT) {
        Some(Out::YText(t)) => Some(t),
        _ => None,
    }
}

/// The `content` Array object of a container node.
pub(crate) fn node_content<T: ReadTxn>(txn: &T, node: &MapRef) -> Option<ArrayRef> {
    match node.get(txn, CONTENT) {
        Some(Out::YArray(a)) => Some(a),
        _ => None,
    }
}

/// A node's `type` string.
pub(crate) fn node_type<T: ReadTxn>(txn: &T, node: &MapRef) -> Option<String> {
    match node.get(txn, TYPE) {
        Some(Out::Any(Any::String(s))) => Some(s.to_string()),
        _ => None,
    }
}

/// A node's `attrs` map read back into a model attr set (empty when absent).
pub(crate) fn node_attrs<T: ReadTxn>(txn: &T, node: &MapRef) -> Attrs {
    match node.get(txn, ATTRS) {
        Some(Out::YMap(m)) => read_attrs(txn, &m),
        _ => Attrs::new(),
    }
}

/// Bounds-check a content-array index before a write.
///
/// yrs **panics** on an out-of-range array index where automerge returned `Err`. Every
/// index the projection writes comes from a model/CRDT pair it believes are in step, so
/// a mismatch is a projection bug — and it must surface as a loud [`CollabError`], not
/// as a panic that kills the host application.
pub(crate) fn check_index<T: ReadTxn>(
    txn: &T,
    list: &ArrayRef,
    index: u32,
    allow_end: bool,
) -> Result<()> {
    let len = list.len(txn);
    if if allow_end { index <= len } else { index < len } {
        Ok(())
    } else {
        Err(CollabError::schema(format!(
            "content index {index} out of range (length {len})"
        )))
    }
}

/// The **visible** children of a content array — every child except a void container
/// ([`is_void`]) — each paired with its raw index in the array. This is the one way
/// the projection reads a child list, so the read-back ([`CollabDoc::to_doc`]), the
/// diffs that write ([`reconcile_child_list`], `project_change`) and the sticky-index
/// walk all agree on which child "index `i`" is.
pub(crate) fn read_children<T: ReadTxn>(txn: &T, list: &ArrayRef) -> Result<Vec<(u32, NodeData)>> {
    let mut out = Vec::with_capacity(list.len(txn) as usize);
    // One sequential pass: `ArrayRef::get` walks the array from its start, so reading
    // child `i` by index for each `i` would cost O(len²).
    for (i, child) in list.iter(txn).enumerate() {
        let nd = read_out_data(txn, child)?;
        if !is_void(&nd) {
            out.push((i as u32, nd));
        }
    }
    Ok(out)
}

// --- CRDT → NodeData -----------------------------------------------------------

/// Read a `Text` back as its plain string plus the canonical (sorted, coalesced) mark
/// spans over it, in **char** offsets.
///
/// `Text::diff` hands back the text already split into runs at every formatting change,
/// each carrying the full attribute set active over it — so the string and the spans are
/// read in one pass and cannot disagree. A chunk that is not a string is an embedded
/// value, which is outside the staged scope (A22) and fails loud rather than being
/// dropped.
pub(super) fn read_text_data<T: ReadTxn>(
    txn: &T,
    text: &TextRef,
) -> Result<(String, Vec<SpanMark>)> {
    read_text_data_with_idents(txn, text, None)
}

/// [`read_text_data`], noting each inline atom's identity by char offset in
/// `idents` when given.
fn read_text_data_with_idents<T: ReadTxn>(
    txn: &T,
    text: &TextRef,
    idents: Option<&mut Vec<(usize, Option<String>)>>,
) -> Result<(String, Vec<SpanMark>)> {
    let scanned = scan_text(txn, text)?;
    if let Some(idents) = idents {
        idents.extend(
            scanned
                .atoms
                .iter()
                .filter(|a| a.placeholder)
                .map(|a| (a.index, a.identity(txn, text))),
        );
    }
    let mut marks: Vec<SpanMark> = Vec::new();
    for (name, attrs, start, end) in &scanned.spans {
        let (name, keyed) = parse_key(name);
        push_mark_span(&mut marks, name, attrs.clone(), *start..*end, keyed);
    }
    // An atom's value is what its char was written with, laid over by the per-attribute
    // writes made since (`crate::atoms`). Pushed per char and coalesced as any span is.
    for (i, value) in merged_atoms(txn, text, &scanned)? {
        push_mark_span(&mut marks, ATOM_MARK, value, i..i + 1, false);
    }
    marks.sort_by(SpanMark::order);
    Ok((scanned.text, marks))
}

/// [`read_map_data`] for a child value already in hand (an array iterator's item).
pub(super) fn read_out_data<T: ReadTxn>(txn: &T, child: Out) -> Result<NodeData> {
    match child {
        Out::YMap(node) => read_map_data(txn, &node),
        _ => Err(CollabError::schema("read_node_data: missing node")),
    }
}

/// Read a node map back out of the CRDT as [`NodeData`]. A node carrying a `text`
/// object is a block (a text-block, or a leaf block atom whose text is empty — the
/// schema, consulted in [`build_block`], is what tells those apart, and this layer has
/// none); a node carrying a `content` array is a container, read recursively. Fails
/// loud on a node that is neither (a corrupt projection), rather than materializing a
/// broken shape.
pub(crate) fn read_map_data<T: ReadTxn>(txn: &T, node: &MapRef) -> Result<NodeData> {
    count_node_read();
    let type_name = node_type(txn, node).ok_or_else(|| CollabError::schema("node has no type"))?;
    let attrs = node_attrs(txn, node);
    if let Some(text_obj) = block_text(txn, node) {
        let mut atom_idents = Vec::new();
        let (text, marks) = read_text_data_with_idents(
            txn,
            &text_obj,
            inline_ids_recording().then_some(&mut atom_idents),
        )?;
        Ok(NodeData::Block(BlockData {
            atom_idents,
            id: block_id(node),
            type_name,
            attrs,
            text,
            marks,
        }))
    } else if is_table_map(txn, node) {
        if type_name != TABLE {
            return Err(CollabError::schema(format!(
                "node `{type_name}` carries a table's `rows`"
            )));
        }
        // `read_table_data` enters the table's three levels.
        Ok(NodeData::Table(read_table_data(txn, node)?))
    } else if let Some(content) = node_content(txn, node) {
        let _level = Level::enter(1, &type_name)?;
        // Only the visible children: a void child container is not part of this one
        // (see `is_void`), and a container whose every child is void is void itself.
        let children = read_children(txn, &content)?
            .into_iter()
            .map(|(_, nd)| nd)
            .collect();
        Ok(NodeData::Container {
            type_name,
            attrs,
            children,
        })
    } else {
        Err(CollabError::schema(format!(
            "node `{type_name}` has neither a `text`, a `content` nor a table's `rows`"
        )))
    }
}
