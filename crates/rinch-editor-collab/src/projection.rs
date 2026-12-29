//! [`CollabDoc`] — the yrs (Yjs) projection of an editor document.
//!
//! The CRDT is **not** the model (design §8). The model lives in `rinch-editor-core`;
//! this is a *projection* of it onto a CRDT so concurrent edits converge. The two are
//! kept byte-for-byte equivalent by the invariant **`model ≡ project(model)`**: every
//! local step is projected onto the CRDT (`crate::project`), every remote CRDT change
//! is rebuilt back into the model ([`crate::remote`]). Convergence then follows from
//! yrs's own convergence.
//!
//! ## Wire shape (rich-text projection)
//!
//! Every model node — at any depth — projects onto the **same** yrs `Map` shape;
//! nesting is just recursion on it. A node is *either* a block (carries a `text`) *or* a
//! container (carries a `content` array of child nodes):
//!
//! ```text
//! root Map "meta"                 // the projection-format marker (see `load`)
//!   "format" -> "rinch-editor-collab/yrs-1"
//!
//! root Array "content"            // a named root type, holding the top-level blocks
//!   Node (Map):
//!     "type"  -> string           // "paragraph" | "heading" | "blockquote" | …
//!                                 // (a "table" has a shape of its own: see below)
//!     "attrs" -> Map<str, Any>    // e.g. heading {"level": 2}, ordered_list {"start": 3}
//!     and then EXACTLY ONE of:
//!       "text"    -> Text         // a textblock's plain text
//!         (marks are the Text's own *formatting attributes*: the attribute key is
//!          the mark type name; its value is `true` for an attr-less mark or a
//!          `Map` of the mark's attrs. A mark of a type that may be on a text
//!          several times has a key of its own, `@mark:<hash>:<type>`, see
//!          `mark_key.rs`. Per the Yjs convention a `null` value
//!          *removes* the format over a range.)
//!       "content" -> Array<Node>  // a container block's child nodes, recursively
//! ```
//!
//! A **leaf block atom** (`horizontal_rule` — a block-level node the schema gives no
//! content at all) is a block whose `text` is simply always **empty**: same `Map`, same
//! `text` key, an empty `Text` object. It needs no wire shape of its own, so the format
//! tag does not move — and that is exactly why the change is **not** backward
//! compatible: a peer built before leaf atoms were in scope carries the same tag,
//! accepts the bytes, and then refuses the rule on read (`Unsupported`), which
//! poisons its session (#196). Loud, not a silent divergence, but a
//! **coordinated upgrade**: every peer on a shared document must run a build with
//! leaf atoms in scope before any of them inserts one. What keeps that empty text *empty* is `reconcile_node`: a node whose type
//! changes into (or out of) a shape with no text is **replaced**, never reconciled in
//! place, so a peer's concurrent typing cannot land in the `Text` of what has become an
//! atom. `build_block` refuses an atom carrying text loudly rather than dropping it,
//! which is the only thing left that a foreign writer could produce.
//!
//! An **inline atom** (`image`, `hard_break` — atomic and contentless, but living
//! *inside* a textblock's inline content) is one **U+FFFC** char in that block's `Text`
//! carrying one reserved formatting attribute:
//!
//! ```text
//!       "text" -> Text            // "look: \u{FFFC} and on"
//!         "@atom" -> Map          // over the U+FFFC char only:
//!                                 //   {"@type": "image", "src": "cat.png", …}
//!                                 //   (+ "@id" for an atom a local change moved)
//! ```
//!
//! …which is the *same* shape as a mark with attrs, deliberately: the atom is a char
//! that happens to be formatted, so every path that already carries a formatted char
//! carries it — `read_text_data` reads it as a `SpanMark` with no case of its own,
//! `splice_min` moves it as text, `resync_marks` diffs it as formatting (per
//! *char* rather than per span, for the reason given there). Its own
//! marks (a link on an image) are ordinary spans over that same char. **Not** a yrs
//! embed, which is the obvious alternative and is still refused: an embed is opaque to
//! `Text::diff`'s string path, to the char/UTF-16 offset arithmetic and to the minimal
//! splice, so every one of those would need a second, parallel implementation — and the
//! model already gives an inline leaf exactly **one** position, which is exactly one
//! char.
//!
//! The pairing is checked both ways and neither half is an error on its own: a U+FFFC
//! with no attribute is text (a user can paste one), and the attribute over any other
//! char is ignored formatting — see `is_atom_char`, which is also where the
//! yrs behaviour that forces that second rule is written down.
//!
//! **An atom's attrs merge per attribute** (`crate::atoms`). The `@atom` value is what
//! the char was *written* with, and its attrs are not rewritten to change one: a change of
//! one attr is one entry of the root map `atoms`, keyed by the atom's identity (its
//! char's yrs id) and the attr, laid over the value on read:
//!
//! ```text
//! root Map "atoms"
//!   "<identity>/<attr>" -> Any    // e.g. "1234:56/alt" -> "the garden"
//! ```
//!
//! So two peers changing different attrs of one image at once (its `alt`, an app's
//! `data-*` attribute) both keep their change, and two changing the same attr converge on one
//! value (the higher client id's). Two identical images side by side are one `@atom`
//! range but two identities, so a change to each is kept too. A change of a node
//! attribute of a *block* (a heading's `level`) was already per key: a block's `attrs`
//! is a map of its own (#193).
//!
//! Which char is which atom is the model's answer, not the text's: the text diff
//! matches an atom only with the same atom (the editor keeps an unchanged node's `Rc`;
//! `text_splice_bounds`), so a picture inserted right before another never takes that
//! other's identity. A local change that **moves** an atom (Enter before an image in
//! its line, Backspace joining it into the line above, a drag) deletes its char and
//! writes a new one, since yrs has no move; the new char's `@atom` value names the
//! identity it takes over under the reserved key `@id`, so a peer's concurrent change of
//! the atom's attrs reaches it where it now is. Before this, a split anywhere before an
//! atom lost such a change (#861's mechanism). A mark change on a moved *text* char is
//! still lost that way, and so is an atom's attr change when the model cannot say which
//! atom moved where (in a table, or in a load or a re-base, which share no node).
//!
//! **Compatibility.** A document written before reads unchanged: an atom with no `@id`
//! is identified by its char, so its attrs merge per attribute from its first change
//! on. Since #1851 every atom a build writes names its own char (`@for`, no `@id`, no
//! entry in `atoms`; see `atoms::write_own_value`), so equal atoms never share
//! formatting markers. A change also marks the atom's char with the reserved formatting
//! attribute `@entries`, and a move writes `@id`. A build from before #1503 refuses all
//! three (`unknown mark type`, `unknown reserved key`), which poisons its session
//! (#196): every peer must be on a #1503 build before any runs #1851. The inline atoms'
//! **coordinated upgrade** again.
//!
//! Wire-compatibly this is **additive**: `FORMAT_TAG` does not move, which also means
//! it needs a **coordinated upgrade**, as the leaf block atoms above do. An older reader
//! meets the attribute as an unknown *mark name* and fails loud in `marks_at`
//! ("unknown mark type `@atom` in CRDT") rather than half-understanding the document.
//! Joining from a snapshot that holds an atom fails that way. A **live** older peer
//! whose session integrates an atom is **poisoned** (#196): `SessionPoisoned`, sticky,
//! inbound *and* outbound, for as long as any atom remains in the shared document (it
//! heals when the last one is deleted). That is the outcome a version bump would have
//! bought for atom documents, at the price of also locking the older reader out of
//! every document with no atom in it — so the tag stays, and every peer on a shared
//! document must run a build with inline atoms in scope before any of them inserts an
//! image or a hard break.
//!
//! A **block quote** (`blockquote`, `block+`) is a container exactly as a list is: a
//! node with a `content` array of child nodes, recursively, so a quote holds paragraphs,
//! headings, code, scene breaks, lists and other quotes, and sits inside list items.
//! No wire shape of its own, so `FORMAT_TAG` does not move, and it is the leaf atoms'
//! **coordinated upgrade** again: a peer built before quotes were in scope reads the
//! container and refuses its type in its `build_node` (`Unsupported`, "container
//! `blockquote` is not a supported list type"), so joining from a snapshot holding a
//! quote fails, and a live older peer that integrates one is poisoned (#196) for as long
//! as the CRDT holds a quote. That can be **for good**: a quote emptied by concurrent
//! deletions is void (below), which no upgraded peer shows and none ever deletes, so an
//! older peer stays refused for the life of the document although no upgraded peer can
//! see a quote in it. Every peer on a shared document must run a build with quotes in
//! scope before any of them wraps a block in one.
//!
//! Two rules keep a converged document one a model can hold, for every container:
//!
//! * **A void container reads as absent** (`is_void`): a container whose children
//!   were all deleted concurrently (two peers each deleting one of a quote's two
//!   paragraphs, or a list's two items) is skipped by the read-back and by every diff
//!   that writes (`read_children` pairs each visible child with its raw index). It
//!   stays in the CRDT, inert, and a peer's concurrent insert into it makes it visible
//!   again. Before this rule two peers deleting a two-item list's items one each
//!   converged on `<ul></ul>`. A peer built before the rule still reads that empty
//!   list; it addresses its own model consistently, so the CRDT still converges, but
//!   its model differs from an upgraded peer's by the empty container, which is one
//!   more reason to upgrade together.
//! * **A container retyped into one that takes different children is replaced**, never
//!   retyped in place (`retype_keeps_identity`): a list made a quote in place would
//!   keep its `content` array, and a peer's concurrent `list_item` would land directly
//!   inside the quote. Only `bullet_list` ↔ `ordered_list` keep their identity.
//!
//! Wrapping a block in a quote (or a list) changes the block's kind at its index, which
//! is a replace: the paragraph is deleted and a quote holding a copy of it inserted. A
//! peer's concurrent typing in that paragraph lands in the deleted one and is lost
//! (yrs has no move between arrays); lifting a block out of a quote is the same trade.
//! Both peers still converge, on the quote.
//!
//! A **table** is the one node with a wire shape of its own: no `text` and no
//! `content`, but a `cols` and a `rows` array naming its columns and rows by id, with
//! every cell keyed by the row and column it starts in, so that a row and a column
//! added at once (or two columns) still make a full grid. Its read is total and always
//! rectangular, by rules that are a pure function of the converged CRDT. The design,
//! the rules and what concurrency can still lose are in `crate::table`. The format
//! tag does not move for it either: a peer built before tables reads a node with
//! neither `text` nor `content` and fails loud (`Schema`), which poisons a live session
//! that integrates one (#196) and fails a join from a snapshot that holds one. Every
//! peer must run a build with tables in scope before any of them inserts a table.
//!
//! One `Text` per textblock with native formatting attributes over it is the
//! *rich-text* model — text and formatting merge independently, which is exactly the
//! "concurrent insert/format" convergence the milestone requires. A textblock keeps its
//! own `Text` object however deeply it is nested, so concurrent edits to *different*
//! list items are edits to *different* `Text` objects and merge without loss.
//!
//! ## Offsets: char in the model, UTF-16 in the CRDT
//!
//! `rinch-editor-core` positions are **Unicode scalars** (chars); yrs offers only
//! `OffsetKind::Bytes` and `OffsetKind::Utf16`, so the document is built with
//! [`OffsetKind::Utf16`](yrs::OffsetKind::Utf16) and every index crossing a `Text` boundary is converted
//! (`u16_offset`). Blocks are small, so the linear walk is cheaper than maintaining a
//! rope mirror. Getting this wrong is silent: yrs snaps an index that lands mid
//! surrogate pair to the nearest boundary rather than erroring, which is why the offset
//! tests use **two** astral characters (one cannot distinguish a correct conversion
//! from a snapped one).
//!
//! ## One transaction per entry point
//!
//! yrs cannot nest transaction acquisitions — a second `transact()`/`transact_mut()`
//! taken while one is live blocks on native and panics on wasm. So the root handle is
//! resolved once at construction (`get_or_insert_array` opens its own transaction) and
//! every public entry point opens **exactly one** transaction and threads it down; the
//! helpers below are free functions taking `&T: ReadTxn` or `&mut TransactionMut`
//! rather than methods that reach for a transaction of their own.
//!
//! ## The broadcast outbox
//!
//! Every committed transaction hands its *own* update to an `observe_update_v1`
//! observer, which parks it in [`CollabDoc`]'s outbox for
//! [`CollabSession::save_incremental`](crate::CollabSession::save_incremental) to drain.
//! A transaction applying *foreign* bytes is tagged `ENGINE_APPLY_ORIGIN` and skipped:
//! those changes are already shared, so re-broadcasting them would echo. Locally
//! projected writes are therefore exactly the broadcasts.
//!
//! Relaying a peer's content onward is the **transport's** job, not the adapter's: a mesh
//! delivers to everyone directly, and a star hub forwards the raw delta bytes it received.
//!
//! The outbox exists because the obvious alternative — diffing against the state vector
//! of the last broadcast — cannot work here. `encode_diff_v1` writes the *complete*
//! delete set regardless of the target state vector, so once a document has seen any
//! deletion every delta re-carries the whole deletion history (growing without bound) and
//! a "nothing new" diff is no longer empty. A transaction's own update is constant-size.
//!
//! ## Scope (design A22)
//!
//! Supported: **flat text-blocks + marks** (`paragraph`/`heading`/`code_block`), the
//! **inline atoms** inside them (`image`/`hard_break` — one placeholder char each), the
//! **leaf block atoms** (`horizontal_rule` — a block-level node with no content at all),
//! the **containers** `bullet_list` / `ordered_list` / `list_item` / `blockquote`,
//! nested into each other and around text-blocks to any depth, and **tables**
//! (`table` / `table_row` / `table_cell` / `table_header_cell`, spans included, cells
//! holding any of the above) whose cells tile their grid.
//!
//! Everything else still **fails loud** with
//! [`CollabError::Unsupported`](crate::error::CollabError::Unsupported) — **never a silent
//! drop**: any other nested block (`task_list`/`task_item`), a table whose cells do not
//! tile a rectangle (a ragged row, overlapping spans), and an embedded value in a
//! block's text, which is not how this projection writes an atom.

use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

use yrs::{ArrayRef, Doc, StateVector};

use rinch_editor_core::{Attrs, NodeType};

use crate::atoms::OverlayCache;
use crate::table::{OversizedTable, TABLE, TableData};

mod build;
mod changed;
mod child_diff;
mod crdt_read;
mod doc;
mod identity;
mod model_read;
mod splice;
mod write;

#[cfg(test)]
mod tests;

pub(crate) use self::build::*;
pub(crate) use self::changed::*;
pub(crate) use self::child_diff::*;
pub(crate) use self::crdt_read::*;
pub(crate) use self::identity::*;
pub(crate) use self::model_read::*;
pub(crate) use self::splice::*;
pub(crate) use self::write::*;

/// What [`CollabDoc::blank`] builds: the document (its observers registered: one fills
/// the outbox, one drops the `atoms` map's read cache), its outbox, that read cache, and
/// the count of transactions that changed the document ([`CollabDoc::epoch`]).
type Blank = (Doc, Outbox, OverlayCache, Arc<AtomicU64>);

/// The key [`CollabDoc::blank`] registers its observers under. They live as long as the
/// document: it is never handed out of this crate, so nothing else holds it, and they go
/// when it drops.
const OBSERVER_KEY: &str = "rinch-editor-collab";

/// yrs key/root names used by the projection.
pub(crate) const CONTENT: &str = "content";
pub(crate) const TYPE: &str = "type";
pub(crate) const ATTRS: &str = "attrs";
pub(crate) const TEXT: &str = "text";
/// The root map holding the projection-format marker, and its one key.
const META: &str = "meta";
const FORMAT: &str = "format";

/// The projection-format marker written into the `meta` root at creation and required
/// by [`CollabDoc::load`]. It identifies bytes as *this* crate's projection at *this*
/// wire version, which is what lets a legitimately empty document (zero content
/// blocks — see [`CollabDoc::load`]) be told apart from a foreign CRDT that merely
/// reinterprets as an empty `content` array.
///
/// Bump the trailing version when the wire shape changes incompatibly: an older peer
/// then refuses the bytes loudly instead of half-understanding them. (Playweft's
/// "wipe, don't convert" precedent — tag every blob, refuse an untagged one.)
const FORMAT_TAG: &str = "rinch-editor-collab/yrs-1";

/// The prefix every name the projection **reserves** inside a block's text begins with.
///
/// A yrs `Text`'s formatting attributes are keyed by *mark type name*, so an attribute
/// the projection adds of its own ([`ATOM_MARK`]) must be a name the schema can never
/// mint. Schema mark names and node attribute names are identifiers (`bold`, `link`,
/// `text_color`, `src`); `@` is not an identifier character in any of them, so a single
/// reserved leading `@` separates the two namespaces for good. Both directions are
/// guarded rather than trusted: [`read_block`] refuses an inline atom whose own attrs
/// carry a reserved key, and [`build_block`] refuses a schema that has minted a mark
/// type in the reserved namespace.
pub(crate) const RESERVED_PREFIX: char = '@';

/// The reserved formatting attribute that turns an [`ATOM_PLACEHOLDER`] char in a
/// block's text into an **inline atom** (`image`, `hard_break`).
///
/// Its value is the atom's attrs in [`encode_mark_value`](crate::attr_value::encode_mark_value)'s ordinary encoding, plus the
/// node type name under [`ATOM_TYPE`] — so it rides the wire as any other mark does and
/// [`read_text_data`] needs no case of its own for it.
pub(crate) const ATOM_MARK: &str = "@atom";

/// The key inside an [`ATOM_MARK`] value carrying the atom's **node type name**
/// (`"image"`). Reserved (see [`RESERVED_PREFIX`]) so it cannot collide with an attr of
/// the atom itself — an `image`'s `src`/`alt`/`title` sit in the same map.
pub(crate) const ATOM_TYPE: &str = "@type";

/// U+FFFC OBJECT REPLACEMENT CHARACTER — the one char an inline atom occupies in a
/// block's projected text, which is also the one model position it occupies
/// (`Node::node_size` of a leaf is 1). The same stand-in `remote::carry::flat_units` already
/// uses when it measures a caret across a line holding an inline leaf.
pub(crate) const ATOM_PLACEHOLDER: char = '\u{FFFC}';

/// Origin tag for a yrs transaction that applies bytes received from a peer, as opposed to
/// one that projects a local edit. The update observer skips these: they are already
/// shared, so putting them in the outbox would echo them back.
///
/// Not to be confused with [`ORIGIN_REMOTE`](crate::ORIGIN_REMOTE), which is a *model*
/// `Transaction` meta key marking the editor-side transaction as remote-originated. Two
/// different mechanisms at two different layers.
pub(crate) const ENGINE_APPLY_ORIGIN: &str = "collabEngineApply";

/// Updates produced by locally-projected transactions, waiting to be broadcast.
///
/// `Arc<Mutex<_>>` rather than `Rc<RefCell<_>>` even though the adapter is single-threaded:
/// the outbox is captured by the update observer, which is held by [`CollabDoc`], so an
/// `Rc` here would make `CollabDoc` — and therefore `CollabSession` — `!Send`. A server
/// holds a session across an `.await`, so that must not happen; the bound is pinned by a
/// static assertion in `lib.rs`.
pub(crate) type Outbox = Arc<Mutex<Vec<Vec<u8>>>>;

/// Lock the outbox, recovering from a poisoned mutex rather than failing on it.
///
/// The guarded value is a plain queue of encoded updates with no invariant spanning it, so
/// a panic elsewhere while the lock was held cannot have left it inconsistent. Both
/// alternatives are worse: the update observer's signature cannot return an error, so it
/// would have to either drop a broadcast silently — the divergence class this adapter
/// exists to prevent — or panic in the middle of a yrs commit.
pub(crate) fn lock_outbox(outbox: &Outbox) -> std::sync::MutexGuard<'_, Vec<Vec<u8>>> {
    outbox
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One coalesced run of a single mark over a block's text (char offsets).
#[derive(Debug, Clone)]
pub(crate) struct SpanMark {
    /// The mark type's name (or a name the projection reserves, [`ATOM_MARK`]).
    pub name: String,
    pub attrs: Attrs,
    pub start: usize,
    pub end: usize,
    /// Whether the mark is written under a key of its own (`crate::mark_key`) rather
    /// than its type's name; read back, whether some of the span is. Not part of
    /// equality: it is the same mark either way.
    pub keyed: bool,
}

impl PartialEq for SpanMark {
    fn eq(&self, other: &Self) -> bool {
        (self.start, self.end) == (other.start, other.end)
            && self.name == other.name
            && self.attrs == other.attrs
    }
}

impl Eq for SpanMark {}

impl SpanMark {
    /// The canonical order of a span list. The attributes decide between two marks of
    /// one type over the same chars that each have a key, which the CRDT hands back in no
    /// order of its own. Two under one name keep the order they are in: only the last is
    /// written, which has to be the one put on last (a link over a link).
    pub(crate) fn order(&self, other: &Self) -> std::cmp::Ordering {
        fn key(m: &SpanMark) -> (usize, usize, &str, Option<&Attrs>) {
            (m.start, m.end, &m.name, m.keyed.then_some(&m.attrs))
        }
        key(self).cmp(&key(other))
    }

    /// The name of the formatting attribute this mark is written under.
    pub(crate) fn wire_key(&self) -> std::borrow::Cow<'_, str> {
        if self.keyed {
            crate::mark_key::mark_key(&self.name, &self.attrs).into()
        } else {
            self.name.as_str().into()
        }
    }
}

/// The plain text of a flat block plus the marks over it, ready to project. A **leaf
/// block atom** (`horizontal_rule`) is the degenerate case: the same struct with an
/// empty `text` and no marks — see [`is_leaf_block_atom`].
#[derive(Debug, Clone)]
pub(crate) struct BlockData {
    pub type_name: String,
    pub attrs: Attrs,
    pub text: String,
    pub marks: Vec<SpanMark>,
    /// The CRDT block this was read from (its node map's yrs item id); `None` for
    /// data taken from the model. Not part of equality: two blocks with the same
    /// content are equal wherever they came from. Read by [`build_block`] for a
    /// leaf block atom while [`CollabDoc::to_doc_with_atom_ids`] records.
    pub id: Option<BlockId>,
    /// The identity (`crate::atoms`) of each inline atom of the text, by char
    /// offset — read only while [`CollabDoc::to_doc_with_all_atom_ids`] records
    /// ([`INLINE_IDS`]), empty otherwise. Not part of equality.
    pub atom_idents: Vec<(usize, Option<String>)>,
}

impl PartialEq for BlockData {
    fn eq(&self, other: &Self) -> bool {
        self.type_name == other.type_name
            && self.attrs == other.attrs
            && self.text == other.text
            && self.marks == other.marks
    }
}

impl Eq for BlockData {}

/// One projectable model node: either a flat block ([`BlockData`] — a text-block, or a
/// leaf block atom with empty text) or a container block (a list, list item or quote) holding
/// child nodes recursively. Structural equality is
/// canonical (marks are sorted in [`read_block`] / [`read_text_data`]), so comparing two
/// `NodeData` trees is the same as comparing the model nodes they came from — the
/// child-list diff in [`reconcile_child_list`] relies on that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NodeData {
    /// A flat text-block (`paragraph`/`heading`/`code_block`): its `text` + marks — or
    /// a leaf block atom (`horizontal_rule`), which is the same thing with no text.
    Block(BlockData),
    /// A container block (`bullet_list`/`ordered_list`/`list_item`/`blockquote`): its
    /// child nodes.
    Container {
        type_name: String,
        attrs: Attrs,
        children: Vec<NodeData>,
    },
    /// A `table`: its rows of cells, each cell holding child nodes. Its wire shape is
    /// its own (see [`crate::table`]).
    Table(TableData),
}

impl NodeData {
    /// The node's type name.
    fn type_name(&self) -> &str {
        match self {
            NodeData::Block(b) => &b.type_name,
            NodeData::Container { type_name, .. } => type_name,
            NodeData::Table(_) => TABLE,
        }
    }

    /// The node's attributes.
    fn attrs(&self) -> &Attrs {
        match self {
            NodeData::Block(b) => &b.attrs,
            NodeData::Container { attrs, .. } => attrs,
            NodeData::Table(t) => &t.attrs,
        }
    }
}

/// The container block types the projection nests (design A22). A container carries a
/// `content` array of child nodes instead of a `text`. Deliberately a whitelist: every
/// other non-text-block node (`task_list`/`task_item`, atoms) stays
/// [`CollabError::Unsupported`](crate::error::CollabError::Unsupported) so an unsupported shape fails loud rather than being
/// silently mangled.
///
/// Every container here requires **at least one** child (`block+`, `list_item+`), which
/// is what [`is_void`] relies on: a container left with no children by concurrent
/// deletions reads as absent rather than as a node no model can hold.
fn is_supported_container(type_name: &str) -> bool {
    matches!(
        type_name,
        "bullet_list" | "ordered_list" | "list_item" | "blockquote"
    )
}

/// Whether a container retyped from `from` to `to` may keep its CRDT identity (its
/// `type` key rewritten in place, its children reconciled), rather than being replaced.
///
/// Only when the two types accept the **same children**: a bullet list toggled to an
/// ordered one. Anywhere else the in-place retype is a hazard under concurrency. A
/// `bullet_list` made a `blockquote` in place keeps its `content` array, and a peer
/// that concurrently appends a `list_item` to that array leaves the converged document
/// with a list item directly inside a quote, a shape no model can hold. Replacing makes
/// the conflict structural instead: the peer's item lands in a node that is gone.
/// Stated over type names because this layer has no schema to ask.
fn retype_keeps_identity(from: &str, to: &str) -> bool {
    let is_list = |t: &str| matches!(t, "bullet_list" | "ordered_list");
    from == to || (is_list(from) && is_list(to))
}

/// Whether projected node data is **void**: a container with no (non-void) children.
///
/// No model can hold one (every [`is_supported_container`] requires a child), and no
/// local edit writes one, but concurrency can leave one in the CRDT: two peers each
/// deleting a different one of a quote's two paragraphs, or a list's two items, delete
/// both. A void container **reads as absent** — [`read_children`] skips it, so it never
/// reaches the model, and every write path addresses children through the same skip
/// (raw indices kept beside the visible ones). It stays in the CRDT, inert: deleting it
/// would race a third peer's concurrent insert into it, and that insert makes it
/// visible again, holding just what was inserted. The rule is a pure function of the
/// converged CRDT, so every replica reads the same document.
///
/// A table is void when it has no live row or no live column (see [`crate::table`]).
fn is_void(nd: &NodeData) -> bool {
    match nd {
        NodeData::Container { children, .. } => children.is_empty(),
        NodeData::Table(t) => t.rows.is_empty() || t.width == 0,
        NodeData::Block(_) => false,
    }
}

/// A **leaf block atom** — a block-level node type that holds no content of its own and
/// is one opaque unit in the document (`horizontal_rule`, the scene break). It projects
/// as a [`NodeData::Block`] whose text is empty.
///
/// Deliberately a *predicate on the schema type*, not a name whitelist like
/// [`is_supported_container`]: "block-level, atomic, holds nothing" is exactly the shape
/// the empty-text projection is faithful to, so an app schema's own leaf block atom is
/// in scope for free, while the three conditions each keep something out —
///
/// * `is_block()` — the **inline** atoms (`image`, `hard_break`) are `is_atom() &&
///   is_leaf()` too, and are in scope by the *other* route ([`is_inline_atom`]): they
///   live inside a textblock's inline content, so they project as a char of its text
///   rather than as a block of their own.
/// * `is_atom()` — an opaque unit, which is what makes "no text, no children" its whole
///   content rather than an erasure of something.
/// * `is_leaf()` — "the content match accepts nothing" (the same source of truth as
///   `Node::node_size`), which is what rules out `blockquote`, tables and `task_item`:
///   they hold block content the projection would silently drop.
///
/// A textblock can be none of these (its content match accepts `text`), so the three
/// never overlap with [`Node::is_textblock`](rinch_editor_core::Node::is_textblock).
pub(crate) fn is_leaf_block_atom(typ: &NodeType) -> bool {
    typ.is_block() && typ.is_atom() && typ.is_leaf()
}

/// An **inline atom** — an atomic, contentless node type that lives *inside* a
/// textblock's inline content (`image`, `hard_break`). It projects as one
/// [`ATOM_PLACEHOLDER`] char in the block's text carrying an [`ATOM_MARK`] attribute.
///
/// The exact complement of [`is_leaf_block_atom`] on its first clause, and a predicate
/// on the schema type for the same reason: "inline, atomic, holds nothing" is the shape
/// the one-char projection is faithful to, so an app schema's own inline atom is in
/// scope for free —
///
/// * `!is_block()` — a *block* atom (`horizontal_rule`) is a block of its own and
///   projects as one, with empty text; it must not become a char inside a neighbour.
/// * `is_atom()` — an opaque unit, which is what makes standing for it with a single
///   char faithful rather than an erasure. It is also what excludes `text`, which is
///   inline and a leaf but is the very thing the placeholder is *not*.
/// * `is_leaf()` — "the content match accepts nothing", so there is no content the one
///   char could be silently dropping.
fn is_inline_atom(typ: &NodeType) -> bool {
    !typ.is_block() && typ.is_atom() && typ.is_leaf()
}

/// A yrs document projecting an editor document.
pub struct CollabDoc {
    /// The yrs document. `pub(crate)` so [`crate::sync`] can drive the transport.
    pub(crate) doc: Doc,
    /// The root `content` array handle. Resolved once at construction: obtaining a root
    /// type opens its own transaction, so doing it lazily inside a live one would
    /// deadlock.
    pub(crate) content: ArrayRef,
    /// Updates from locally-projected transactions, awaiting broadcast.
    pub(crate) outbox: Outbox,
    /// Whether the top-level `content` array holds a **void** container ([`is_void`]).
    /// While it does not, visible block `i` is raw block `i`, and a local edit reads
    /// nothing but the blocks it changed; while it does, every local edit first scans
    /// the top level's shapes to find the raw index of each visible block.
    ///
    /// Only a **remote** merge can change it — no local edit writes a void container or
    /// removes one (the model holds none, and the diff never addresses one) — so it is
    /// computed when bytes arrive ([`CollabDoc::load`], [`CollabDoc::apply_update`]) and
    /// nowhere else. If it were ever stale `false` with a void present, the raw count
    /// would exceed the model's and `project_change`'s count gate would fail loud: a
    /// stall, never a write to the wrong block.
    pub(crate) top_void: bool,
    /// The tables in the CRDT too large to read (`table` rule 5), as the last model
    /// read found them ([`CollabDoc::to_doc`], the join gate). While it is non-empty a
    /// session refuses every local change; see `CollabSession::record_local`.
    pub(crate) oversized: Mutex<Vec<OversizedTable>>,
    /// The last read of the `atoms` map (`crate::atoms::overlay_scope`), dropped by an
    /// observer on the map whenever it changes ([`CollabDoc::blank`]).
    pub(crate) overlay: OverlayCache,
    /// How many transactions have changed the CRDT, local or remote: the update
    /// observer counts every one. A table cell index (`table::locate_cell`) is valid
    /// at one value of it, and is carried to the next only by a write known to leave
    /// its grid alone, so no other write can leave it stale; the document the session
    /// knows its CRDT reads as (`atom_cache::synced`) is valid at one value too.
    pub(crate) epoch: Arc<AtomicU64>,
    /// This document's key in the table cell index, unique in the process.
    pub(crate) uid: u64,
    /// What the last update applied ([`CollabDoc::apply_decoded`]) changed, for the
    /// integrate that follows it (#1241).
    pub(crate) last_apply: Option<crate::sync::AppliedChanges>,
    /// Whether the last local change projected ([`CollabDoc::project_change`]) may have
    /// written, rewritten or removed an atom of either kind: a block it changed holds
    /// one, before or after. `true` until a change says otherwise.
    pub(crate) touched_atoms: bool,
    /// The upper bound of every client's clocks in the updates applied from peers (and
    /// the snapshot loaded): past the store's state vector for a client while a gap in
    /// its clocks is open (review of #1926, `sync::AppliedChanges::spoiled`).
    pub(crate) clocks_seen: StateVector,
}
