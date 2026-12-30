//! Sticky positions: an editor position as a yrs [`StickyIndex`], and back.
//!
//! A model [`Pos`] is an integer into *this* replica's document at *this* moment; any
//! edit before it, local or a peer's, moves what it points at. A deep link (an app
//! pointing at a place inside a document, from outside it) needs an address that
//! follows the text instead. yrs has exactly that: a [`StickyIndex`] names the CRDT
//! *item* next to a position, so it resolves to wherever that character is now, on any
//! replica, after any merge.
//!
//! ## The encoding is plain yrs, on purpose
//!
//! [`CollabDoc::sticky_index`] returns [`StickyIndex::encode_v1`] of an index created on
//! the `text` [`TextRef`] of the textblock holding the position (the wire shape in
//! [`crate::projection`]), and nothing else: no wrapper, no version byte, no block
//! path. So an app can resolve the bytes **without an editor**, with yrs alone, against
//! any replica of the document: [`StickyIndex::decode_v1`](yrs::updates::decoder::Decode::decode_v1), then
//! [`StickyIndex::get_offset`], then check that `offset.branch` is the `text` of a live
//! textblock under the `content` root. The index is in UTF-16 code units, as every
//! index of this projection is (`OffsetKind::Utf16`) — **but only if the resolver's
//! own `yrs::Doc` was built for it**. The offset kind belongs to each `Doc`, not to
//! the bytes, and [`yrs::Doc::new`] defaults to `OffsetKind::Bytes`, under which
//! `get_offset` answers in UTF-8 bytes: a consistent offset (yrs 0.28 converts the
//! index's place inside its item with the same unit as the items to its left), but
//! not one this projection, or an editor position, can use without converting it.
//! Build the resolver's replica as the adapter builds its own:
//!
//! ```
//! use yrs::{Doc, OffsetKind, Options};
//! let doc = Doc::with_options(Options {
//!     offset_kind: OffsetKind::Utf16,
//!     ..Default::default()
//! });
//! # let _ = doc;
//! ```
//!
//! [`CollabDoc::sticky_index`]'s association is [`Assoc::After`] (the index sticks to the character that
//! *starts* at the position), except at the very end of a text, where there is no such
//! character and it is [`Assoc::Before`] (it sticks to the last one). An empty text has
//! neither, and yrs then names the `Text` itself (`IndexScope::Nested`), which resolves
//! to its start.
//! [`CollabDoc::sticky_index_with`] takes the association ([`StickyAssoc`]).
//!
//! ## What a sticky index survives, and what it does not
//!
//! * Any insert or delete elsewhere, local or merged from a peer: it moves with its
//!   character.
//! * Its own character deleted: it resolves to the place where that character was
//!   (yrs keeps the tombstone), which is the neighbouring position.
//! * Its **whole block deleted**, or its character **moved to another block**: `None`
//!   from [`CollabDoc::resolve_sticky`]. An index made by [`CollabDoc::sticky_index_with`]
//!   carries, after the yrs bytes, an index on its block's entry in each parent array
//!   (a deleted block's characters are garbage-collected with it, so nothing else
//!   says where they were, but its entry stays in a live parent array as a
//!   tombstone), and [`CollabDoc::locate_sticky`] resolves it to the place the block
//!   stood, marked displaced.
//!   The projection has no "move": joining two blocks deletes one block's `Text` and
//!   re-inserts its characters into the other (the one holding more of the joined
//!   text keeps its own), and splitting a block deletes its shorter half from the
//!   `Text` and inserts it into a new one (the tail, on a tie; see
//!   `write_child_diff`, #1850). A sticky index on the moved
//!   characters then points into a deleted `Text` (joined) or at a tombstone at the
//!   split point (split, which resolves to the edge of the kept half).
//! * **An edit next to its block** can end it even though the block's own text did
//!   not change, at the top level and inside a list, a quote or a cell alike: toggling
//!   a bullet list on a paragraph, or wrapping it in a quote (the node's kind changes,
//!   so the block is replaced whole), gives `None`; lifting it out of a quote or a list
//!   is the same replace. Enter at the start of a paragraph (a new empty paragraph
//!   above it) and Backspace deleting an empty line above it keep its indexes: the
//!   projection inserts or deletes the empty block and leaves the paragraph's `Text`
//!   in place (#1850, #917).

//!
//! ## Why the model document is a parameter
//!
//! The CRDT does not know model positions: a model position counts open and close
//! tokens of nodes, and how many a node has is the schema's business (a leaf block
//! atom has none). So both directions take the model document the CRDT projects, and
//! use the one fact that makes the mapping cheap: **the projection mirrors the model's
//! tree index for index** (`model ≡ project(model)`), so the child indices on the path
//! from the root to a textblock name the same node in both. Each step of the walk
//! checks the node type, and the textblock's text is compared with the CRDT's, so a
//! model that is not the one this CRDT projects gives `None` rather than a position in
//! the wrong place. Inline atoms (`image`, `hard_break`) are one char in the CRDT's text
//! and one position in the model, so they need nothing of their own.
//!
//! A table's rows and cells are not content arrays in the CRDT: the walk reads them
//! off the table's grid (`table::cell_maps`), in the model's order. A **filler** cell
//! (one the read supplies for a slot no cell covers, which the CRDT does not hold) has
//! no text behind it, so a position in one has no sticky index.
//!
//! "Index for index" counts **visible** children: a container emptied by concurrent
//! deletions stays in the CRDT but reads as absent (see `projection::is_void`), so both
//! walks skip it, or every index after it would name the wrong block.
//!
//! The one block with no CRDT behind it is the starter paragraph of a CRDT holding
//! zero blocks (see [`CollabDoc::to_doc`]): positions in it have no sticky index.

use crate::table::{Grid, is_table_map};

use yrs::updates::encoder::Encode;
use yrs::{
    Array, ArrayRef, Assoc, IndexedSequence, MapRef, Out, ReadTxn, StickyIndex, TextRef, Transact,
};

use rinch_editor_core::{Node, Pos, ResolvedPos, Schema};

use crate::error::Result;
use crate::projection::{CollabDoc, block_text, model_view, node_content, node_type, u16_offset};

mod format;
mod locate;
#[cfg(test)]
mod tests;
mod walk;

pub(crate) use walk::{char_offset, textblock_ranges};

use format::{
    TRAILER_MAGIC, TRAILER_VERSION, decode_yrs_index, fnv1a, parse_anchor, write_uvarint,
};
use locate::{LiveIndex, locate_one, location};
use walk::{resolve_text_index, visible_child_at};

/// Which character a sticky index holds on to, at the position it was made for.
///
/// For a **range** (a comment's span, a highlight), make two indexes: the start with
/// [`StickyAssoc::After`] and the end with [`StickyAssoc::Before`]. Text typed at
/// either edge then lands outside the range, and each end resolves on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum StickyAssoc {
    /// The character that starts at the position (yrs [`Assoc::After`]): text inserted
    /// at the position lands before the index. At the very end of a text, where there
    /// is no such character, the last one is held instead ([`Assoc::Before`]). The
    /// default, and what [`CollabDoc::sticky_index`] uses.
    #[default]
    After,
    /// The character that ends at the position (yrs [`Assoc::Before`]): text inserted
    /// at the position lands after the index. At the very start of a text yrs names the
    /// text itself, which resolves to its start.
    Before,
}

/// Where a sticky index points now: [`CollabDoc::locate_sticky`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct StickyLocation {
    /// The model position, always inside a textblock.
    pub pos: Pos,
    /// The child indices from the document root to the textblock holding [`Self::pos`]:
    /// `path[0]` is the top-level block's index.
    pub path: Vec<usize>,
    /// The index's own block is gone from the model (deleted, joined into another
    /// block, replaced by a list toggle or an undone deletion, in a table cell whose
    /// row or column was deleted), so [`Self::pos`] is the nearest place in a surviving
    /// textblock to where that block stood, not the character the index was made for.
    /// `false` when the index resolved to its character (or, for a deleted character,
    /// to where that character was inside its live block).
    /// Never `true` for a block still in the CRDT that the model cannot show (a table
    /// too large to read): that index is not located at all.
    pub displaced: bool,
}

/// The bytes of [`CollabDoc::sticky_index_with`]: `sticky`, then the trailer naming the
/// `entries` of its block and the containers around it in their parent arrays, outermost
/// first.
pub(crate) fn anchor_bytes(sticky: &StickyIndex, entries: &[StickyIndex]) -> Vec<u8> {
    let mut bytes = sticky.encode_v1();
    bytes.extend_from_slice(&TRAILER_MAGIC);
    bytes.push(TRAILER_VERSION);
    write_uvarint(&mut bytes, entries.len() as u64);
    for entry in entries.iter().rev() {
        let encoded = entry.encode_v1();
        write_uvarint(&mut bytes, encoded.len() as u64);
        bytes.extend_from_slice(&encoded);
    }
    let hash = fnv1a(&bytes);
    bytes.extend_from_slice(&hash.to_be_bytes());
    bytes
}

impl CollabDoc {
    /// The sticky index of model position `pos` of `doc`: an address that follows its
    /// character through every later edit, on this replica or any other, for deep
    /// links. [`Self::resolve_sticky`] turns it back into a position.
    ///
    /// **The bytes are plain yrs**, so an app can resolve them without an editor: a
    /// [`StickyIndex`] in its v1 encoding ([`StickyIndex::encode_v1`]), created with
    /// [`IndexedSequence::sticky_index`] on the `text` [`TextRef`] of the textblock
    /// holding `pos` (the wire shape in [`crate::projection`]), at the position's
    /// UTF-16 offset in that text. The association is [`Assoc::After`] (the character
    /// that starts at `pos`), except at the very end of a text, where it is
    /// [`Assoc::Before`] (the last character); an empty text has neither and yrs then
    /// names the `Text` itself. No wrapper, no version byte. To resolve with yrs
    /// alone: [`StickyIndex::decode_v1`](yrs::updates::decoder::Decode::decode_v1), [`StickyIndex::get_offset`] on a transaction
    /// of any replica, then check that `offset.branch` is the `text` of a block still
    /// under the `content` root (a deleted block's text is not); `offset.index` is a
    /// UTF-16 offset into that text **provided the resolver's `yrs::Doc` was built
    /// with `Options { offset_kind: OffsetKind::Utf16, .. }`**. The offset kind is per
    /// `Doc` and not in the bytes, and a default [`yrs::Doc::new`] (`OffsetKind::Bytes`)
    /// gives a UTF-8 byte offset into the text instead: consistent, but not the unit of
    /// this projection or of an editor position.
    ///
    /// It follows its character through any edit elsewhere; a deleted character
    /// resolves to where it was; it ends with its block. The projection has no
    /// "move", so a block whose text a **join** writes into the other ends it too,
    /// and a **split** that writes its half anew leaves it at the split point. Enter at the start of its
    /// paragraph and deleting an empty line above it keep it (#1850); toggling a list
    /// on its paragraph ends it.
    ///
    /// An index that must outlive its block is made by [`Self::sticky_index_with`],
    /// which also takes the association.
    ///
    /// `doc` must be the model document this CRDT projects (the editor's current
    /// document, or [`Self::to_doc`] of a loaded replica): the projection mirrors the
    /// model's tree index for index, which is how the textblock is found. `None` when:
    ///
    /// * `pos` is out of range, or not inside a textblock (between blocks, say);
    /// * the textblock has no CRDT behind it: the starter paragraph of an empty CRDT,
    ///   or a `doc` that is not the one this CRDT projects (a node type or the
    ///   block's text differs along the way).
    pub fn sticky_index(&self, doc: &Node, pos: Pos) -> Option<Vec<u8>> {
        self.make_sticky(doc, pos, StickyAssoc::After, false)
    }

    /// A sticky index of model position `pos` of `doc` that holds the character
    /// `assoc` names and **survives the deletion of its block**:
    /// [`Self::locate_sticky`] then resolves it to the nearest surviving place, marked
    /// [`StickyLocation::displaced`].
    ///
    /// **Treat the bytes as opaque**: store them, copy them, compare them for equality,
    /// and hand them back to [`Self::locate_sticky`] (or the session's and the editor
    /// handle's equivalents); do not build or edit them. They start with exactly the
    /// plain yrs [`StickyIndex`] (v1) that [`Self::sticky_index`] documents, with
    /// `assoc`'s association, so an app can still resolve the *character* with yrs
    /// alone: [`StickyIndex::decode_v1`](yrs::updates::decoder::Decode::decode_v1) reads the index and, in the yrs this crate
    /// builds with, ignores what follows (pinned by a test, since it is yrs's behaviour
    /// and not a yrs promise). A trailer follows, because the CRDT forgets which block
    /// a deleted block's characters were in (yrs garbage-collects them with it), while
    /// the block's own entry in its parent array stays there as a tombstone. Version 1
    /// of the trailer is `b"RS"`, a version byte (`1`), an unsigned LEB128 count, then
    /// for each array on the way from the textblock up to the `content` root,
    /// innermost first, an unsigned LEB128 length and a v1 yrs [`StickyIndex`] on that
    /// array, [`Assoc::After`], naming the block's (or its container's) entry there;
    /// and last a big-endian 32-bit FNV-1a hash of every byte before it, the yrs index
    /// included. [`Self::locate_sticky`] refuses (`None`) bytes whose trailer does not
    /// check out: a wrong magic, version or hash, a malformed entry, or entries that do
    /// not form the chain from the block up to the root. The hash is a 32-bit check
    /// against accidental damage, not tamper-proofing: bytes edited on purpose with the
    /// hash recomputed can name another place.
    ///
    /// The bytes name CRDT items, not text: they resolve in any replica grown from the
    /// same CRDT (a snapshot loaded elsewhere included) and in no other, and anything
    /// that writes the document as new items (a load while collaborating, a new host
    /// session from the model, the re-base that ends an outbound stall) loses them. A table's rows and cells are
    /// not arrays and have no entry; the table itself has one in the array that holds
    /// it.
    ///
    /// `None` exactly when [`Self::sticky_index`] is `None`.
    pub fn sticky_index_with(&self, doc: &Node, pos: Pos, assoc: StickyAssoc) -> Option<Vec<u8>> {
        self.make_sticky(doc, pos, assoc, true)
    }

    fn make_sticky(
        &self,
        doc: &Node,
        pos: Pos,
        assoc: StickyAssoc,
        trailer: bool,
    ) -> Option<Vec<u8>> {
        let rp = doc.resolve(pos).ok()?;
        let txn = self.doc.transact();
        let (text, entries) = self.stored_text(&txn, &rp, trailer)?;
        // The block as the model reads it: a converted break or a dropped atom (#1227)
        // makes a model offset name another stored offset.
        let (crdt_text, view) = model_view(&txn, &text, rp.parent())?;
        let at = u16_offset(&crdt_text, view.stored_at(rp.parent_offset()));
        let sticky = match assoc {
            // At the end of a text (including the only offset of an empty one) there
            // is no character to stick to. yrs then answers `After` with an index on
            // the `Text` itself, which follows whatever is appended later (yrs 0.28, as
            // Yjs does; 0.27 answered none). That is not this position: `Before` sticks
            // to the last character, or names the `Text`'s start when there is none.
            StickyAssoc::After => text
                .sticky_index(&txn, at, Assoc::After)
                .filter(|sticky| sticky.id().is_some())
                .or_else(|| text.sticky_index(&txn, at, Assoc::Before))?,
            // `Before` at offset 0 names the `Text` itself (its start).
            StickyAssoc::Before => text.sticky_index(&txn, at, Assoc::Before)?,
        };
        Some(match trailer {
            true => anchor_bytes(&sticky, &entries),
            false => sticky.encode_v1(),
        })
    }

    /// The cell maps of the table node map `table` ([`crate::table::grid`]).
    pub(crate) fn grid<T: ReadTxn>(&self, txn: &T, table: &MapRef) -> Result<Grid> {
        crate::table::grid(txn, self.uid, self.epoch(), table)
    }

    /// The CRDT text of the textblock the model position `rp` is in, and with `trailer`
    /// the block's entries in their parent arrays, outermost first. `None` outside a
    /// textblock, or where the CRDT does not hold what the model shows.
    pub(crate) fn stored_text<T: ReadTxn>(
        &self,
        txn: &T,
        rp: &ResolvedPos,
        trailer: bool,
    ) -> Option<(TextRef, Vec<StickyIndex>)> {
        if !rp.parent().is_textblock() {
            return None;
        }
        // Walk the child indices from the root to the textblock, which name the same
        // nodes in the projection.
        //
        // A table is the one node whose children are not a content array: its rows and
        // cells are read off the table's grid (`table::cell_maps`), and a filler cell
        // (one the CRDT does not hold) has no text to stick to.
        enum Level {
            List(ArrayRef),
            Table(Grid),
            Row(Grid, usize),
        }
        let mut level = Level::List(self.content.clone());
        let mut text: Option<TextRef> = None;
        // The entries in their parent arrays, outermost first.
        let mut entries: Vec<StickyIndex> = Vec::new();
        for depth in 0..rp.depth() {
            let index = rp.index(depth);
            let model_node = rp.node(depth + 1);
            let map = match level {
                Level::List(list) => {
                    // As many children as the model shows: none is void, and only the
                    // one asked for is read.
                    let (map, raw) = if list.len(txn) as usize == rp.node(depth).child_count() {
                        let Out::YMap(map) = list.get(txn, index as u32)? else {
                            return None;
                        };
                        (map, index as u32)
                    } else {
                        visible_child_at(txn, &list, index)?
                    };
                    if trailer {
                        entries.push(list.sticky_index(txn, raw, Assoc::After)?);
                    }
                    map
                }
                Level::Table(rows) => {
                    if model_node.type_name() != "table_row" {
                        return None;
                    }
                    level = Level::Row(rows, index);
                    continue;
                }
                Level::Row(rows, row) => rows.get(row)?.get(index)?.clone()?,
            };
            if node_type(txn, &map)? != model_node.type_name() {
                return None;
            }
            if depth + 1 == rp.depth() {
                text = Some(block_text(txn, &map)?);
                break;
            }
            level = if is_table_map(txn, &map) {
                Level::Table(self.grid(txn, &map).ok()?)
            } else {
                Level::List(node_content(txn, &map)?)
            };
        }
        Some((text?, entries))
    }

    /// Where the sticky index `bytes` (from [`Self::sticky_index`], on this replica or
    /// any other) points now, as a model position of `doc`, the model document this
    /// CRDT projects.
    ///
    /// `None` when the bytes do not decode, when the item they name is unknown here
    /// (a peer's edit not merged yet) or garbage-collected, when it is not in the text
    /// of a **live** textblock (its block was deleted, or it names something that is
    /// not a textblock's text at all), or when `doc` is not the document this CRDT
    /// projects. [`Self::locate_sticky`] answers a deleted block's index too.
    pub fn resolve_sticky(&self, doc: &Node, bytes: &[u8]) -> Option<Pos> {
        let (sticky, _) = decode_yrs_index(bytes)?;
        let txn = self.doc.transact();
        resolve_text_index(&txn, self, doc, &sticky).map(|(pos, _)| pos)
    }

    /// Where the sticky index `bytes` (from [`Self::sticky_index_with`] or
    /// [`Self::sticky_index`], on this replica or any other) points now in `doc`, the
    /// model document this CRDT projects, with the path of the textblock it is in.
    ///
    /// While its character's block is in the CRDT this is [`Self::resolve_sticky`]'s
    /// answer, with [`StickyLocation::displaced`] `false`. When the block is gone from
    /// the CRDT — deleted, joined into the block before it (the projection has no
    /// move), or replaced (a list toggled on it, a deletion undone: both write the
    /// block's text as new characters, so the index stays displaced afterwards) — an
    /// index made by [`Self::sticky_index_with`] resolves to the place that block
    /// stood, at the innermost level whose array still holds its entry, and
    /// `displaced` is `true`: the end of the last textblock before that place, or the
    /// start of the first one after it when there is none before. When the entry
    /// still lives (the block's table row went, the table did not), the start of the
    /// first textblock in that block is taken instead. An index from
    /// [`Self::sticky_index`] carries no trailer, so its deleted block gives `None`.
    ///
    /// `None` also when the bytes do not decode or their trailer does not check out
    /// (see [`Self::sticky_index_with`]), when an item they name is not merged here yet
    /// (a peer's edit), when the block is in the CRDT but the model cannot show it (a
    /// table too large to read, shown as a placeholder), or when `doc` is not the
    /// document this CRDT projects. `displaced` is never `true` for a block that is
    /// still in the CRDT.
    ///
    /// So `None` means "not locatable now", which can change (an unmerged edit, a
    /// placeholder table, a stalled or poisoned session at the session level, a
    /// mismatched `doc`) or not (damaged or foreign bytes); `displaced` means the
    /// block is gone.    ///
    /// One call searches the CRDT until it finds the block, and reads all of it when
    /// the block is gone; [`Self::locate_sticky_many`] locates any number of indexes
    /// in one read.
    pub fn locate_sticky(&self, doc: &Node, bytes: &[u8]) -> Option<StickyLocation> {
        self.locate_with_place(doc, bytes).map(|(at, _)| at)
    }

    /// The common case of [`Self::locate_sticky`], with no index of the whole CRDT: the
    /// character is in a block the model shows, found by a search that stops there.
    /// `Some(None)` when it is not; `None` when the bytes are not an index of this
    /// document.
    fn locate_live(&self, doc: &Node, bytes: &[u8]) -> Option<Option<StickyLocation>> {
        let (primary, entries) = parse_anchor(bytes)?;
        let txn = self.doc.transact();
        let Some((pos, owner)) = resolve_text_index(&txn, self, doc, &primary) else {
            return Some(None);
        };
        let chained = entries.first().is_none_or(|e| e.id().copied() == owner);
        chained.then(|| Some(location(doc, pos, false)))
    }

    /// [`Self::locate_sticky`] for every index of `anchors`, in order, in one walk of
    /// the CRDT and the model: for an app that resolves many anchors at once (every
    /// comment of a document, every layout).
    pub fn locate_sticky_many(&self, doc: &Node, anchors: &[&[u8]]) -> Vec<Option<StickyLocation>> {
        let txn = self.doc.transact();
        let index = LiveIndex::build(&txn, &self.content);
        let mut textblocks = None;
        anchors
            .iter()
            .map(|bytes| locate_one(&txn, &index, doc, &mut textblocks, bytes))
            .map(|found| found.map(|(at, _)| at))
            .collect()
    }

    /// [`Self::locate_sticky`], and for an index whose block is gone the position between
    /// nodes where that block stood.
    pub(crate) fn locate_with_place(
        &self,
        doc: &Node,
        bytes: &[u8],
    ) -> Option<(StickyLocation, Option<usize>)> {
        if let Some(found) = self.locate_live(doc, bytes)? {
            return Some((found, None));
        }
        let txn = self.doc.transact();
        let index = LiveIndex::build(&txn, &self.content);
        locate_one(&txn, &index, doc, &mut None, bytes)
    }

    /// [`Self::locate_sticky`] without an editor: reads this replica's model document
    /// ([`Self::to_doc`]) and locates `bytes` in it. For a server or a tool holding
    /// only the CRDT bytes: `CollabDoc::load(&crdt)?.locate_sticky_in(&schema, &sticky)`.
    ///
    /// `Err` when the replica does not read as a document of `schema`.
    pub fn locate_sticky_in(
        &self,
        schema: &Schema,
        bytes: &[u8],
    ) -> Result<Option<StickyLocation>> {
        Ok(self
            .locate_sticky_many_in(schema, &[bytes])?
            .pop()
            .flatten())
    }

    /// [`Self::locate_sticky_many`] without an editor, as [`Self::locate_sticky_in`].
    pub fn locate_sticky_many_in(
        &self,
        schema: &Schema,
        anchors: &[&[u8]],
    ) -> Result<Vec<Option<StickyLocation>>> {
        let doc = self.to_doc(schema)?;
        Ok(self.locate_sticky_many(&doc, anchors))
    }
}
