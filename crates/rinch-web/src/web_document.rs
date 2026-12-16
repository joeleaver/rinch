//! Browser-native DOM implementation of the `DomDocument` trait.
//!
//! Instead of painting to a canvas, this implementation creates real browser DOM
//! elements via `web_sys`. The browser handles layout, CSS, text rendering, and
//! painting natively. The reactive system (Signal/Effect) and all components work
//! through NodeHandle -> DomDocument, so everything works automatically.
//!
//! The `DomDocument` impl is one file per supertrait, under `web_document/`:
//! `tree.rs`, `content.rs`, `focus.rs`, `layout.rs` and `scroll.rs` (with
//! `placed_scroll.rs`, the web half of `scroll_to_fraction`). The helpers they
//! share are split by responsibility beside them: `node_registry.rs` (rinch
//! ids to browser nodes), `scroll_lock.rs`, `reflect.rs` (attributes mirrored
//! into DOM properties), `text_control.rs` (`<input>`/`<textarea>` values),
//! `theme_style.rs`, `caret_rect.rs` and `text_ranges.rs` (caret and range
//! geometry), `leading.rs`, `focus_state.rs` and `move_before.rs`. This file
//! keeps the [`WebDocument`] type, its constructors and its `Drop`.

mod caret_rect;
mod content;
mod focus;
mod focus_state;
mod layout;
mod leading;
mod move_before;
mod node_registry;
mod placed_scroll;
mod reflect;
mod scroll;
mod scroll_lock;
mod text_control;
mod text_ranges;
mod theme_style;
mod tree;

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::event_delegation::{
    FOCUS_VALUE_PROP, get_expando_string, set_expando, utf16_offset_to_utf8_bytes,
};
use rinch_core::dom::{CaretAffinity, NodeId, attr_is_truthy};
use rinch_editable::RewriteDiff;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use focus_state::{FOCUS_MAY_BE_HELD, blur_now, restore_focus_now, watch_focus};
pub(crate) use leading::leading_floors;
use move_before::{insert_or_move, moves_in_place};
pub use node_registry::{__node_registry_contains, __node_registry_len};
use node_registry::{
    NODE_REGISTRY, children_of, composed_text, forget_children, forget_subtree, node_list_ids,
    parent_of, set_nid, shadow_of, warn_invalid_selector,
};
pub(crate) use node_registry::{element_of, get_nid, node_by_nid, registered_node};
use reflect::{is_svg_tag, scroll_px, sync_presence_property, sync_reflected_property};
pub(crate) use scroll_lock::scroll_locked_out;
use scroll_lock::set_page_scroll_locked;
pub use scroll_lock::{__reset_scroll_lock, __scroll_lock_depth};
pub(crate) use text_control::{
    COMPOSING_PROP, flush_deferred_value, remove_value_attribute, write_value_attribute,
};
use text_control::{TextControl, write_live_text};
use text_ranges::{
    find_char_at_byte_offset, is_node_view_host, next_leaf_in, utf8_byte_to_utf16_offset,
};
pub(crate) use text_ranges::{find_text_node_at_byte_offset, selection_range};
pub use theme_style::update_theme_style_global;
use theme_style::{append_style_element, upsert_theme_style};

/// Process-global NodeId counter. Shared across all `WebDocument`s so that
/// multiple coexisting roots (islands) never reuse a NodeId — keeping each
/// node's `__nid` unambiguous even when several documents share the page.
static NEXT_NODE_ID: AtomicU64 = AtomicU64::new(0);

/// A `DomDocument` backed by real browser DOM elements.
///
/// Each rinch `NodeId` maps to a `web_sys::Node` stored in a HashMap.
/// Reverse lookups (browser node -> NodeId) use a `__nid` JS property
/// set on each node via `Reflect::set`.
pub struct WebDocument {
    /// Process-unique document identity (see [`DomTree::doc_key`](rinch_core::dom::DomTree::doc_key)).
    doc_key: u64,
    /// The browser's document object.
    browser_doc: web_sys::Document,
    /// Map from rinch NodeId to browser DOM node.
    nodes: HashMap<u64, web_sys::Node>,
    /// The root wrapper element (`<div id="rinch-root">`), or the adopted host
    /// element for an island mount (see [`WebDocument::new_into`]).
    root_id: NodeId,
    /// The body wrapper element (`<div id="rinch-body">`).
    body_id: NodeId,
    /// Browser focus work queued by the focus methods, handed to the caller by
    /// [`DomFocus::take_after_borrow`](rinch_core::dom::DomFocus::take_after_borrow) to run once its borrow is released:
    /// a browser `focus()`/`blur()` runs focus listeners synchronously, and
    /// rinch's own listeners touch this document.
    after_borrow: Vec<Box<dyn FnOnce()>>,
    /// The selection-highlight boxes this document paints on the text or the
    /// cell they cover rather than as boxes (#2667).
    highlights: crate::highlight::OverlayHighlights,
}

// Truthiness for HTML boolean-ish attributes as rinch emits them
// (`""`/`"true"` are on, `"false"`/`"0"` are off) now lives in `rinch-core`,
// beside the boolean-attribute set and `NodeHandle::write_attribute` — the
// writer `rsx!` generates. A second hand-rolled copy here is how the writer and
// this reader come to disagree about `checked=""` (issue #551).

impl WebDocument {
    /// Create a new WebDocument backed by the browser's document.
    ///
    /// Creates a `<div id="rinch-root">` as root and `<div id="rinch-body">`
    /// as body, appending root to `document.body()`.
    pub fn new(browser_doc: web_sys::Document) -> Self {
        crate::images::install_reloader();
        watch_focus(&browser_doc);
        let mut doc = Self {
            doc_key: rinch_core::dom::next_doc_key(),
            browser_doc,
            nodes: HashMap::new(),
            root_id: NodeId(0),
            body_id: NodeId(0),
            after_borrow: Vec::new(),
            highlights: Default::default(),
        };

        // Create root element
        let root_el = doc.browser_doc.create_element("div").unwrap();
        root_el.set_id("rinch-root");
        let root_node: web_sys::Node = root_el.into();
        let root_id = doc.alloc_id();
        set_nid(&root_node, root_id);
        doc.nodes.insert(root_id.0, root_node.clone());
        doc.root_id = root_id;

        // Create body element
        let body_el = doc.browser_doc.create_element("div").unwrap();
        body_el.set_id("rinch-body");
        let body_node: web_sys::Node = body_el.into();
        let body_id = doc.alloc_id();
        set_nid(&body_node, body_id);
        doc.nodes.insert(body_id.0, body_node.clone());
        doc.body_id = body_id;

        // Append body to root
        root_node.append_child(&body_node).ok();

        // Append root to the real document.body
        if let Some(real_body) = doc.browser_doc.body() {
            real_body.append_child(&root_node).ok();
        }

        doc
    }

    /// Create a `WebDocument` that mounts into an **existing** browser element
    /// (an "island" host), instead of creating `#rinch-root`/`#rinch-body` and
    /// appending to `document.body`.
    ///
    /// The `host` element is adopted as both the document root and body, so the
    /// component tree is appended directly inside it. No fixed ids are set, so
    /// any number of islands can coexist on one page without id collisions.
    pub fn new_into(browser_doc: web_sys::Document, host: web_sys::Element) -> Self {
        crate::images::install_reloader();
        watch_focus(&browser_doc);
        let mut doc = Self {
            doc_key: rinch_core::dom::next_doc_key(),
            browser_doc,
            nodes: HashMap::new(),
            root_id: NodeId(0),
            body_id: NodeId(0),
            after_borrow: Vec::new(),
            highlights: Default::default(),
        };

        let host_node: web_sys::Node = host.into();
        let id = doc.alloc_id();
        set_nid(&host_node, id);
        doc.nodes.insert(id.0, host_node);
        // The host is both root and body: content mounts directly inside it.
        doc.root_id = id;
        doc.body_id = id;

        doc
    }

    /// Allocate the next (process-globally unique) NodeId.
    fn alloc_id(&mut self) -> NodeId {
        NodeId(NEXT_NODE_ID.fetch_add(1, Ordering::Relaxed))
    }

    /// Get a reference to the browser document.
    pub fn browser_document(&self) -> &web_sys::Document {
        &self.browser_doc
    }

    /// Inject app CSS as a plain `<style>` element in `<head>`.
    ///
    /// The element is deliberately **unmarked**: theme updates only ever rewrite
    /// the element carrying the private theme marker, so CSS injected here is
    /// never clobbered by a later dark-mode toggle (#155). Each call appends a
    /// new element — this is an append, not an upsert.
    pub fn inject_style(&self, css: &str) {
        append_style_element(&self.browser_doc, css, None);
    }

    /// Update the theme `<style>` element, or inject one if it doesn't exist.
    pub fn update_theme_style(&self, css: &str) {
        upsert_theme_style(&self.browser_doc, css);
    }

    /// Recursively walk a DOM subtree and assign `__nid` + register in HashMap.
    /// Used after `set_inner_html` which creates new child nodes without IDs.
    fn register_subtree(&mut self, node: &web_sys::Node) {
        // Assign nid to this node if it doesn't have one
        if get_nid(node).is_none() {
            let id = self.alloc_id();
            set_nid(node, id);
            self.nodes.insert(id.0, node.clone());
        }
        // Recurse into children (an `isolate_styles` element's, in its
        // shadow root).
        let children = children_of(node).child_nodes();
        for i in 0..children.length() {
            if let Some(child) = children.item(i) {
                self.register_subtree(&child);
            }
        }
    }

    /// **Test-only.** Entries in this document's own node map (#184).
    #[doc(hidden)]
    pub fn __node_count(&self) -> usize {
        self.nodes.len()
    }

    /// **Test-only.** Whether this document still maps `nid` (#184).
    #[doc(hidden)]
    pub fn __contains(&self, nid: u64) -> bool {
        self.nodes.contains_key(&nid)
    }
}

impl Drop for WebDocument {
    /// Release this document's remaining `NODE_REGISTRY` entries (#184).
    ///
    /// `remove_node` already prunes churned nodes; this catches whatever a live
    /// document was still holding — most importantly its own root/body wrappers,
    /// which no `remove_node` ever reaches. `self.nodes` *is* this document's
    /// registry footprint: the two maps are populated in lockstep by the same
    /// call sites, which is why the registry needs no per-document keying.
    /// Removing an id the registry no longer holds is a no-op, which is what
    /// makes this safe even when another document's prune already swept a node
    /// of ours out of the page-global map (see `forget_recursive`).
    ///
    /// The document's `#rinch-root` element (when built by [`WebDocument::new`])
    /// stays attached to the real `document.body` — pre-existing behaviour, and
    /// only reachable through `mount()`, which never unmounts.
    fn drop(&mut self) {
        // `try_with` / `try_borrow_mut`: a TLS-destructor ordering hazard is
        // unreachable on wasm (thread-locals outlive the page), but a `Drop` is
        // the wrong place to panic about it.
        let _ = NODE_REGISTRY.try_with(|m| {
            if let Ok(mut reg) = m.try_borrow_mut() {
                for id in self.nodes.keys() {
                    reg.remove(id);
                }
            }
        });
        for node in self.nodes.values() {
            crate::images::forget_node(node);
        }
        crate::bounds::forget_document(self.doc_key);
        // The highlight registry is the page's, not this document's (#2667).
        self.highlights.clear();
    }
}

#[cfg(test)]
mod tests;
