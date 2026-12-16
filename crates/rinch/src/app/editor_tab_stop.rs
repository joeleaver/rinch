//! A rich-text editor's place in the Tab order on desktop (#3470).
//!
//! Chrome makes an editable `contenteditable` element focusable and puts it in
//! the sequential focus order with no `tabindex`, at `0`; a non-editable one
//! is no stop. rinch's editor container is deliberately **not**
//! `contenteditable` (`EditorHandle::mount`, `data-pm-editor`), so neither its
//! tag nor an attribute implies a `tabindex`, and `collect_tab_stops_from`
//! skipped every editor the app had not given one: Tab from the control
//! before it went to the control after it.
//!
//! The answer here is the `tabindex` a registered editor's container behaves
//! as when it has no explicit one: `0` while the editor is editable, none
//! while it is read-only, as in Chrome. An explicit `tabindex` still wins
//! (`effective_tabindex`), so `tabindex="-1"` takes an editor out of the order
//! and a positive one orders it, as it does a `contenteditable`.

use super::RinchApp;

impl RinchApp {
    /// The `tabindex` the editor container at `node_id` is implied to have:
    /// `Some(0)` for a container of an editor registered in this document that
    /// is editable and carries no explicit `tabindex`, else `None`.
    ///
    /// The `data-pm-editor` marker is a cheap pre-filter so the Tab walk asks
    /// the registry only on editor containers; the registry is the authority
    /// (a stale marker on a node whose editor went answers `None`).
    #[cfg(feature = "windowing")]
    pub(super) fn implied_editor_tabindex(
        doc_key: u64,
        node_id: u64,
        node: &rinch_dom::Node,
    ) -> Option<i32> {
        let attrs = node.attributes();
        if attrs.get("data-pm-editor") != Some("true") || rinch_dom::node_tabindex(node).is_some() {
            return None;
        }
        let handle = crate::editor::editor_for_doc(doc_key, node_id)?;
        (!handle.is_read_only()).then_some(0)
    }

    /// Without windowing there is no rich-text editor on desktop.
    #[cfg(not(feature = "windowing"))]
    pub(super) fn implied_editor_tabindex(
        _doc_key: u64,
        _node_id: u64,
        _node: &rinch_dom::Node,
    ) -> Option<i32> {
        None
    }
}
