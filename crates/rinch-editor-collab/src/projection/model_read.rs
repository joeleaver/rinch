//! A model node validated and read as `NodeData` (the outbound read).

use std::ops::Range;

use rinch_editor_core::{AttrValue, Attrs, Node};

use crate::mark_key::is_keyed;

use crate::error::{CollabError, Result};
use crate::table::{TABLE, read_model_table};

use super::*;

// --- model → NodeData ----------------------------------------------------------

/// Validate a model node is projectable and extract its [`NodeData`], recursing into
/// containers. A flat text-block — or a leaf block atom ([`is_leaf_block_atom`]) —
/// becomes [`NodeData::Block`]; a supported container ([`is_supported_container`])
/// becomes [`NodeData::Container`] over its recursively-read children. Anything else —
/// an unsupported nested block (a task list) or an *inline* atom — fails loud
/// (design A22).
pub(crate) fn read_node(node: &Node) -> Result<NodeData> {
    if node.is_textblock() || is_leaf_block_atom(node.node_type()) {
        return Ok(NodeData::Block(read_block(node)?));
    }
    if node.type_name() == TABLE {
        return Ok(NodeData::Table(read_model_table(node)?));
    }
    if is_supported_container(node.type_name()) {
        // The read-back never yields an empty container (it reads as absent — see
        // `is_void`), so one in the model could not round-trip. The schema forbids it,
        // so only a node built past the schema gets here.
        if node.child_count() == 0 {
            return Err(CollabError::schema(format!(
                "container `{}` holds no children; every projected container requires one",
                node.type_name()
            )));
        }
        let mut children = Vec::with_capacity(node.child_count());
        for i in 0..node.child_count() {
            children.push(read_node(node.child(i))?);
        }
        return Ok(NodeData::Container {
            type_name: node.type_name().to_string(),
            attrs: node.attrs().clone(),
            children,
        });
    }
    Err(CollabError::unsupported(format!(
        "node `{}` is not a flat text-block, a leaf block atom, a table, or a supported \
         container (bullet_list/ordered_list/list_item/blockquote); task lists are not \
         yet supported",
        node.type_name()
    )))
}

/// Validate a model block is a flat textblock — or a leaf block atom — and extract its
/// projectable data. Marks are returned in canonical `(start, end, name)` order —
/// matching [`read_text_data`] — so a [`NodeData`] read from the model compares equal to
/// the same node read back from the CRDT.
///
/// A textblock's children may be text nodes **or inline atoms** ([`is_inline_atom`]);
/// an atom becomes one [`ATOM_PLACEHOLDER`] char plus an [`ATOM_MARK`] span over it.
pub(crate) fn read_block(block: &Node) -> Result<BlockData> {
    if is_leaf_block_atom(block.node_type()) {
        // An atom holds nothing (`is_leaf` *is* "the content match accepts nothing"), so
        // it projects as a block with empty text and no marks — and reads back from the
        // CRDT as exactly that, which is what makes the round trip an identity. The
        // child check is a cheap guard against a node built past the schema rather than
        // a reachable state.
        if block.child_count() != 0 {
            return Err(CollabError::schema(format!(
                "leaf block atom `{}` holds {} child node(s); an atom has no content",
                block.type_name(),
                block.child_count()
            )));
        }
        return Ok(BlockData {
            atom_idents: Vec::new(),
            id: None,
            type_name: block.type_name().to_string(),
            attrs: block.attrs().clone(),
            text: String::new(),
            marks: Vec::new(),
        });
    }
    if !block.is_textblock() {
        return Err(CollabError::unsupported(format!(
            "block `{}` is not a flat text-block or a leaf block atom (nested blocks are \
             not yet supported)",
            block.type_name()
        )));
    }
    let mut text = String::new();
    let mut marks: Vec<SpanMark> = Vec::new();
    for i in 0..block.child_count() {
        let child = block.child(i);
        let start = text.chars().count();
        match child.text() {
            Some(t) => text.push_str(t),
            // An **inline atom** stands in the text as one placeholder char carrying
            // the reserved [`ATOM_MARK`] attribute, which is where its type and attrs
            // live. Its own marks (a link on an image, if the schema allows one) are
            // pushed over that same char as ordinary spans, exactly as for text — so
            // the atom is a char that happens to be formatted, and every path that
            // already handles a formatted char handles it.
            None => {
                if !is_inline_atom(child.node_type()) {
                    return Err(CollabError::unsupported(format!(
                        "inline node `{}` inside `{}` is neither text nor an inline atom",
                        child.type_name(),
                        block.type_name()
                    )));
                }
                // `is_leaf` says the content match accepts nothing, so children here
                // mean a node built past its own schema. A cheap guard against
                // projecting one char over content that is really there.
                if child.child_count() != 0 {
                    return Err(CollabError::schema(format!(
                        "inline atom `{}` holds {} child node(s); an atom has no content",
                        child.type_name(),
                        child.child_count()
                    )));
                }
                // No peer would show it, nor this one after the next update: the
                // read drops an atom its block does not take (`kind_in`; a break in code
                // reads as a line end, and may be here). A load
                // has moved such an atom out (#3988), so this is a schema with no
                // place for it, or a document built past the schema.
                let content = block.node_type().content_match();
                let line_break = child.type_name() == "hard_break"
                    && block.node_type().spec().code
                    && content.accepts("text");
                if !content.accepts(child.type_name()) && !line_break {
                    return Err(CollabError::unsupported(format!(
                        "`{}` does not take the inline atom `{}` it holds, and a shared \
                         document cannot show it there",
                        block.type_name(),
                        child.type_name()
                    )));
                }
                text.push(ATOM_PLACEHOLDER);
                push_mark_span(
                    &mut marks,
                    ATOM_MARK,
                    atom_attrs(child)?,
                    start..start + 1,
                    false,
                );
            }
        }
        let end = text.chars().count();
        for m in child.marks() {
            let keyed = is_keyed(m, child.marks());
            push_mark_span(
                &mut marks,
                m.type_name(),
                m.attrs.clone(),
                start..end,
                keyed,
            );
        }
    }
    marks.sort_by(SpanMark::order);
    Ok(BlockData {
        atom_idents: Vec::new(),
        id: None,
        type_name: block.type_name().to_string(),
        attrs: block.attrs().clone(),
        text,
        marks,
    })
}

/// Append a mark over `start..end`, coalescing with an immediately-preceding span of
/// the same (type, attrs). Shared by the model read and the CRDT read-back, so both
/// produce the same canonical span list for the same logical formatting: a mark the CRDT
/// holds over the same chars under two keys (`crate::mark_key`) is one span.
pub(super) fn push_mark_span(
    marks: &mut Vec<SpanMark>,
    name: &str,
    attrs: Attrs,
    Range { start, end }: Range<usize>,
    keyed: bool,
) {
    if let Some(prev) = marks.iter_mut().find(|s| {
        (s.end == start || (s.start <= start && s.end == end)) && s.name == name && s.attrs == attrs
    }) {
        prev.end = end;
        prev.keyed |= keyed;
        return;
    }
    marks.push(SpanMark {
        name: name.to_string(),
        attrs,
        start,
        end,
        keyed,
    });
}

/// The [`ATOM_MARK`] value for an inline atom node: its own attrs plus its node type
/// name under [`ATOM_TYPE`], as one flat attr set.
///
/// Flat, rather than a nested `{type, attrs}` map, so the value encodes and decodes
/// through the *same* [`encode_mark_value`](crate::attr_value::encode_mark_value) / [`decode_mark_value`](crate::attr_value::decode_mark_value) pair every other
/// mark uses — which is what lets [`read_text_data`] read an atom back without a case
/// of its own (it makes a [`SpanMark`] of every formatting attribute, and this is one).
/// The flattening is only safe because the type key is reserved: an atom that carries
/// an attr in the reserved namespace would be indistinguishable from it, so it is
/// refused here rather than silently overwritten.
pub(super) fn atom_attrs(atom: &Node) -> Result<Attrs> {
    // Built once, not with `Attrs::with` per attr (which copies the map each
    // time: quadratic in an atom's attribute count).
    let mut attrs: Vec<(&str, AttrValue)> = Vec::with_capacity(atom.attrs().len() + 1);
    for (k, v) in atom.attrs().iter() {
        if k.starts_with(RESERVED_PREFIX) {
            return Err(CollabError::schema(format!(
                "inline atom `{}` carries the reserved attribute `{k}`; `{RESERVED_PREFIX}` \
                 names belong to the projection",
                atom.type_name()
            )));
        }
        attrs.push((k, v.clone()));
    }
    attrs.push((ATOM_TYPE, AttrValue::from(atom.type_name())));
    Ok(Attrs::from_iter(attrs))
}

/// The inverse of [`atom_attrs`]: an [`ATOM_MARK`] span's attrs split back into the
/// atom's node type name and its own attrs. Fails loud on a value that could not have
/// come from [`atom_attrs`] — a missing or non-string type, any other reserved key —
/// rather than materializing a guess.
pub(super) fn atom_span_type(span: &SpanMark) -> Result<(String, Attrs)> {
    let mut type_name: Option<String> = None;
    let mut attrs: Vec<(&str, AttrValue)> = Vec::new();
    for (k, v) in span.attrs.iter() {
        if k == ATOM_TYPE {
            let AttrValue::Str(name) = v else {
                return Err(CollabError::schema(format!(
                    "inline atom's `{ATOM_TYPE}` must be a string, got {v:?}"
                )));
            };
            type_name = Some(name.to_string());
        } else if k.starts_with(RESERVED_PREFIX) {
            return Err(CollabError::schema(format!(
                "unknown reserved key `{k}` in an inline atom's `{ATOM_MARK}` value"
            )));
        } else {
            attrs.push((k, v.clone()));
        }
    }
    let attrs = Attrs::from_iter(attrs);
    let type_name = type_name.ok_or_else(|| {
        CollabError::schema(format!(
            "an `{ATOM_MARK}` span carries no `{ATOM_TYPE}`, so there is no node to build"
        ))
    })?;
    Ok((type_name, attrs))
}

/// The [`ATOM_MARK`] span covering char `i`, if any. Two spans of one name never
/// overlap (both span lists are canonical coalesced runs), so there is at most one.
pub(super) fn atom_span_at(spans: &[SpanMark], i: usize) -> Option<&SpanMark> {
    spans
        .iter()
        .find(|s| s.name == ATOM_MARK && s.start <= i && i < s.end)
}
