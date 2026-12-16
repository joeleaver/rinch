//! Mapping flat UTF-8 byte offsets in a block to DOM text positions and ranges.

use super::*;

/// Walk a DOM subtree depth-first to find the text node containing the given UTF-8 byte offset.
/// Returns `(text_node, utf16_offset_within_node)`.
pub(crate) fn find_text_node_at_byte_offset(
    node: &web_sys::Node,
    byte_offset: usize,
) -> Option<(web_sys::Node, u32)> {
    let mut remaining = byte_offset;
    find_text_node_recursive(node, &mut remaining)
}

/// [`find_text_node_at_byte_offset`], but the **last** position at that byte:
/// at a text node's end, the start of the next text node, past the elements
/// with no bytes between them (an image, a `<br>`). `None` when no text
/// follows the byte (only images, or nothing, after it).
fn find_text_node_at_byte_offset_latest(
    node: &web_sys::Node,
    byte_offset: usize,
) -> Option<(web_sys::Node, u32)> {
    let mut remaining = byte_offset;
    find_text_node_latest_recursive(node, &mut remaining)
}

fn find_text_node_latest_recursive(
    node: &web_sys::Node,
    remaining: &mut usize,
) -> Option<(web_sys::Node, u32)> {
    if node.node_type() == web_sys::Node::TEXT_NODE {
        let text = node.text_content().unwrap_or_default();
        if *remaining < text.len() {
            let utf16_offset = utf8_byte_to_utf16_offset(&text, *remaining);
            return Some((node.clone(), utf16_offset as u32));
        }
        *remaining -= text.len();
        return None;
    }
    if is_node_view_host(node) {
        return None;
    }
    let children = node.child_nodes();
    for i in 0..children.length() {
        if let Some(child) = children.item(i)
            && let Some(result) = find_text_node_latest_recursive(&child, remaining)
        {
            return Some(result);
        }
    }
    None
}

fn find_text_node_recursive(
    node: &web_sys::Node,
    remaining: &mut usize,
) -> Option<(web_sys::Node, u32)> {
    // If this is a text node, check if the offset falls within it
    if node.node_type() == web_sys::Node::TEXT_NODE {
        let text = node.text_content().unwrap_or_default();
        let byte_len = text.len();
        if *remaining <= byte_len {
            // Convert remaining UTF-8 byte offset to UTF-16 code unit offset
            let utf16_offset = utf8_byte_to_utf16_offset(&text, *remaining);
            return Some((node.clone(), utf16_offset as u32));
        }
        *remaining -= byte_len;
        return None;
    }
    if is_node_view_host(node) {
        return None;
    }

    // Recurse into children
    let children = node.child_nodes();
    for i in 0..children.length() {
        if let Some(child) = children.item(i)
            && let Some(result) = find_text_node_recursive(&child, remaining)
        {
            return Some(result);
        }
    }
    None
}

/// The next node after `node` in document order that has no children — a
/// text node, or an empty element — without leaving `root`.
pub(super) fn next_leaf_in(node: &web_sys::Node, root: &web_sys::Node) -> Option<web_sys::Node> {
    let mut cur = node.clone();
    let mut sibling = loop {
        if cur.is_same_node(Some(root)) {
            return None;
        }
        if let Some(s) = cur.next_sibling() {
            break s;
        }
        cur = cur.parent_node()?;
    };
    while !is_node_view_host(&sibling)
        && let Some(first) = sibling.first_child()
    {
        sibling = first;
    }
    Some(sibling)
}

/// Whether `node` is the host of a mounted node view
/// ([`NODE_VIEW_ATTR`](rinch_editor_view::NODE_VIEW_ATTR)): an app's component
/// drawn in an editor, whose text is not the editor's. A claimed inline image's
/// `<span>` is one atomic inline of its textblock, no text bytes wide, so the
/// byte walks below step over what it holds, as the desktop's inline formatting
/// context does (an inline-block is its own).
pub(super) fn is_node_view_host(node: &web_sys::Node) -> bool {
    node.dyn_ref::<web_sys::Element>()
        .is_some_and(|e| e.has_attribute(rinch_editor_view::NODE_VIEW_ATTR))
}

/// The text node holding the character that STARTS at flat UTF-8 `byte_offset`
/// under `node`, with that character's UTF-16 start and length — unlike
/// [`find_text_node_at_byte_offset`], which answers the end of the earlier node
/// at a boundary between two. `None` past the last character.
pub(super) fn find_char_at_byte_offset(
    node: &web_sys::Node,
    byte_offset: usize,
) -> Option<(web_sys::Node, u32, u32)> {
    fn walk(node: &web_sys::Node, remaining: &mut usize) -> Option<(web_sys::Node, u32, u32)> {
        if node.node_type() == web_sys::Node::TEXT_NODE {
            let text = node.text_content().unwrap_or_default();
            if *remaining < text.len() {
                let ch = text.get(*remaining..)?.chars().next()?;
                let start = utf8_byte_to_utf16_offset(&text, *remaining);
                return Some((node.clone(), start as u32, ch.len_utf16() as u32));
            }
            *remaining -= text.len();
            return None;
        }
        if is_node_view_host(node) {
            return None;
        }
        let children = node.child_nodes();
        for i in 0..children.length() {
            if let Some(child) = children.item(i)
                && let Some(found) = walk(&child, remaining)
            {
                return Some(found);
            }
        }
        None
    }
    let mut remaining = byte_offset;
    walk(node, &mut remaining)
}

/// Convert a UTF-8 byte offset to a UTF-16 code unit offset within a string.
pub(super) fn utf8_byte_to_utf16_offset(text: &str, byte_offset: usize) -> usize {
    let mut utf16_offset = 0;
    for (i, ch) in text.char_indices() {
        if i >= byte_offset {
            break;
        }
        utf16_offset += ch.len_utf16();
    }
    utf16_offset
}

/// The DOM range of the flat byte range `[byte_a, byte_b)` of the block `n`
/// with the zero-byte leaves `selected_boxes` (host ids) it holds: what
/// [`DomLayout::query_selection_rects_with_boxes`](rinch_core::dom::DomLayout::query_selection_rects_with_boxes) measures, and what the
/// selection highlight paints (#2667).
///
/// The range starts at the last position at `byte_a` (past an unselected
/// image there) or before the first selected box, whichever comes first,
/// and ends at the first position at `byte_b` or after the last selected
/// box, whichever comes last (#1120).
pub(crate) fn selection_range(
    browser_doc: &web_sys::Document,
    nodes: &HashMap<u64, web_sys::Node>,
    n: &web_sys::Node,
    byte_a: usize,
    byte_b: usize,
    selected_boxes: &[u64],
) -> Option<web_sys::Range> {
    let boxes: Vec<&web_sys::Node> = selected_boxes
        .iter()
        .filter_map(|id| nodes.get(id))
        .collect();
    let precedes = |a: &web_sys::Node, b: &web_sys::Node| {
        b.compare_document_position(a) & web_sys::Node::DOCUMENT_POSITION_PRECEDING != 0
    };
    let range = browser_doc.create_range().ok()?;
    let start = find_text_node_at_byte_offset_latest(n, byte_a);
    match (boxes.first(), start) {
        (Some(first), Some((t, _))) if precedes(first, &t) => range.set_start_before(first).ok()?,
        (_, Some((t, off))) => range.set_start(&t, off).ok()?,
        (Some(first), None) => range.set_start_before(first).ok()?,
        (None, None) => return None,
    }
    // Byte 0 with boxes: the end is after the last selected box (the
    // first text node's start is after every leading image).
    let end = if byte_b == 0 && !boxes.is_empty() {
        None
    } else {
        find_text_node_at_byte_offset(n, byte_b)
    };
    match (boxes.last(), end) {
        (Some(last), Some((t, _))) if precedes(&t, last) => range.set_end_after(last).ok()?,
        (_, Some((t, off))) => range.set_end(&t, off).ok()?,
        (Some(last), None) => range.set_end_after(last).ok()?,
        (None, None) => return None,
    }
    Some(range)
}

impl WebDocument {
    /// `rects` (client px) relative to the block element `n`'s top-left,
    /// zero-area ones dropped: what [`DomLayout::query_selection_rects`](rinch_core::dom::DomLayout::query_selection_rects)
    /// answers.
    pub(super) fn block_local_rects(
        &self,
        n: &web_sys::Node,
        rects: &web_sys::DomRectList,
    ) -> Vec<(f32, f32, f32, f32)> {
        let Ok(el) = n.clone().dyn_into::<web_sys::Element>() else {
            return Vec::new();
        };
        let block = el.get_bounding_client_rect();
        let (bx, by) = (block.x(), block.y());
        let mut out = Vec::with_capacity(rects.length() as usize);
        for i in 0..rects.length() {
            if let Some(r) = rects.get(i) {
                // Skip zero-area rects (collapsed line fragments) the browser can emit.
                if r.width() <= 0.0 || r.height() <= 0.0 {
                    continue;
                }
                out.push((
                    (r.x() - bx) as f32,
                    (r.y() - by) as f32,
                    r.width() as f32,
                    r.height() as f32,
                ));
            }
        }
        out
    }
}
