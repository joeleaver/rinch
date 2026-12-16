//! Moving a node in place with `moveBefore` where the browser has it (#1483).

use super::*;

thread_local! {
    /// `Element.prototype.moveBefore`, looked up once per page; `None` in a
    /// browser that does not have it (issue #1483).
    static MOVE_BEFORE: Option<js_sys::Function> = web_sys::window()
        .and_then(|w| js_sys::Reflect::get(&w, &"Element".into()).ok())
        .and_then(|ctor| js_sys::Reflect::get(&ctor, &"prototype".into()).ok())
        .and_then(|proto| js_sys::Reflect::get(&proto, &"moveBefore".into()).ok())
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
        .filter(refuses_a_disconnected_node);
}

/// Whether `move_before` is the state-preserving move and not a polyfill over
/// `insertBefore` (review of #1486): the real one throws for a node that is in
/// no document, a polyfill inserts it. Two scratch elements, attached to
/// nothing, so the probe has no effect on the page either way. A polyfill
/// would fire `blur` / `focusout` inside the call, under the caller's borrow,
/// after `moves_keeping_focus` had told the verb to release nothing.
fn refuses_a_disconnected_node(move_before: &js_sys::Function) -> bool {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return false;
    };
    match (doc.create_element("div"), doc.create_element("div")) {
        (Ok(p), Ok(c)) => move_before
            .call2(&p, &c, &wasm_bindgen::JsValue::NULL)
            .is_err(),
        _ => false,
    }
}

/// Whether putting `c` under `p` is a move `p.moveBefore(c, …)` makes: the
/// browser has the method, `c` is in the document already (asked first: a
/// mount inserts nodes that are in none, and pays this one getter), `p` is an
/// element of the same document, and `c` is a node kind the method takes (an
/// element or character data).
///
/// `moveBefore` moves a node without removing it: the focus inside it stays
/// and no `blur` / `focusout` fires, an `<iframe>` is not reloaded and a
/// scroller keeps its offset, where `insertBefore` of a connected node is a
/// removal and an insertion that drops all three (measured in Chrome 153). It
/// throws for a node of another document or of none, so those take the old
/// call. A parent that is inside `c`, or a reference that is not `p`'s child,
/// throws in both calls and moves nothing.
pub(super) fn moves_in_place(p: &web_sys::Node, c: &web_sys::Node) -> bool {
    use web_sys::Node;
    MOVE_BEFORE.with(Option::is_some)
        && c.is_connected()
        && p.is_connected()
        && p.node_type() == Node::ELEMENT_NODE
        && matches!(
            c.node_type(),
            Node::ELEMENT_NODE
                | Node::TEXT_NODE
                | Node::COMMENT_NODE
                | Node::CDATA_SECTION_NODE
                | Node::PROCESSING_INSTRUCTION_NODE
        )
        && match (p.owner_document(), c.owner_document()) {
            (Some(a), Some(b)) => a.is_same_node(Some(&b)),
            _ => false,
        }
}

/// Put `c` under `p` before `reference` (at the end for `None`): as a move in
/// place where that applies ([`moves_in_place`]), and otherwise, or if the
/// browser refuses the move, with `insertBefore` (issue #1483).
///
/// [`DomFocus::moves_keeping_focus`](rinch_core::dom::DomFocus::moves_keeping_focus) gives the same answer to the
/// `NodeHandle` verb, which then releases no focus first; the two must stay
/// one predicate.
pub(super) fn insert_or_move(
    p: &web_sys::Node,
    c: &web_sys::Node,
    reference: Option<&web_sys::Node>,
) {
    if moves_in_place(p, c) {
        let before = reference.map_or(wasm_bindgen::JsValue::NULL, |r| r.into());
        let moved = MOVE_BEFORE.with(|f| f.as_ref().map(|f| f.call2(p, c, &before).is_ok()));
        if moved == Some(true) {
            return;
        }
    }
    p.insert_before(c, reference).ok();
}
