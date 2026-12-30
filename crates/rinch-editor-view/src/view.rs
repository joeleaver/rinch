//! [`RinchDomEditorView`] and its [`ViewDesc`] tree — the desktop projection of
//! `EditorState` onto rinch-dom (design §6).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

use crate::handle::ScrollAlign;
use crate::node_views::{Kept, Registry, Slot, Work};
use rinch_core::dom::{CaretAffinity, DomDocument, GeneratedFlatRange, NodeFont, NodeHandle};
use rinch_editor_core::decoration::DecorationSet;
use rinch_editor_core::serialize::{mark_dom_tag, mark_span_attrs, node_dom_tag};
use rinch_editor_core::transform::Mapping;
use rinch_editor_core::{EditorState, EditorView, Mark, Node, Pos, Selection, ViewRequest};

mod keyed;
mod node_deco_attrs;
mod node_decos;
mod tree;

use node_decos::{HostDecos, NodeDeco, node_decos, sync_node_decos};

/// A weak handle to the host document. The view upgrades + borrows it briefly to
/// create/patch nodes; holding only a `Weak` lets the document drop normally.
type DocRef = Weak<RefCell<dyn DomDocument>>;

/// One selection-highlight rectangle, `(x, y, width, height)` in container
/// space, the host node it highlights (#2666), and for a line of text the
/// range it is a line of (#2667): `(start, end, selected leaves)` in the
/// owner's flat bytes, as [`rinch_core::dom::HighlightText`] names it.
type SelectionRect = ((f32, f32, f32, f32), u64, Option<(usize, usize, Rc<[u64]>)>);

mod attrs;
mod caret;
mod desc;
mod inline_boxes;
mod measure;
mod positions;
mod run_decos;
mod selection;
mod slots;
mod table_grid;
mod update;

use attrs::*;
use caret::*;
use desc::*;
use positions::*;
use run_decos::*;
use selection::*;
use table_grid::*;

/// The caret's colour (#2210): `--rinch-editor-caret-color` on the editor (or
/// any ancestor) names one; unset, it is the editor's text colour, as Chrome's
/// `caret-color: auto` is. Written inline as a `var()` so an app sets the
/// variable rather than out-ranking an inline declaration.
pub(crate) const CARET_COLOR: &str = "var(--rinch-editor-caret-color, currentColor)";
/// The drag-and-drop drop caret's colour (#2210):
/// `--rinch-editor-drop-caret-color`, else the caret's.
pub(crate) const DROP_CARET_COLOR: &str =
    "var(--rinch-editor-drop-caret-color, var(--rinch-editor-caret-color, currentColor))";
/// The selection highlight (#2210): `--rinch-editor-selection-bg`, else the
/// translucent blue it has always been.
pub(crate) const SELECTION_COLOR: &str = "var(--rinch-editor-selection-bg, rgba(26,115,232,0.3))";
/// A selected node's outline, a `border` shorthand (#2210):
/// `--rinch-editor-node-outline`, else `2px solid #1a73e8`. `none` drops it.
pub(crate) const NODE_OUTLINE: &str = "var(--rinch-editor-node-outline, 2px solid #1a73e8)";
/// A selected node's tint (#2210): `--rinch-editor-node-selection-bg`.
pub(crate) const NODE_SELECTION_COLOR: &str =
    "var(--rinch-editor-node-selection-bg, rgba(26,115,232,0.15))";
/// The IME composition's background (#2210): `--rinch-editor-preedit-bg`, else
/// the editor's background, `--rinch-editor-bg`, which the default stylesheet
/// sets for its light and dark schemes.
pub(crate) const PREEDIT_BG: &str = "var(--rinch-editor-preedit-bg, var(--rinch-editor-bg, var(--rinch-editor-default-bg, #ffffff)))";
/// The IME composition's underline, a `border-bottom` shorthand (#2210):
/// `--rinch-editor-preedit-underline`, else 1px in the text colour.
pub(crate) const PREEDIT_UNDERLINE: &str =
    "var(--rinch-editor-preedit-underline, 1px solid currentColor)";

/// A descriptor mirroring one model [`Node`], owning the host node that projects
/// it. The conceptual successor to the old `BlockMap`, but a proper persistent
/// tree: because the model shares `Rc`s, [`Node::same_ref`] lets the diff skip an
/// unchanged subtree wholesale (design A12).
///
/// **Inline marks (M5.5a, #1833):** a marked inline run (`text("ab", [bold,
/// italic])`) sits in a *chain* of mark wrappers — `<em><strong>#text</strong></em>`.
/// [`Self::dom`] is the inner text/leaf node (caret geometry, the A15 position
/// map); the wrappers belong to the textblock, which places its inline children
/// in them ([`Self::regroup_inline`]) and shares a wrapper between adjacent runs
/// whose mark continues, so inline code split by bold is one `<code>`. A run's
/// chain is [`Self::wraps`].
pub(crate) struct ViewDesc {
    /// The model node this descriptor currently projects.
    node: Node,
    /// The inner host node projecting `node` itself — a host text node for a text
    /// run, or the element for a block/leaf. Caret and the A15 map address this.
    dom: NodeHandle,
    /// The mark wrappers this inline node sits in, outermost first, each with
    /// the mark it draws (#1833). Shared with the neighbours a mark continues
    /// into, so adjacent runs' wrappers can be the same elements. Written only
    /// by the parent's [`Self::regroup_inline`]; empty for a block.
    wraps: Vec<(Mark, NodeHandle)>,
    /// For a textblock: every mark wrapper element its inline children are
    /// placed in, as the last [`Self::regroup_inline`] left them — so a wrapper
    /// no child uses any more is found and discarded.
    inline_wrappers: Vec<NodeHandle>,
    /// For a textblock mid-diff: the inline children the diff dropped, retired
    /// by [`Self::regroup_inline`] once their successors are in place, so the
    /// block is never left empty in between (an `:empty` rule would restyle
    /// it) and a wrapper they sat in is not discarded with them inside.
    deferred: Vec<ViewDesc>,
    /// Child descriptors, positionally 1:1 with `node`'s children.
    children: Vec<ViewDesc>,
    /// Whether `node` is a model **text** node. For a decorated run [`Self::dom`]
    /// is then the `<span data-pm-deco-run>` standing in for the text node, not a
    /// host text node — see [`Self::decos`].
    is_text: bool,
    /// The inline decorations currently projected over this text run, in run-local
    /// char offsets (always empty for an element). The decoration pass's
    /// change-detection key: a run whose recomputed list compares equal is left
    /// alone, so a transaction that changes only the *document* never rewrites a
    /// squiggle's DOM, and one that changes only decorations never touches the
    /// document's.
    decos: Vec<RunDeco>,
    /// The `<span data-pm-deco>` segments inside a decorated run, so a host node
    /// lookup that lands on one resolves to this run ([`find_node_by_host`]).
    segments: Vec<NodeHandle>,
    /// Whether this subtree currently projects **any** decoration segment. Lets
    /// the decoration pass skip a subtree that neither holds one nor overlaps a
    /// decoration, so a per-keystroke pass costs one range test per top-level
    /// block rather than a walk of the whole document.
    has_deco: bool,
    /// The classes and attributes node decorations have put on [`Self::dom`]
    /// (none for a text run). A host built anew starts empty. A write of the
    /// view's own to an attribute or inline style of [`Self::dom`] calls
    /// [`HostDecos::lift_attrs`] first.
    host_decos: HostDecos,
    /// Whether any descendant or this node carries a node decoration:
    /// [`Self::has_deco`] for [`sync_node_decos`].
    has_node_deco: bool,
    /// The trailing-break placeholder — a `<br>` after a textblock's last
    /// child when that child is a hard break or text ending in a newline —
    /// while shown
    /// ([`Self::sync_trailing_break`]). Always the element's last child.
    trailing_break: Option<NodeHandle>,
    /// A table cell's grid placement as last written to its host, or `None`
    /// before its table has placed it (a freshly built cell, and every node
    /// that is not a cell). Written only by the table ([`Self::sync_table_spans`]),
    /// because a cell's placement is its [`TableMap`] rectangle, which the whole
    /// table decides (#1182).
    ///
    /// [`TableMap`]: rinch_editor_core::tables::TableMap
    grid_placement: Option<GridPlacement>,
    /// The node-view slot of a leaf node a registered
    /// [`NodeViewSpec`](crate::NodeViewSpec) may draw: the app's component is
    /// mounted inside [`Self::dom`] (see [`crate::node_views`]). `None` for every
    /// other node.
    slot: Option<Rc<Slot>>,
    /// Whether this subtree holds any [`Self::slot`]. A subtree that does is
    /// taken out of the host by [`retire`] (detached, its views disposed, then
    /// discarded) rather than discarded on the spot, and a changed stretch that
    /// holds one is diffed by node identity ([`ViewDesc::diff_children`]).
    has_view: bool,
}

/// What the descriptor diff needs beside the host document: the editor's node
/// views and where to queue their work, and which nodes a `SetNodeAttrStep`
/// proved to be the same node with other attributes.
pub(crate) struct Cx<'a> {
    doc: &'a DocRef,
    /// The editor's registered node views, while any is registered.
    views: Option<&'a Registry>,
    /// The nodes the transaction only changed the attributes of
    /// ([`crate::handle::kept_nodes`]) — the only nodes a node view keeps its
    /// mount through when they are not the same `Rc` (decision (d): never hand a
    /// view another node).
    kept: &'a [Kept],
    /// A **remote** transaction's mapping ([`RinchDomEditorView::set_remote_mapping`]):
    /// which old node survives where. Set only for a peer's change, whose steps the
    /// collaboration adapter built from the CRDT's own block identities, so a node
    /// no step touched is the same CRDT block. Read only where the model cannot
    /// tell two nodes apart: an `Rc` that stands more than once among one parent's
    /// children (an in-editor copy pasted beside its original), where the first
    /// match by `same_ref` could hand one copy's view the other's place (the
    /// round-3 review of #1595, F3).
    mapping: Option<&'a Mapping>,
    work: &'a mut Vec<Work>,
    slots: &'a mut Vec<Rc<Slot>>,
}

/// The attribute marking a textblock's trailing-break placeholder
/// ([`ViewDesc::sync_trailing_break`], #1172).
pub(crate) const TRAILING_BREAK_ATTR: &str = "data-pm-trailing-break";

/// The attribute marking the empty-editor placeholder overlay, the root's
/// first host node while shown.
pub(crate) const PLACEHOLDER_ATTR: &str = "data-pm-placeholder";

/// The desktop editor view: projects [`EditorState`] onto rinch-dom and keeps the
/// host in sync as transactions are applied (design §6). Implements the
/// renderer-agnostic [`EditorView`] seam.
pub struct RinchDomEditorView {
    doc: DocRef,
    /// The descriptor for the document root. Its [`ViewDesc::dom`] is the host
    /// container (created by the caller, e.g. the `Editor {}` component) and is
    /// **never replaced** — only its children diff.
    root: ViewDesc,
    /// The placeholder overlay node while shown — decoration-diff state (A4/A8).
    placeholder: Option<NodeHandle>,
    /// The text `placeholder` shows, so a changed text rebuilds it (#2210).
    placeholder_text: Rc<str>,
    /// The caret overlay node — an absolutely-positioned bar the view owns and
    /// repositions from `state.selection` (design §6: caret is rendered *from*
    /// the selection, never via a `data-ce-cursor` attribute). It lives as a child
    /// of the **container** (never a textblock — a child node would disrupt the
    /// block's inline-formatting context), positioned in container space.
    caret: Option<NodeHandle>,
    /// The last rendered caret `(x, y, height)` (pixels rounded), so a re-run that
    /// lands on the same spot writes nothing — otherwise the caret's own style
    /// writes would re-dirty the tree and spin the repaint loop.
    last_caret: Option<(i32, i32, i32)>,
    /// The blink phase last applied to the caret (`Some(true)` = shown,
    /// `Some(false)` = hidden, `None` = no caret present). Guards
    /// [`Self::set_caret_blink_visible`] against redundant writes so a blink tick
    /// that doesn't change the phase doesn't re-dirty the tree.
    blink_shown: Option<bool>,
    /// Highlight rectangles for the current text selection (container children,
    /// reused across updates).
    selection_rects: Vec<NodeHandle>,
    /// The last rendered selection `(from, to)`, for change-detection.
    /// Change-detection key for the selection overlay (the wash). Tagged by kind
    /// (`0` = text range, `1` = cell rectangle) so a text and a cell selection that
    /// happen to share the same two positions don't alias and stale-skip a re-render.
    last_selection: Option<(u8, usize, usize)>,
    /// The host nodes the drawn text-selection wash is owned by, one per
    /// selected textblock in order (#2666): compared after a document change,
    /// which can replace them while the selection stays.
    selection_hosts: Vec<u64>,
    /// The document changed since the wash was last checked
    /// ([`Self::render_selection`] / [`Self::render_cell_selection`]).
    selection_doc_changed: bool,
    /// The outline overlay for a [`Selection::Node`] — a translucent box tracing the
    /// selected leaf node (image / horizontal rule), drawn from `state.selection`
    /// (design §6 node-views). `None` when the current selection is not a node
    /// selection.
    node_outline: Option<NodeHandle>,
    /// The last rendered node-selection box `(x, y, w, h)` (pixels rounded), so a
    /// re-run on the same geometry writes nothing (mirrors [`Self::last_caret`]).
    last_node_outline: Option<(i32, i32, i32, i32)>,
    /// Index into [`Self::selection_rects`] of the wash rectangle over the *head*
    /// cell of the current [`Selection::Cell`], or `None` when the selection is not
    /// a cell selection. It is the cell-selection arm's
    /// [scroll anchor](Self::scroll_anchor) — the cell the user is moving, so
    /// extending a cell rectangle follows the head rather than jumping to the
    /// anchor corner.
    ///
    /// [`Selection::Cell`]: rinch_editor_core::Selection::Cell
    cell_anchor_rect: Option<usize>,
    /// The IME composition (preedit) overlay: a span shown inline at the caret
    /// with the composing text underlined. The composition is **never** part of
    /// the document (design A5) — it is a transient view overlay, discarded on the
    /// next commit or clear. `preedit_text` is the span's text-node child.
    preedit_node: Option<NodeHandle>,
    preedit_text: Option<NodeHandle>,
    /// The active composition string, or `None` when not composing.
    preedit: Option<String>,
    /// Last applied preedit `(x, y, text)`, so a re-run on the same composition and
    /// caret writes nothing (mirrors [`Self::last_caret`]).
    last_preedit: Option<(i32, i32, String)>,
    /// The decoration set currently projected, for the next diff.
    decorations: DecorationSet,
    /// The inline decorations of [`Self::decorations`], flattened once per
    /// change of the set rather than once per transaction (#848).
    inline: Vec<InlineDeco>,
    /// The node decorations of [`Self::decorations`], flattened likewise.
    node_decos: Vec<NodeDeco>,
    /// Set whenever the post-layout pass writes an overlay's geometry (caret,
    /// selection rect, or node outline). The runtime reads it via
    /// [`Self::take_overlay_dirty`] to re-resolve layout and schedule a repaint,
    /// since the overlays' new boxes only exist after a layout pass. A
    /// dirty-region repaint: rinch-dom keeps each overlay's last *painted* rect
    /// until the paint consumes it, so the old caret is cleared however many
    /// resolves land first. (This used to force a full repaint per keystroke,
    /// because a second resolve overwrote that old rect.)
    overlay_dirty: bool,
    /// The host paints a selection's text itself (the browser's CSS Custom
    /// Highlight, #2667), from DOM ranges a document change can rebuild out
    /// from under it: a text selection is then drawn again after every
    /// document change, not only when it moves.
    host_paints_text: bool,
    /// The invisible boxes [`Self::position_reveal`] places over a range's end
    /// and start for [`EditorHandle::scroll_into_view`] to scroll to. Empty
    /// until the first reveal; kept (and moved) after it, like the caret.
    ///
    /// [`EditorHandle::scroll_into_view`]: super::EditorHandle::scroll_into_view
    reveal_probes: Vec<NodeHandle>,
    /// The drop caret ([`Self::show_drop_caret`]): where an OS file drag over
    /// this editor will land, drawn while the drag hovers. Separate from the
    /// caret, so the live selection is untouched and an unfocused editor
    /// (whose caret the focus-aware pass hides) still shows it.
    drop_caret: Option<NodeHandle>,
    /// The drop caret's last `(x, y, height)` (pixels rounded), `None` while
    /// hidden, so a repeat with the same geometry writes nothing.
    last_drop_caret: Option<(i32, i32, i32)>,
    /// Which side of a soft wrap the caret at the selection's head is drawn on
    /// (#301) — the handle's hint for the current selection
    /// ([`EditorHandle::caret_affinity`](super::EditorHandle::caret_affinity)),
    /// set before every caret pass.
    caret_affinity: CaretAffinity,
    /// What a hard break and a tab occupy in the host's flat byte offsets
    /// ([`FlatWidths`]). Read once at construction; the caret map
    /// (`textblock_flat_byte` / `ifc_byte_to_char`) counts them so a caret after
    /// a break (#1099) or a tab (#1109) is drawn after it.
    flat: FlatWidths,
    /// The editor's node views ([`crate::node_views`]), shared with its handle.
    node_views: Rc<Registry>,
    /// Node-view work the diff queued, run by the handle once its borrow is
    /// released ([`Self::take_node_view_work`]).
    node_view_work: Vec<Work>,
    /// Every live node-view slot, in no particular order.
    slots: Vec<Rc<Slot>>,
    /// The slot of the node-selected node, while that node has one.
    selected_slot: Option<Rc<Slot>>,
    /// The next [`EditorView::update_dom`]'s proof of which nodes are the same
    /// node with other attributes ([`Cx::kept`]); taken by it.
    kept: Vec<Kept>,
    /// The mapping of a peer's change, for the next diff ([`Self::set_remote_mapping`]);
    /// taken by it.
    remote_mapping: Option<Mapping>,
    /// Set once the editor unmounted ([`Self::dispose_node_views`]): no slot is
    /// made after that.
    node_views_off: bool,
    /// Each mounted view's host box as the last caret pass saw it, so a view
    /// that grew or shrank re-runs the selection overlay
    /// ([`Self::node_view_hosts_moved`]).
    view_boxes: Vec<(u64, (i32, i32, i32, i32))>,
}

/// What a margin anchor is measured on ([`RinchDomEditorView::margin_target`]).
enum MarginTarget {
    /// A caret: its textblock's host id, its flat byte, its position.
    Text(u64, usize, Pos),
    /// A leaf block's host id.
    Leaf(u64),
}

/// How far above and below a revealed range [`RinchDomEditorView::position_reveal`]
/// keeps clear, in CSS px, so the words land a little inside the scroller's
/// edge rather than flush against it.
pub(crate) const REVEAL_MARGIN: f32 = 16.0;

#[cfg(test)]
mod tests;

/// Issue #1182: a cell's grid span is its [`TableMap`] rectangle, not its raw
/// `colspan` / `rowspan`. A table that reaches the model by an app's own
/// transaction can say `colspan = 3_000_000` or `rowspan = i64::MAX` (a
/// load caps `colspan` at 1000 since #1214, and `rowspan` at 65534 since #1244); written raw, that asked the host's CSS grid for that many
/// implicit tracks (and on the desktop, four stacked cells of `span 10000` —
/// Stylo's clamp — made more grid lines than Taffy's `i16` lines hold, and it
/// panicked). The map cuts a span at the grid's edge, and a cell past the
/// grid's capped width is in no slot at all.
#[cfg(test)]
mod table_span_tests;

/// #1182, from its review: every cell's placement after an incremental update
/// equals a fresh render of the same state, after random table commands,
/// undo/redo, in-place span edits, row replacements and whole-document swaps;
/// and a text edit inside a cell rewrites no placement. A row replaced by one
/// of another width changes a row's cell count while the row count stays put,
/// which `same_table_spans` must see and no named fixture covers.
#[cfg(test)]
mod table_span_differential;

#[cfg(test)]
#[path = "shared_wraps_1833_tests.rs"]
mod shared_wraps_1833_tests;

#[cfg(test)]
#[path = "incremental_fresh_1833_prop_tests.rs"]
mod incremental_fresh_1833_prop_tests;

#[cfg(test)]
#[path = "block_order_tests.rs"]
mod block_order_tests;

#[cfg(test)]
#[path = "block_order_overlay_tests.rs"]
mod block_order_overlay_tests;

#[cfg(test)]
#[path = "inline_doc_1833_tests.rs"]
mod inline_doc_1833_tests;

#[cfg(test)]
#[path = "inline_deco_848_tests.rs"]
mod inline_deco_848_tests;
