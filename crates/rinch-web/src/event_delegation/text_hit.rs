//! Resolving a pointer position to a caret position in rinch's text blocks.

use super::*;

/// Convert a UTF-16 code unit offset within a string to a UTF-8 byte offset.
pub(crate) fn utf16_offset_to_utf8_bytes(text: &str, utf16_offset: u32) -> usize {
    let mut utf16_count = 0u32;
    for (byte_idx, ch) in text.char_indices() {
        if utf16_count >= utf16_offset {
            return byte_idx;
        }
        utf16_count += ch.len_utf16() as u32;
    }
    text.len() // offset is at or past the end
}

/// The DOM point under a viewport position: the node and the offset in it where a
/// caret would go.
///
/// `caretRangeFromPoint` is the older WebKit call, which Firefox never had;
/// `document.caretPositionFromPoint` is the standard one (Firefox, Chromium 128+,
/// Safari 18.4+) and is what answers there. Either can name a point two
/// ways: a text node and an offset in its UTF-16 units, or an element and a child
/// index. Callers walk the DOM from either (`compute_byte_offset_in_block`,
/// the editor's `model_offset_in_block`). Over a text control the two differ
/// (the standard call answers the control and a character offset in its value),
/// and the older call's answer is the one returned: the control's parent and the
/// control's child index. `None` outside any content.
///
/// In Chrome 153 the two calls give the same raw answer everywhere else measured
/// (`tests/it/review_1449_caret_point.rs`). Nothing here has run in Firefox (#1461).
pub(crate) fn caret_point_from_point(
    doc: &web_sys::Document,
    x: f32,
    y: f32,
) -> Option<(web_sys::Node, u32)> {
    let call = |name: &str| -> Option<JsValue> {
        let func: js_sys::Function = js_sys::Reflect::get(doc, &name.into())
            .ok()?
            .dyn_into()
            .ok()?;
        let answer = func.call2(doc, &JsValue::from(x), &JsValue::from(y)).ok()?;
        (!answer.is_null() && !answer.is_undefined()).then_some(answer)
    };
    // The older call first where it exists: its answers are the ones every
    // Chromium and WebKit behaviour here was measured against.
    if let Some(range) = call("caretRangeFromPoint") {
        let range: web_sys::Range = range.dyn_into().ok()?;
        return Some((range.start_container().ok()?, range.start_offset().ok()?));
    }
    let position = call("caretPositionFromPoint")?;
    let node: web_sys::Node = js_sys::Reflect::get(&position, &"offsetNode".into())
        .ok()?
        .dyn_into()
        .ok()?;
    let offset = js_sys::Reflect::get(&position, &"offset".into())
        .ok()?
        .as_f64()?;
    // Over an `<input>` or `<textarea>` the standard call answers the control
    // and a CHARACTER offset in its value, which a caller would read as a child
    // index (and count the control's own text into the block). Name the point
    // the way the older call does: the control's parent, and the control's
    // index among its children.
    if node.is_instance_of::<web_sys::HtmlInputElement>()
        || node.is_instance_of::<web_sys::HtmlTextAreaElement>()
    {
        let parent = node.parent_node()?;
        let siblings = parent.child_nodes();
        let index = (0..siblings.length()).find(|&i| siblings.item(i).as_ref() == Some(&node))?;
        return Some((parent, index));
    }
    Some((node, offset as u32))
}

/// Resolve a click position to a text hit ([`caret_point_from_point`]).
/// Returns `Some(TextHitInfo)` if the click resolved to a text position inside a block.
pub(super) fn resolve_text_hit(
    browser_doc: &web_sys::Document,
    client_x: f32,
    client_y: f32,
) -> Option<events::TextHitInfo> {
    let (start_container, start_offset) = caret_point_from_point(browser_doc, client_x, client_y)?;

    // Walk up from start_container to find nearest ancestor with data-block-index
    let mut current: Option<web_sys::Node> = Some(start_container.clone());
    let mut block_el: Option<web_sys::Element> = None;
    while let Some(node) = current {
        if let Ok(el) = node.clone().dyn_into::<web_sys::Element>()
            && el.has_attribute("data-block-index")
        {
            block_el = Some(el);
            break;
        }
        current = node.parent_node();
    }
    let block_el = block_el?;
    let block_index: usize = block_el.get_attribute("data-block-index")?.parse().ok()?;

    // Compute byte_offset: walk all text nodes in the block before start_container,
    // summing their UTF-8 byte lengths. For start_container, convert start_offset
    // (UTF-16) to UTF-8 bytes.
    let byte_offset = compute_byte_offset_in_block(&block_el, &start_container, start_offset);

    Some(events::TextHitInfo {
        block_index,
        byte_offset,
        inline_root_node_id: 0,
        valid: true,
    })
}

/// Compute the UTF-8 byte offset within a block element by walking text nodes.
pub(crate) fn compute_byte_offset_in_block(
    block_el: &web_sys::Element,
    target_text_node: &web_sys::Node,
    utf16_offset_in_target: u32,
) -> usize {
    let mut byte_offset = 0usize;
    walk_text_nodes_for_offset(
        &block_el.clone().into(),
        target_text_node,
        utf16_offset_in_target,
        &mut byte_offset,
    );
    byte_offset
}

/// Depth-first walk of text nodes. Accumulates UTF-8 byte lengths.
/// When we reach `target_text_node`, adds the UTF-8 equivalent of `utf16_offset_in_target`
/// and returns true (found).
fn walk_text_nodes_for_offset(
    node: &web_sys::Node,
    target: &web_sys::Node,
    utf16_offset: u32,
    byte_offset: &mut usize,
) -> bool {
    if node.node_type() == web_sys::Node::TEXT_NODE {
        if node == target {
            let text = node.text_content().unwrap_or_default();
            *byte_offset += utf16_offset_to_utf8_bytes(&text, utf16_offset);
            return true;
        }
        let text = node.text_content().unwrap_or_default();
        *byte_offset += text.len();
        return false;
    }
    let children = node.child_nodes();
    // An element point (either call answers one on an image, beside a `<br>`
    // or in an empty block): the offset is a child index, and only what is
    // before it counts. This changed Chrome's answer too: the loop used to run
    // over every child, so a press on an image in a block reported the whole
    // block's text as its byte offset.
    let stop = if node == target {
        utf16_offset.min(children.length())
    } else {
        children.length()
    };
    for i in 0..stop {
        if let Some(child) = children.item(i)
            && walk_text_nodes_for_offset(&child, target, utf16_offset, byte_offset)
        {
            return true;
        }
    }
    node == target
}
