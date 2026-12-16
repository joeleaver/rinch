//! An inline atom's attributes, merged **per attribute**.
//!
//! An inline atom (`image`, `hard_break`) is one U+FFFC char in its block's `Text`
//! carrying the reserved formatting attribute `@atom` (see [`crate::projection`]). That
//! value is the atom's type and attrs **as they were when the char was written** (or
//! moved, below), and its attrs are never rewritten to change one: a change of one attr
//! is one entry of the root map [`ATOMS`] instead (the first one also adds `@id` to the
//! value, see *What a build from before reads*):
//!
//! ```text
//! root Map "atoms"
//!   "<identity>/<attr>" -> Any    // the attr's value; `Undefined` = the attr removed
//! ```
//!
//! An atom reads as its `@atom` value with every entry under its identity laid over
//! it. yrs merges a map per key, so two peers changing **different** attrs of one atom
//! at once (one its `alt`, the other an app's `data-*` attribute) write different keys and both
//! survive; two peers changing the **same** attr write one key, and the replicas
//! converge on one of the two values (last writer wins, yrs's map rule). Before this,
//! `@atom` was the only place the attrs lived, a change rewrote the whole value, and
//! yrs kept one of two concurrent rewrites: one peer's image, whole.
//!
//! The entries are flat keys under one root map, never a map per atom: two peers making
//! the *first* change to one atom at once would each create that atom's map, and yrs
//! keeps one of two maps written under one key, so the other peer's change would be lost
//! exactly as before.
//!
//! ## Identity
//!
//! An atom's **identity** is the yrs id of its char (`"<client>:<clock>"`), which every
//! replica reads the same and which needs nothing written: an atom written before this
//! module existed has one too, so its attrs merge per attribute from its first change on.
//!
//! An identity must stay on **its** atom: an app keys its own data to a picture through
//! an attr of it (a `data-*` attribute), and that shown on another picture is worse
//! than lost.
//! Two things decide which char is which atom, and both ask the model, not the text:
//!
//! * **The text diff** (`projection::text_splice_bounds`) matches an atom's placeholder
//!   only with the same atom: the editor keeps the `Rc` of a node an edit does not
//!   rebuild, so an atom `Node::same_ref` to one before the change is that atom. Every
//!   atom is the same U+FFFC, so a diff by chars alone took a picture inserted right
//!   before another for that other (review of #1503, F2). An atom changed in place (a new
//!   node) is the atom at its place only when the editor **proves** it: the change only
//!   set its attributes (a `SetNodeAttrStep`, which the editor hands over through
//!   `CollabSession::record_local_edit` as the pair of the node before and after it,
//!   so the new node matches only its own old one — review 2 of #1595, G1; when the
//!   document holds the old `Rc` in two places, only while the change left every other
//!   copy where it was — round-3 review of #1595, F2), and both
//!   have one type and one `src`. Anything else is a new char with a new
//!   identity — a `src` change, and a picture pasted over a selected one even with the
//!   same `src` (decision (f), Joe 2026-10-19; before it, "same type and `src`" alone
//!   made a pasted picture the old one, and a peer's node view drawn for the old picture
//!   was handed the pasted one). A peer's concurrent change of the old picture is then
//!   lost, never shown on the pasted one: a wrong attribution is worse than a lost one
//!   (Joe, 2026-10-09). A caller with no proof (`CollabSession::record_local`) keeps the
//!   older rule, type and `src`.
//! * **A move** writes a new char, since yrs has no move: Enter before an image in its
//!   line deletes the image's char and inserts one in the new block, and Backspace
//!   joining the line back does the same. [`carry_over`] hands the new char the old
//!   one's identity, in the `@atom` value's reserved key [`ATOM_ID`], when the model says
//!   it is the same atom (`same_ref`). A peer's concurrent change of the atom's attrs is
//!   an entry under that identity, so it applies to the moved atom as well. When the
//!   model does not say so plainly, nothing is carried and that change is lost.
//!
//! **Leaked values.** yrs extends a formatted range over a peer's concurrent insert at
//! its edge, so an `@atom` value written over a char can show on a char another peer
//! inserts beside it at the same moment. The value names the char it was written for
//! ([`ATOM_FOR`]) beside any [`ATOM_ID`], and an identity is honoured only on that
//! char; and no value written over an existing char holds changed attrs (those are
//! entries). So a leaked copy reads as the attrs the atom was written with, under the
//! char's own identity: never another atom's changes (review 2 of #1503, R2-1).

//! ## What a build from before reads
//!
//! Every atom's value names its char ([`ATOM_FOR`], issue #1851), so a build from
//! before per-attribute merging (#1503) refuses (`unknown reserved key @for`) any
//! document holding an atom a build with #1851 inserted, which poisons its session
//! until it rejoins on an upgraded build (#196). Every peer on a document must run a
//! build with #1503 before any of them runs one with #1851. Before #1851 an atom only
//! ever inserted was written in the old shape (its type and attrs alone), which such a
//! build read. A per-attribute change also marks the atom's char with the reserved
//! formatting attribute [`ATOM_STAMP`], and a move writes `@id`: a build from before
//! refuses those too (`unknown mark type @entries`, `unknown reserved key @id`). Once
//! refused, a document stays refused for such a build (an `@entries` mark can extend
//! over text beside the picture and is not cleared).

//! ## Growth
//!
//! An entry is never removed: one per attr ever changed per atom (an overwritten value
//! is collected by yrs). An atom deleted keeps its entries in the map; each costs a few
//! dozen bytes (measured: the first app attribute of a picture, entry and `@entries` mark,
//! +62 bytes; 200 further `alt` changes of it +38 bytes in all; deleting it 0) and one
//! read per operation that reads the map ([`overlay_scope`]).

mod carry;
mod overlay;
mod scan;
mod write;

pub(crate) use carry::{ModelAtom, carry_over, find_atoms};
pub(crate) use overlay::{
    OverlayCache, counts, invalidate, merged_atoms, overlay_scope, set_counts,
};
#[cfg(feature = "test-util")]
pub(crate) use overlay::{overlay_entry_reads, text_scans};
pub(crate) use scan::{AtomChar, scan_text};
pub(crate) use write::{write_atom_change, write_own_value};

/// The root map holding every atom attribute written after its atom's char.
pub(crate) const ATOMS: &str = "atoms";

/// A reserved formatting attribute (value `true`) over the char of an atom that has
/// [`ATOMS`] entries. This build reads nothing from it ([`scan_text`] skips it); it is
/// there so a build from before per-attribute merging, which reads every formatting
/// attribute as a mark, refuses the document loudly (`unknown mark type`) rather than
/// show the attrs the char was written with and miss the entries (review of #1503,
/// F5). A separate attribute, not a key in the `@atom` value: yrs can extend a
/// formatted range over a peer's concurrent insert at its edge, and a value naming an
/// identity that leaked onto a neighbouring picture would show that picture as this
/// one (measured by the differential, seed 208). A leaked `@entries` is harmless.
pub(crate) const ATOM_STAMP: &str = "@entries";

/// The reserved key in an `@atom` value naming the identity the char carries over from
/// the atom it replaced (a move), or a fresh one (an atom edited apart from a copy).
pub(crate) const ATOM_ID: &str = "@id";

/// The reserved key beside [`ATOM_ID`] naming the char (`"<client>:<clock>"`) the value
/// was written for. yrs extends a formatted range over a peer's concurrent insert at
/// its edge, so a value can leak onto a neighbouring char; an [`ATOM_ID`] is honoured
/// only on the char this names, and a leaked copy is inert (review 2 of #1503, R2-1:
/// an app attribute showed on a picture inserted beside a moved one).
pub(crate) const ATOM_FOR: &str = "@for";
