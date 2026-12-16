//! The page-global node registry: rinch ids to browser nodes and back.

use super::*;

thread_local! {
    /// Reverse map (`NodeId.0` → browser node) populated for every node `set_nid`
    /// tags. Lets non-`DomDocument` code — the editor input glue — resolve a rinch
    /// node id back to its DOM node for caret/selection geometry.
    ///
    /// The value is a **strong** `web_sys::Node`, so an entry pins its browser
    /// node against GC. Node *creation* is not structural — a keyed `for`, a
    /// `show`, or the editor's per-keystroke `ViewDesc` churn creates and destroys
    /// nodes forever within one mounted root — so without pruning this map grows
    /// without bound for the life of the page.
    ///
    /// # Where it is pruned, and where it deliberately is not (issues #184, #719)
    ///
    /// Entries leave by [`forget_subtree`]/[`forget_children`] from
    /// [`DomTree::discard_node`](rinch_core::dom::DomTree::discard_node) and `set_inner_html`, and by
    /// [`Drop for WebDocument`](WebDocument) for whatever a dying document still
    /// holds.
    ///
    /// **`remove_node` and `replace_node` are not on that list**, and used to be.
    /// They are *detaches*: the node keeps both entries so a `NodeHandle` can put
    /// it back, which is the post-condition desktop has always had and the one a
    /// reactive branch re-showing a *captured* handle rests on (issue #719).
    /// Pruning there is what made that silently lose the subtree on this backend
    /// alone. So the bound on this map is no longer "everything removed" but
    /// "everything a caller has not said it is finished with" — and every
    /// unbounded churn source in the workspace says so: `for_each_dom_typed`,
    /// `virtual_list`, `reactive_component_dom` and the editor's `ViewDesc` diff
    /// all call `discard_node`. `crates/rinch-web/tests/it/document/node_registry_pruning.rs`
    /// is the pin, `churning_a_for_loop_does_not_grow_the_registry` the
    /// end-to-end one.
    ///
    /// `set_text_content` on an element is the other non-pruning site, for a
    /// different reason: it discards its children too, but the browser replaces
    /// them with an untagged text node, so only the *first* call on a given
    /// element can strand anything — at most one entry per element, which is
    /// bounded by the DOM rather than by churn. Pruning there would retire nodes
    /// in the reactive-text hot path and needs its own caller audit.
    ///
    /// [`node_by_nid`] additionally returns `None` for a node that is present but
    /// detached, so its callers cannot tell a pruned id from a detached one.
    pub(super) static NODE_REGISTRY: std::cell::RefCell<HashMap<u64, web_sys::Node>> =
        std::cell::RefCell::new(HashMap::new());
}

/// Resolve a rinch `NodeId.0` to its live browser node — the editor glue uses this to
/// read caret/selection geometry for a model position. `None` if unknown or detached.
pub(crate) fn node_by_nid(nid: u64) -> Option<web_sys::Node> {
    NODE_REGISTRY
        .with(|m| m.borrow().get(&nid).cloned())
        .filter(|n| n.is_connected())
}

/// The browser node rinch registered under `nid`, attached or not.
pub(crate) fn registered_node(nid: u64) -> Option<web_sys::Node> {
    NODE_REGISTRY.with(|m| m.borrow().get(&nid).cloned())
}

/// The browser element behind `handle`.
///
/// Attached or not: a node view is mounted on its host while the editor's
/// container is still being built, before it joins the page.
pub(crate) fn element_of(handle: &rinch_core::dom::NodeHandle) -> Option<web_sys::Element> {
    NODE_REGISTRY
        .with(|m| m.borrow().get(&handle.node_id().0).cloned())?
        .dyn_into::<web_sys::Element>()
        .ok()
}

/// Set the `__nid` JS property on a browser node for reverse lookups.
pub(super) fn set_nid(node: &web_sys::Node, id: NodeId) {
    // As an `f64`, exact for every id (all are below 2^53, #723): a `u32`
    // would drop the generation half of a packed id.
    let _ = js_sys::Reflect::set(node, &"__nid".into(), &JsValue::from(id.0 as f64));
    NODE_REGISTRY.with(|m| m.borrow_mut().insert(id.0, node.clone()));
}

/// Drop `node` and every `__nid`-tagged descendant of it from both node maps —
/// the document's own `nodes` and the page-global [`NODE_REGISTRY`] (#184).
///
/// Reached only from [`DomTree::discard_node`](rinch_core::dom::DomTree::discard_node) and `set_inner_html`, the two
/// routes on which the caller has said it is finished with the subtree (#719).
///
/// Retiring an id is safe because `NEXT_NODE_ID` is a monotonic `fetch_add` with
/// no free list: a retired id can never be re-issued to a different node, so this
/// backend cannot hit the recycled-slot identity hazard the slab-based desktop
/// backend has to worry about. The worst case is a stale `NodeHandle` naming an
/// absent id, and every accessor here is `get`-guarded, so that is a silent no-op.
///
/// The walk goes over the **browser** DOM: `WebDocument` keeps a flat map and no
/// parent/child bookkeeping of its own, so the browser is the only structural
/// source of truth. This is the exact inverse of
/// [`WebDocument::register_subtree`].
pub(super) fn forget_subtree(nodes: &mut HashMap<u64, web_sys::Node>, node: &web_sys::Node) {
    // One borrow for the whole recursion. Nothing inside it may call `set_nid`,
    // which borrows the registry mutably.
    NODE_REGISTRY.with(|m| {
        let mut reg = m.borrow_mut();
        forget_recursive(nodes, &mut reg, node);
    });
}

/// [`forget_subtree`] for every child of `parent`, under a **single** registry
/// borrow — what `set_inner_html` needs, since it discards all of them at once.
pub(super) fn forget_children(nodes: &mut HashMap<u64, web_sys::Node>, parent: &web_sys::Node) {
    NODE_REGISTRY.with(|m| {
        let mut reg = m.borrow_mut();
        let mut child = children_of(parent).first_child();
        while let Some(c) = child {
            let next = c.next_sibling();
            forget_recursive(nodes, &mut reg, &c);
            child = next;
        }
    });
}

/// The open shadow root `isolate_styles` attached to `node` (#2357).
pub(super) fn shadow_of(node: &web_sys::Node) -> Option<web_sys::ShadowRoot> {
    node.dyn_ref::<web_sys::Element>()?.shadow_root()
}

/// Where `node`'s children live: the shadow root `isolate_styles` attached
/// to it (#2357), or the node itself. The children it had before that stay
/// in the light tree, unrendered, and are reached through the browser only.
pub(super) fn children_of(node: &web_sys::Node) -> web_sys::Node {
    shadow_of(node).map_or_else(|| node.clone(), Into::into)
}

/// `textContent` with open shadow roots' text, each after its host's light
/// children's (#2357): the order desktop's tree has.
pub(super) fn composed_text(node: &web_sys::Node, out: &mut String) {
    if node.node_type() == web_sys::Node::TEXT_NODE {
        out.push_str(&node.text_content().unwrap_or_default());
        return;
    }
    let mut child = node.first_child();
    while let Some(c) = child {
        composed_text(&c, out);
        child = c.next_sibling();
    }
    if let Some(shadow) = shadow_of(node) {
        composed_text(&shadow, out);
    }
}

/// `node`'s parent, with a shadow root standing for its host: the parent an
/// app's tree has (#2357).
pub(super) fn parent_of(node: &web_sys::Node) -> Option<web_sys::Node> {
    let parent = node.parent_node()?;
    match parent.dyn_ref::<web_sys::ShadowRoot>() {
        Some(shadow) => Some(shadow.host().into()),
        None => Some(parent),
    }
}

fn forget_recursive(
    nodes: &mut HashMap<u64, web_sys::Node>,
    reg: &mut HashMap<u64, web_sys::Node>,
    node: &web_sys::Node,
) {
    // `first_child`/`next_sibling`, not `child_nodes()[i]`: this now runs on the
    // per-keystroke `replace_node` path and on every list removal, and indexing a
    // live `NodeList` is the classic quadratic walk.
    let mut child = node.first_child();
    while let Some(c) = child {
        let next = c.next_sibling();
        forget_recursive(nodes, reg, &c);
        child = next;
    }
    // And the children an `isolate_styles` element keeps in its shadow root.
    if let Some(shadow) = shadow_of(node) {
        let mut child = shadow.first_child();
        while let Some(c) = child {
            let next = c.next_sibling();
            forget_recursive(nodes, reg, &c);
            child = next;
        }
    }
    // An `<img>` the app's image sources recorded leaves that record with it.
    crate::images::forget_node(node);
    if let Some(id) = get_nid(node) {
        // `nodes` is this document's map but the registry is page-global, so a
        // descendant belonging to a *different* `WebDocument` (an island mounted
        // with `new_into` inside this document's tree) loses its registry entry
        // here while staying in that document's own map. The node is genuinely
        // being destroyed either way, so this is safe; it just means the island's
        // half of the leak is that document's `Drop` to reclaim, not ours.
        nodes.remove(&id.0);
        reg.remove(&id.0);
    }
}

/// **Test-only.** Live entries in the page-global node registry (#184).
///
/// The counter behind `NodeId` is process-global, so a test must compare this
/// against its own baseline — never against an absolute number.
#[doc(hidden)]
pub fn __node_registry_len() -> usize {
    NODE_REGISTRY.with(|m| m.borrow().len())
}

/// **Test-only.** Whether the page-global node registry still holds `nid` (#184).
///
/// Raw membership, unlike [`node_by_nid`], which additionally filters on
/// `is_connected()` — a leak test has to tell "pruned" from "merely detached".
#[doc(hidden)]
pub fn __node_registry_contains(nid: u64) -> bool {
    NODE_REGISTRY.with(|m| m.borrow().contains_key(&nid))
}

/// The rinch ids of a `querySelectorAll` answer, in its order; elements
/// rinch never registered are skipped.
pub(super) fn node_list_ids(list: Option<web_sys::NodeList>) -> Vec<NodeId> {
    let Some(list) = list else {
        return Vec::new();
    };
    (0..list.length())
        .filter_map(|i| list.item(i))
        .filter_map(|n| get_nid(&n))
        .collect()
}

/// A `querySelector` answer with the browser's `SyntaxError` turned into
/// `None` and [`rinch_core::dom::warn_invalid_selector`]'s warning, as
/// desktop does (#1796).
pub(super) fn warn_invalid_selector<T>(
    selector: &str,
    r: Result<T, wasm_bindgen::JsValue>,
) -> Option<T> {
    match r {
        Ok(v) => Some(v),
        Err(_) => {
            rinch_core::dom::warn_invalid_selector(selector);
            None
        }
    }
}

/// Get the `__nid` JS property from a browser node.
pub(crate) fn get_nid(node: &web_sys::Node) -> Option<NodeId> {
    js_sys::Reflect::get(node, &"__nid".into())
        .ok()
        .and_then(|v| v.as_f64())
        .map(|n| NodeId(n as u64))
}
