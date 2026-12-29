//! `NodeData` built back into a model node (the inbound build), and the text view over a
//! block's stored chars.

use yrs::{ReadTxn, TextRef};

use rinch_editor_core::{Fragment, Mark, Node, NodeType, Schema};

use crate::error::{CollabError, Result};
use crate::table::TABLE;

use super::*;

// --- NodeData → model ----------------------------------------------------------

/// Rebuild a model node from projected [`NodeData`], recursing into containers.
/// The inbound scope guard (A22) is shared with the outbound [`read_node`]: a container
/// type must be one [`is_supported_container`] permits, so a peer CRDT can never
/// materialize an out-of-scope shape here even though [`Schema::create_node`] would
/// happily build one.
pub(super) fn build_node(schema: &Schema, nd: &NodeData) -> Result<Node> {
    match nd {
        NodeData::Block(b) => build_block(schema, b),
        NodeData::Container {
            type_name,
            attrs,
            children,
        } => {
            if !is_supported_container(type_name) {
                return Err(CollabError::unsupported(format!(
                    "container `{type_name}` is not a supported container type in the CRDT"
                )));
            }
            let mut kids = Vec::with_capacity(children.len());
            for c in children {
                kids.push(build_node(schema, c)?);
            }
            schema
                .create_node(type_name, attrs.clone(), Fragment::from_children(kids))
                .map_err(CollabError::from)
        }
        NodeData::Table(t) => {
            let mut rows = Vec::with_capacity(t.rows.len());
            for row in &t.rows {
                let mut cells = Vec::with_capacity(row.cells.len());
                for cell in &row.cells {
                    let mut blocks = Vec::with_capacity(cell.children.len());
                    for c in &cell.children {
                        blocks.push(build_node(schema, c)?);
                    }
                    cells.push(
                        schema
                            .create_node(
                                &cell.type_name,
                                cell.attrs.clone(),
                                Fragment::from_children(blocks),
                            )
                            .map_err(CollabError::from)?,
                    );
                }
                rows.push(
                    schema
                        .create_node(
                            "table_row",
                            row.attrs.clone(),
                            Fragment::from_children(cells),
                        )
                        .map_err(CollabError::from)?,
                );
            }
            schema
                .create_node(TABLE, t.attrs.clone(), Fragment::from_children(rows))
                .map_err(CollabError::from)
        }
    }
}

/// Rebuild a model textblock node from projected block data: split the text into runs
/// at mark boundaries, build a text node per run, assemble the block. A leaf block atom
/// takes the short path — an empty fragment, since it has no content to run-split.
///
/// A char that is an inline atom ([`is_atom_char`]) breaks every run and becomes a node
/// of its own, carrying whatever real marks cover it.
///
/// **The read is normalised to the block's type** (#1227). A textblock is retyped in
/// place ([`reconcile_node`] rewrites its `type` key and keeps its `Text`, so a peer's
/// concurrent typing survives a paragraph → code block change), and a peer's concurrent
/// formatting and inline atoms merge into that `Text` all the same: a paragraph made a
/// code block while a peer bolds a char and inserts a hard break converges on a bold
/// mark and a `hard_break` in a `code_block`, which allows neither. So a mark the type
/// does not allow is not read ([`marks_at`]), and an inline atom it does not accept is
/// read as ProseMirror's `setBlockType` (`clearIncompatible`) would leave it: a
/// `hard_break` in a [`code`](rinch_editor_core::NodeSpec::code) block is the line break
/// `"\n"`, any other is dropped ([`char_kind`]). Every replica reads the same CRDT, so
/// this converges by construction. The stored text keeps the hidden atoms; a local edit
/// of the block is diffed as the block reads ([`TextView`], `reconcile_read_text`) and
/// clears the stray marks.
pub(super) fn build_block(schema: &Schema, b: &BlockData) -> Result<Node> {
    // Inbound scope guard (A22): a peer CRDT must not be able to materialize a
    // non-flat block here — `create_node` would happily build a `blockquote`/`list`,
    // silently breaking the flat-only invariant the outbound `read_block` enforces.
    let typ = schema.node_type(&b.type_name).ok_or_else(|| {
        CollabError::unsupported(format!("unknown block type `{}` in CRDT", b.type_name))
    })?;
    if is_leaf_block_atom(typ) {
        // The atom's whole content is that it has none, so build it from an empty
        // fragment rather than from text runs. Text on an atom means the CRDT holds
        // something this cannot represent: `reconcile_node` replaces a node rather than
        // let a live `Text` survive a type change into an atom, so the only writer that
        // can produce it is a foreign or corrupt one — and dropping it silently is the
        // divergence class A22 exists to kill.
        if !b.text.is_empty() || !b.marks.is_empty() {
            return Err(CollabError::unsupported(format!(
                "leaf block atom `{}` carries text in the CRDT ({} char(s), {} mark \
                 span(s)); an atom has no content",
                b.type_name,
                b.text.chars().count(),
                b.marks.len()
            )));
        }
        note_atom_id(b.id);
        return schema
            .create_node(&b.type_name, b.attrs.clone(), Fragment::empty())
            .map_err(CollabError::from);
    }
    if !typ.is_textblock() {
        return Err(CollabError::unsupported(format!(
            "block `{}` is not a flat text-block or a leaf block atom (nested blocks are \
             not yet supported)",
            b.type_name
        )));
    }
    // A schema that has minted a mark type in the reserved namespace would make an
    // atom's attribute indistinguishable from one of its marks, in both directions.
    // Checked here, the one place with a schema in hand, rather than assumed.
    if schema.mark_type(ATOM_MARK).is_some() {
        return Err(CollabError::schema(format!(
            "the schema defines a mark type named `{ATOM_MARK}`, which the projection \
             reserves for inline atoms"
        )));
    }
    let chars: Vec<char> = b.text.chars().collect();
    // What each char reads as in a block of this type (#1227): an inline atom the
    // block does not accept is a line break or nothing, never a node it cannot hold.
    let kinds = chars
        .iter()
        .enumerate()
        .map(|(i, &c)| char_kind(schema, typ, &b.marks, &chars, i, c))
        .collect::<Result<Vec<CharKind>>>()?;
    let mut runs: Vec<Node> = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        match kinds[i] {
            CharKind::Gone => {
                i += 1;
                continue;
            }
            // An inline atom: one placeholder char carrying the reserved attribute,
            // built as its own node with whatever real marks cover that char. One node
            // **per char**, never per span: `push_mark_span` coalesces two adjacent
            // identical atoms (two hard breaks, the same image twice) into a single
            // two-char span, and those are two nodes.
            CharKind::Atom => {
                let span = atom_span_at(&b.marks, i).expect("is_atom_char found one");
                if inline_ids_recording() {
                    note_inline_id(
                        b.atom_idents
                            .iter()
                            .find(|(at, _)| *at == i)
                            .and_then(|(_, id)| id.clone()),
                    );
                }
                runs.push(build_inline_atom(
                    schema,
                    span,
                    marks_at(schema, &b.type_name, &b.marks, i)?,
                )?);
                i += 1;
                continue;
            }
            CharKind::Text(_) => {}
        }
        // Otherwise a run of text: extend while the mark set holds and no atom starts.
        // A dropped atom inside the run is stepped over, so the text around it is one
        // node, as the model would hold it.
        let cur = marks_at(schema, &b.type_name, &b.marks, i)?;
        let mut s = String::new();
        while i < chars.len() {
            match kinds[i] {
                CharKind::Gone => i += 1,
                CharKind::Text(c)
                    if same_mark_set(&cur, &marks_at(schema, &b.type_name, &b.marks, i)?) =>
                {
                    s.push(c);
                    i += 1;
                }
                _ => break,
            }
        }
        runs.push(schema.text_with_marks(&s, cur).map_err(CollabError::from)?);
    }
    let attrs = b.attrs.clone();
    schema
        .create_node(&b.type_name, attrs, Fragment::from_children(runs))
        .map_err(CollabError::from)
}

/// What one char of a textblock's CRDT text reads as in the model (see [`build_block`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CharKind {
    /// A text char: the char itself, or `'\n'` for a line break in a code block.
    Text(char),
    /// An inline atom the block accepts, built as a node of its own.
    Atom,
    /// An inline atom the block does not accept and has no text for: not read.
    Gone,
}

/// What char `i` (`c`) of a block of type `typ` reads as (#1227), in [`build_block`]: an
/// atom of a type the schema does not know, or that is not an inline atom, stays
/// [`CharKind::Atom`] so that [`build_inline_atom`] fails loud on it as before; anything
/// else is [`kind_in`]'s answer.
fn char_kind(
    schema: &Schema,
    typ: &NodeType,
    spans: &[SpanMark],
    chars: &[char],
    i: usize,
    c: char,
) -> Result<CharKind> {
    if !is_atom_char(spans, chars, i) {
        return Ok(CharKind::Text(c));
    }
    let span = atom_span_at(spans, i).expect("is_atom_char found one");
    let (type_name, _) = atom_span_type(span)?;
    match schema.node_type(&type_name) {
        Some(atom_type) if is_inline_atom(atom_type) => Ok(kind_in(typ, spans, chars, i, c)),
        _ => Ok(CharKind::Atom),
    }
}

/// What char `i` (`c`) of a textblock's stored text reads as in a block of type `typ`
/// (#1227), with no schema in hand. A char that is not an inline atom
/// ([`is_atom_char`]) is text; an atom the block's content expression accepts is an
/// atom. One it does not accept is a `'\n'` when it is a `hard_break` and the block is
/// a [`code`](rinch_editor_core::NodeSpec::code) block that takes text (ProseMirror's
/// `linebreakReplacement`, and what its clipboard and its HTML parser do with a `<br>`
/// in `<pre>`), and is dropped otherwise, as `clearIncompatible` drops it.
///
/// The read ([`build_block`]), the write-back ([`reconcile_text`]) and sticky indexes
/// (`crate::sticky`) all see a block through this one function ([`TextView`]), so a
/// converted break compares equal to the model's `'\n'` and a dropped atom is skipped
/// rather than diffed.
pub(super) fn kind_in(
    typ: &NodeType,
    spans: &[SpanMark],
    chars: &[char],
    i: usize,
    c: char,
) -> CharKind {
    if !is_atom_char(spans, chars, i) {
        return CharKind::Text(c);
    }
    let Some(type_name) = atom_span_at(spans, i)
        .and_then(|span| atom_span_type(span).ok())
        .map(|(name, _)| name)
    else {
        return CharKind::Atom;
    };
    let content = typ.content_match();
    if content.accepts(&type_name) {
        CharKind::Atom
    } else if type_name == "hard_break" && typ.spec().code && content.accepts("text") {
        CharKind::Text('\n')
    } else {
        CharKind::Gone
    }
}

/// A textblock's stored text (its CRDT `Text`) as a block of some type reads it
/// ([`kind_in`]): what the model holds, and where each char of it is stored.
pub(crate) struct TextView {
    /// The text as read: a converted break is `'\n'`, a dropped atom is absent, an
    /// atom is its placeholder.
    pub chars: Vec<char>,
    /// For each read char, its index in the stored text.
    pub stored: Vec<usize>,
    /// For each stored index `0..=len`, how many read chars come before it.
    pub before: Vec<usize>,
    /// Whether some stored char reads as anything but itself.
    pub normalised: bool,
    /// For each stored char, whether it is an atom the read does not show as one (a
    /// converted break or a dropped atom): its `@atom` value is left alone by a
    /// write-back.
    pub hidden_atom: Vec<bool>,
}

/// A textblock's stored text and the [`TextView`] of it the model block `model` reads,
/// when that read is `model`'s text — the one test a sticky index makes before it maps
/// a model position to a stored one or back (#1227: a block whose stored text holds a
/// converted break or a dropped atom reads differently from how it is stored).
pub(crate) fn model_view<T: ReadTxn>(
    txn: &T,
    text: &TextRef,
    model: &Node,
) -> Option<(String, TextView)> {
    if !model.is_textblock() {
        return None;
    }
    let (stored, spans) = read_text_data(txn, text).ok()?;
    let chars: Vec<char> = stored.chars().collect();
    let view = TextView::of(model.node_type(), &chars, &spans);
    read_block(model)
        .ok()?
        .text
        .chars()
        .eq(view.chars.iter().copied())
        .then_some((stored, view))
}

impl TextView {
    pub(crate) fn of(typ: &NodeType, stored: &[char], spans: &[SpanMark]) -> TextView {
        let kinds: Vec<CharKind> = (0..stored.len())
            .map(|i| kind_in(typ, spans, stored, i, stored[i]))
            .collect();
        TextView::from_kinds(stored, &kinds)
    }

    pub(super) fn from_kinds(stored: &[char], kinds: &[CharKind]) -> TextView {
        let mut view = TextView {
            chars: Vec::with_capacity(stored.len()),
            stored: Vec::with_capacity(stored.len()),
            before: Vec::with_capacity(stored.len() + 1),
            normalised: false,
            hidden_atom: vec![false; stored.len()],
        };
        for (i, (&c, &kind)) in stored.iter().zip(kinds).enumerate() {
            view.before.push(view.chars.len());
            match kind {
                CharKind::Text(r) => {
                    if r != c {
                        view.normalised = true;
                        view.hidden_atom[i] = true;
                    }
                    view.chars.push(r);
                    view.stored.push(i);
                }
                CharKind::Atom => {
                    view.chars.push(c);
                    view.stored.push(i);
                }
                CharKind::Gone => {
                    view.normalised = true;
                    view.hidden_atom[i] = true;
                }
            }
        }
        view.before.push(view.chars.len());
        view
    }

    /// The stored index a position `k` (`0..=chars.len()`) of the read text names:
    /// right before the `k`-th read char (after any dropped atoms before it), or the
    /// stored text's end.
    pub(crate) fn stored_at(&self, k: usize) -> usize {
        self.stored
            .get(k)
            .copied()
            .unwrap_or_else(|| self.before.len() - 1)
    }

    /// `spans`, given over the stored text, over the read text instead; a span that
    /// covers only dropped atoms is gone, and so is the atom value of a hidden atom
    /// (the read shows none there).
    pub(super) fn spans_read(&self, spans: &[SpanMark]) -> Vec<SpanMark> {
        spans
            .iter()
            .filter(|m| !(m.name == ATOM_MARK && self.hidden_atom.get(m.start) == Some(&true)))
            .filter_map(|m| {
                let (start, end) = (self.before[m.start], self.before[m.end]);
                (start < end).then(|| SpanMark {
                    start,
                    end,
                    ..m.clone()
                })
            })
            .collect()
    }
}

/// Whether char `i` is an inline atom: the [`ATOM_PLACEHOLDER`] **and** covered by an
/// [`ATOM_MARK`] span. Both halves are load-bearing, and each mismatch is deliberate:
///
/// * A placeholder with **no** atom attribute is ordinary text. A U+FFFC is a character
///   a user can type or paste, and the projection has no way to tell one that was
///   pasted from one whose attribute a merge dropped, so it round-trips as text.
/// * An atom attribute over a char that is **not** a placeholder is ignored, and the
///   char is text. This is *not* a silent drop — there is no atom node to drop; a char
///   that already exists keeps its text and its real marks, and the stray attribute is
///   cleared by the next [`resync_marks`] on that block.
///
/// The second rule cannot be a fail-loud guard, however much the rest of this crate
/// leans that way (A22), because an ordinary concurrent edit produces it. A yrs insert
/// at the **end boundary** of a formatted range is swallowed into that range — that is
/// rich-text CRDT behaviour, the same rule that continues bold when you type at the end
/// of a bold word — so any char inserted immediately after a placeholder with no
/// formatting of its own inherits the image's `@atom` attribute. This projection's own
/// typer never *sends* such a span: its [`resync_marks`] clears the inherited attribute
/// from its new chars in the same transaction. But a peer that is not this projection
/// (any Yjs client, or a projection built before the per-char resync) sends exactly
/// that, and `a_stray_atom_attribute_from_a_peer_is_text_and_is_cleared_by_the_next_local_edit`
/// in `tests/it/collab.rs` delivers one through `integrate_incremental`. Refusing it would
/// turn "a peer typed just after a picture" into a poisoned session (issue #196) over a
/// formatting artifact that carries no content at all.
pub(super) fn is_atom_char(spans: &[SpanMark], chars: &[char], i: usize) -> bool {
    chars.get(i) == Some(&ATOM_PLACEHOLDER) && atom_span_at(spans, i).is_some()
}

/// Build one inline atom node from its [`ATOM_MARK`] span and the real marks covering
/// its char. Fails loud (never a silent drop: there *is* a node here) on a type the
/// schema does not know, or one that is not an inline atom — a block, a textblock or a
/// text type smuggled into an atom attribute would otherwise be built by
/// [`Schema::create_node`] into a shape no textblock can hold.
fn build_inline_atom(schema: &Schema, span: &SpanMark, marks: Vec<Mark>) -> Result<Node> {
    let (type_name, attrs) = atom_span_type(span)?;
    let typ = schema.node_type(&type_name).ok_or_else(|| {
        CollabError::unsupported(format!("unknown inline atom type `{type_name}` in CRDT"))
    })?;
    if !is_inline_atom(typ) {
        return Err(CollabError::unsupported(format!(
            "`{type_name}` is not an inline atom, so it cannot stand in a block's text"
        )));
    }
    let node = schema
        .create_node(&type_name, attrs, Fragment::empty())
        .map_err(CollabError::from)?;
    Ok(if marks.is_empty() {
        node
    } else {
        node.with_marks(marks)
    })
}

/// The model marks active at char index `i` of a block of type `block`, resolved
/// against the schema, leaving out every mark the block type does not allow.
///
/// [`ATOM_MARK`] spans are skipped: the attribute names an inline atom, not a mark, and
/// the schema has no mark type of that name to resolve it against — asking for one
/// would fail loud on every atom in the document.
fn marks_at(schema: &Schema, block: &str, spans: &[SpanMark], i: usize) -> Result<Vec<Mark>> {
    let mut out = Vec::new();
    for s in spans {
        if s.name == ATOM_MARK {
            continue;
        }
        if s.start <= i && i < s.end {
            let mt = schema.mark_type(&s.name).ok_or_else(|| {
                CollabError::schema(format!("unknown mark type `{}` in CRDT", s.name))
            })?;
            let attrs = mt.compute_attrs(&s.attrs).map_err(CollabError::from)?;
            // A mark the block type does not allow is not read (#1227): a peer's
            // concurrent formatting of a block retyped into one that takes no marks
            // (a code block) merges into its `Text` all the same. Checked after the
            // type lookup, so a mark the schema does not know still fails loud.
            if schema.allows_mark(block, &s.name) {
                let mark = Mark::new(mt.clone(), attrs);
                // Two spans can be one mark once the schema's defaults are filled in.
                if !mark.is_in(&out) {
                    out.push(mark);
                }
            }
        }
    }
    // Canonical (mark-type-name) order, matching `Mark::add_to_set`. `spans` is sorted
    // by `(start, end, name)`, so a char covered by two marks with *different* extents
    // would otherwise come out in span-start order, not name order — and the rebuilt
    // node would compare unequal (mark-`Vec` order) to the edited model. Several marks
    // of one type are in the order of their attributes, there as here.
    out.sort_by(|a, b| (a.type_name(), &a.attrs).cmp(&(b.type_name(), &b.attrs)));
    Ok(out)
}

/// Order-independent mark-set equality (used to find run boundaries).
fn same_mark_set(a: &[Mark], b: &[Mark]) -> bool {
    a.len() == b.len() && a.iter().all(|m| b.iter().any(|n| n == m))
}
