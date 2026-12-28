//! [`ElementCounts`], the `NodeTree::counts` group of per-document state.

/// Counts of elements and attributes that let a whole-document pass be skipped
/// when none exist.
///
/// A field group of [`NodeTree`](crate::NodeTree), reached as `tree.counts`.
pub struct ElementCounts {
    /// How many live nodes have [`Node::style_isolated`](crate::Node::style_isolated) set (#2357). While
    /// it is `0`, `TElement::matches_user_and_content_rules` answers `true`
    /// without reading the element, so a document with no isolated subtree
    /// (an app with no `HtmlView`) pays only the walk's one parent read per
    /// visited element, which keeps [`Node::under_isolated`](crate::Node::under_isolated) current. Raised by `isolate_styles`, lowered by
    /// [`NodeTree::remove_subtree`](crate::NodeTree::remove_subtree) when it frees such a node.
    pub isolated_nodes: usize,
    /// How many `data-onmousemove` attributes `set_attribute` has written and
    /// `remove_attribute` has not taken back. Never under-counts (a node freed
    /// with the attribute on keeps its share), so `0` proves no node in the
    /// document carries one and the shell can skip the dispatch walk on a
    /// pointer move.
    pub mousemove_handlers: usize,
    /// How many `title` attributes `set_attribute` has written and
    /// `remove_attribute` has not taken back, plus every `<title>` element
    /// ever created (an SVG element's title is its `<title>` child) —
    /// `mousemove_handlers`' twin, and never under-counting for the same
    /// reason. `0` proves no node has a title, and the desktop runtime's title
    /// tooltip (#1646) then skips its ancestor walk on a pointer move.
    pub title_sources: usize,
    /// How many `<option>` elements this document has ever created. Never
    /// decremented, so `0` proves no node is an option, and
    /// `note_select_content_changed` (which walks a mutated node's ancestors
    /// looking for one) returns at once (#1128).
    pub option_elements: usize,
    /// How many `<textarea>` elements this document has ever created. Never
    /// decremented, so `0` proves no node is a textarea, and the textarea
    /// extent refresh (`refresh_textarea_extents`' scan of every node, #827) and
    /// [`NodeTree::push_dirty`](crate::NodeTree::push_dirty)'s textarea check are skipped — the scan cost
    /// every layout of a document without one ~3% (`inset_move.list_500`,
    /// review of batch #2031).
    pub textarea_elements: usize,
}

impl ElementCounts {
    /// The state of a new document.
    pub fn new() -> Self {
        Self {
            isolated_nodes: 0,
            mousemove_handlers: 0,
            title_sources: 0,
            option_elements: 0,
            textarea_elements: 0,
        }
    }
}

impl Default for ElementCounts {
    fn default() -> Self {
        Self::new()
    }
}
