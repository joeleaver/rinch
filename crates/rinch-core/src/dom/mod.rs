//! DOM abstractions for fine-grained reactive rendering.
//!
//! This module provides the core primitives for surgical DOM updates:
//!
//! - [`NodeHandle`] - A stable reference to a DOM node for targeted updates
//! - [`RenderScope`] - Context for building DOM trees with automatic effect tracking
//! - [`DomDocument`] - Trait abstracting DOM mutation operations
//!
//! # Architecture
//!
//! Fine-grained rendering works by:
//! 1. Components render once, creating DOM nodes directly
//! 2. Reactive expressions become Effects that update specific nodes
//! 3. Signal changes trigger only the affected Effects, not full re-renders
//!
//! ```text
//! Signal.set() → Effect runs → NodeHandle.set_text() → Minimal re-layout
//! ```
//!
//! # Thread-Local Context
//!
//! The render scope is managed via thread-local storage, similar to hooks.
//! Components access the current scope via [`with_render_scope`] or [`try_with_render_scope`].
//!
//! ```ignore
//! // Runtime sets up the scope
//! set_render_scope(scope);
//!
//! // Components access it
//! with_render_scope(|scope| {
//!     let div = scope.create_element("div");
//!     // ...
//! });
//!
//! // Runtime clears it
//! clear_render_scope();
//! ```
//!
//! # Example
//!
//! ```ignore
//! // Using #[component] and rsx! is the idiomatic approach:
//! #[component]
//! fn counter() -> NodeHandle {
//!     let count = Signal::new(0);
//!     rsx! {
//!         div { "Count: " {|| count.get().to_string()} }
//!     }
//! }
//!
//! // The lower-level RenderScope API (used internally by rsx!):
//! fn counter_manual(__scope: &mut RenderScope) -> NodeHandle {
//!     let count = Signal::new(0);
//!
//!     // Create static structure once
//!     let div = __scope.create_element("div");
//!     let text = __scope.create_text("Count: ");
//!     let value = __scope.create_text("0");
//!
//!     // Set up reactive binding - only updates this text node
//!     let value_handle = value.clone();
//!     __scope.create_effect(move || {
//!         value_handle.set_text(&count.get().to_string());
//!     });
//!
//!     div.append_child(&text);
//!     div.append_child(&value);
//!     div
//! }
//! ```

/// The HTML boolean-attribute set and the truthiness rule for it (issue #551).
mod bool_attr;
/// Transparent wrappers that suit their parent's namespace: `<g>` in SVG,
/// `<div style="display:contents">` elsewhere (#3274).
mod contents_wrapper;
mod freed_nodes;

/// HTML's rules for parsing dimension values, for `width`/`height` (#684).
mod html_dimension;

/// HTML's rules for parsing integers, for integer attributes (#1138, #1153).
mod html_integer;

/// Declaration-level arithmetic on an inline `style` attribute (issue #647).
mod inline_style;
/// The insertion edge cases every backend's tests run (#4000).
#[cfg(any(test, feature = "test-util"))]
pub mod insert_check;
mod late_child;
/// A `<textarea>`'s floor and cap in lines of its own text (#3264).
pub mod line_bounds;
/// [`NodeHandle::computed_rtl`]: a node's computed direction (#3666).
mod node_direction;
/// [`NodeHandle::computed_font_family`]: the stack a node's text is drawn in
/// (#3148).
mod node_font;

/// How a reactive `rsx!` binding renders its value to text (#3275).
mod formatted;
/// A headless [`DomDocument`](traits::DomDocument) implementation for tests.
/// Available to downstream test code via the `test-util` feature.
#[cfg(any(test, feature = "test-util"))]
pub mod mock;
mod node_handle;
mod render_scope;
mod site;
/// Which tag names are SVG content (#688, #3274).
mod svg_content;
pub mod traits;

pub use bool_attr::{
    attr_is_truthy, data_attr_is_on, is_boolean_attribute, is_presence_reflected_attribute,
};
pub use contents_wrapper::{DestinationGuard, build_into, create_contents_wrapper, is_svg_content};
#[doc(hidden)]
pub use formatted::{with_formatted, with_formatted_spacing};
#[doc(hidden)]
pub use freed_nodes::{FreedNodesListener, on_nodes_freed};
pub use html_dimension::{HtmlDimension, parse_html_dimension};
pub use html_integer::{parse_html_integer, parse_html_non_negative_integer};
pub use inline_style::{
    CanonicalDeclarations, StyleProp, canonical_declarations, collapse_declarations_where,
    is_important, normalize_property_name, serialize_declarations, split_declarations,
    split_declarations_keeping_duplicates,
};
pub use late_child::{insert_observer_count, on_child_inserted, on_child_removed};
pub use render_scope::*;
pub use site::*;
pub use svg_content::{SVG_CONTENT_TAGS, is_svg_content_tag};
pub use traits::*;

use std::cell::RefCell;
use std::rc::{Rc, Weak};

// ============================================================================
// Thread-Local Render Scope Context
// ============================================================================

thread_local! {
    /// The current render scope, set by the runtime during rendering.
    static RENDER_SCOPE: RefCell<Option<Rc<RefCell<RenderScope>>>> = const { RefCell::new(None) };
    /// Counter for generating unique reactive IDs across all RenderScopes.
    static NEXT_REACTIVE_ID: RefCell<usize> = const { RefCell::new(1) };
}

/// Get the next unique reactive ID.
fn next_reactive_id() -> usize {
    NEXT_REACTIVE_ID.with(|id| {
        let current = *id.borrow();
        *id.borrow_mut() = current + 1;
        current
    })
}

/// Reset the reactive ID counter (for testing or app restart).
pub fn reset_reactive_id_counter() {
    NEXT_REACTIVE_ID.with(|id| {
        *id.borrow_mut() = 1;
    });
}

/// Set the current render scope for thread-local access.
///
/// This should be called by the runtime before rendering components.
/// The scope is wrapped in `Rc<RefCell<_>>` to allow interior mutability.
pub fn set_render_scope(scope: Rc<RefCell<RenderScope>>) {
    RENDER_SCOPE.with(|s| {
        *s.borrow_mut() = Some(scope);
    });
}

/// Clear the current render scope.
///
/// This should be called by the runtime after rendering is complete.
pub fn clear_render_scope() {
    RENDER_SCOPE.with(|s| {
        *s.borrow_mut() = None;
    });
}

/// After a cut on the web ([`crate::leftovers`]): nothing is being rendered, and no
/// child observer is running.
pub(crate) fn reset_leftovers() {
    // Forgotten, not dropped: a cut render was using it, and dropping the last handle
    // of a scope runs the app's cleanups.
    std::mem::forget(RENDER_SCOPE.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.take())));
    contents_wrapper::reset_leftovers();
    late_child::reset_leftovers();
}

/// Execute a closure with mutable access to the current render scope.
///
/// # Panics
///
/// Panics if called outside of a render context (when no scope is set).
///
/// # Example
///
/// ```ignore
/// with_render_scope(|scope| {
///     let div = scope.create_element("div");
///     div.set_attribute("class", "container");
///     div
/// })
/// ```
pub fn with_render_scope<F, R>(f: F) -> R
where
    F: FnOnce(&mut RenderScope) -> R,
{
    RENDER_SCOPE.with(|s| {
        let scope_opt = s.borrow();
        let scope_rc = scope_opt.as_ref().expect(
            "\n\n\x1b[1;31mrinch render error: No render scope available!\x1b[0m\n\
            DOM operations can only be performed during component rendering.\n\
            Make sure you're not calling render functions in:\n\
            - Event handlers\n\
            - Async callbacks\n\
            - Static initializers\n",
        );
        let mut scope = scope_rc.borrow_mut();
        f(&mut scope)
    })
}

/// Try to execute a closure with the current render scope.
///
/// Returns `None` if no render scope is currently set.
/// This is useful for optional integrations that shouldn't panic.
pub fn try_with_render_scope<F, R>(f: F) -> Option<R>
where
    F: FnOnce(&mut RenderScope) -> R,
{
    RENDER_SCOPE.with(|s| {
        let scope_opt = s.borrow();
        scope_opt.as_ref().map(|scope_rc| {
            let mut scope = scope_rc.borrow_mut();
            f(&mut scope)
        })
    })
}

/// Check if a render scope is currently available.
pub fn has_render_scope() -> bool {
    RENDER_SCOPE.with(|s| s.borrow().is_some())
}

// ============================================================================
// NodeId and NodeHandle
// ============================================================================

/// How a scroll write moves: CSSOM View's `ScrollBehavior` (#2291).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScrollBehavior {
    /// As the element's computed `scroll-behavior` says (`auto` jumps,
    /// `smooth` animates).
    #[default]
    Auto,
    /// Animate, whatever the stylesheet says.
    Smooth,
    /// Jump, whatever the stylesheet says.
    Instant,
}

/// Unique identifier for a DOM node: a slot **index** and a **generation**,
/// packed into one `u64` on every target (issue #723).
///
/// The low 32 bits are the slot the backend stores the node in, the high 32
/// bits the generation of that slot. A backend that reuses a slot after
/// freeing it gives the new node a higher generation, so an id held from
/// before the free names *nothing* rather than the slot's new occupant:
/// `rinch-dom`'s checked node storage answers `None` for it, as the browser
/// backend does for an id it has retired.
///
/// The field is public and holds the packed bits. An id of generation 0 is
/// just its index, so `NodeId(4)` is slot 4, generation 0, and prints as
/// `NodeId(4)` everywhere it printed before (`Debug`, the debug server's
/// wire ids, DevTools). A non-zero generation prints as `NodeId(4@g1)`.
/// Build an id from parts with [`NodeId::new`] or [`NodeId::from_index`], and
/// read them back with [`NodeId::index`] and [`NodeId::generation`]; do not
/// treat [`NodeId::to_raw`] as an index.
///
/// A backend's generations wrap after 2^21 (`rinch-dom`'s
/// `node_slab::GENERATION_BITS`), so every id is below 2^53 and survives a
/// JSON number parsed as an `f64` (the debug protocol, the MCP server,
/// `rinch-web`'s `__nid` expando): issue #723's wire decision.
///
/// The order (`Ord`) is that of the packed bits: generation first, then index.
/// It is a total order fit for sorted containers, not document order.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u64);

impl NodeId {
    /// The id of slot `index` at `generation`.
    #[inline]
    pub const fn new(index: u32, generation: u32) -> Self {
        NodeId(((generation as u64) << 32) | index as u64)
    }

    /// The id of slot `index` at generation 0 — what a backend that has not
    /// reused the slot hands out, and what a test literal means.
    ///
    /// # Panics
    ///
    /// If `index` does not fit in 32 bits.
    #[inline]
    pub fn from_index(index: usize) -> Self {
        let index = u32::try_from(index).expect("NodeId index exceeds 32 bits");
        NodeId::new(index, 0)
    }

    /// The id whose packed bits are `raw` (the inverse of [`NodeId::to_raw`]).
    #[inline]
    pub const fn from_raw(raw: u64) -> Self {
        NodeId(raw)
    }

    /// The packed bits: generation in the high 32, index in the low 32. Stable
    /// across a process, so fit for a wire id or a map key.
    #[inline]
    pub const fn to_raw(self) -> u64 {
        self.0
    }

    /// The slot index.
    #[inline]
    pub const fn index(self) -> usize {
        (self.0 & 0xFFFF_FFFF) as usize
    }

    /// The generation of the slot this id was issued for.
    #[inline]
    pub const fn generation(self) -> u32 {
        (self.0 >> 32) as u32
    }
}

impl std::fmt::Debug for NodeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.generation() == 0 {
            write!(f, "NodeId({})", self.index())
        } else {
            write!(f, "NodeId({}@g{})", self.index(), self.generation())
        }
    }
}

/// Whether writing or removing the attribute `name` on the **focused** element
/// can make a browser blur it inside the write (issue #1478): `hidden`,
/// `tabindex` and `contenteditable`, ASCII case-insensitively. See
/// [`DomFocus::before_attribute_write`], the only thing this gates.
pub fn is_focus_revoking_attribute(name: &str) -> bool {
    // Three lengths no other common attribute name shares, so the hot path
    // (`class`, `style`, `data-rid`) is one length compare.
    match name.len() {
        6 => name.eq_ignore_ascii_case("hidden"),
        8 => name.eq_ignore_ascii_case("tabindex"),
        15 => name.eq_ignore_ascii_case("contenteditable"),
        _ => false,
    }
}

/// Run what the backend wants done before an attribute write that may cost
/// the focused element its focus, with the document **not** borrowed
/// ([`DomFocus::before_attribute_write`]).
fn before_attribute_write(
    doc: &Rc<RefCell<dyn DomDocument>>,
    node: NodeId,
    name: &str,
    value: Option<&str>,
) {
    if !is_focus_revoking_attribute(name) {
        return;
    }
    // A statement of its own: the borrow ends before the work runs.
    let work = doc.borrow().before_attribute_write(node, name, value);
    if let Some(work) = work {
        work();
    }
}

/// How many times a mutation verb asks the backend to let the focus go before
/// it mutates anyway: once for the focus that was there, and again while a
/// listener keeps putting one back inside the part that is going.
const FOCUS_RELEASE_ROUNDS: usize = 4;

/// Run whatever the backend wants done before a mutation takes `node` (or,
/// with `children_only`, what is under it) out of place, with the document
/// **not** borrowed ([`DomFocus::release_focus_within`], issue #1478).
///
/// On the web that is a `blur()` of the focused element inside the part that
/// goes: the browser would otherwise run its focus listeners inside the DOM
/// call, under the caller's `borrow_mut`, and rinch's listeners touch the
/// document. Asked again after each release, because a listener is app code
/// and may focus something else in there. For a listener that does so every
/// time, the last round's work also keeps the focus from coming back (on the
/// web it holds the part that goes `inert` for the length of that blur), so
/// the mutation never runs a listener under its borrow. That matters beyond
/// the one panic: wasm does not unwind, and a listener aborted there left the
/// reactive runtime's flush guard set, so later signal writes stopped reaching
/// the DOM.
///
/// `will_run` says whether the mutation is one the backend will carry out
/// **and that takes the focus with it**. It is asked only once the backend has
/// something to release (so not at all on desktop, and on the web only with
/// the focus in the part named): an insertion a browser refuses moves nothing
/// and must not cost the focus, and neither must a move the backend makes in
/// place ([`moves_in`], issue #1483).
fn release_focus_within(
    doc: &Rc<RefCell<dyn DomDocument>>,
    node: NodeId,
    children_only: bool,
    will_run: impl Fn(&dyn DomDocument) -> bool,
) {
    for round in 0..FOCUS_RELEASE_ROUNDS {
        // The last time, the backend also keeps a listener from putting the
        // focus back in there, so the mutation never runs one under its borrow.
        let last = round + 1 == FOCUS_RELEASE_ROUNDS;
        // A statement of its own: the borrow ends before the work runs.
        let work = {
            let doc = doc.borrow();
            doc.release_focus_within(node, children_only, last)
                .filter(|_| round > 0 || will_run(&*doc))
        };
        match work {
            Some(work) => work(),
            None => return,
        }
    }
}

/// Whether putting `child` under `parent` displaces the focus inside `child`:
/// the backend will carry the insertion out ([`can_take`]) and does not make
/// it as a move in place, which keeps the focus where it is and dispatches
/// nothing ([`DomFocus::moves_keeping_focus`]: the web's `moveBefore`,
/// issue #1483).
fn moves_in(doc: &dyn DomDocument, parent: NodeId, child: NodeId) -> bool {
    can_take(doc, parent, child) && !doc.moves_keeping_focus(parent, child)
}

/// Whether `parent` can take `child` as a child: it is still a node of the
/// document, and it is not `child` or inside it (a browser refuses that
/// insertion with a `HierarchyRequestError`).
fn can_take(doc: &dyn DomDocument, parent: NodeId, child: NodeId) -> bool {
    if doc.is_retired(parent) {
        return false;
    }
    let mut at = Some(parent);
    while let Some(id) = at {
        if id == child {
            return false;
        }
        at = doc.parent_node(id);
    }
    true
}

/// A stable handle to a DOM node for surgical updates.
///
/// NodeHandles are lightweight (Rc-based) and can be cloned freely.
/// They reference nodes through weak pointers, allowing the DOM to
/// be cleaned up when no longer needed.
///
/// # Operations
///
/// - Text content: [`set_text`](NodeHandle::set_text)
/// - Attributes: [`set_attribute`](NodeHandle::set_attribute), [`remove_attribute`](NodeHandle::remove_attribute)
/// - Tree structure: [`append_child`](NodeHandle::append_child), [`remove_child`](NodeHandle::remove_child), [`remove`](NodeHandle::remove)
/// - Queries: [`node_id`](NodeHandle::node_id), [`is_valid`](NodeHandle::is_valid)
#[derive(Clone)]
pub struct NodeHandle {
    node_id: NodeId,
    doc: Weak<RefCell<dyn DomDocument>>,
}

impl NodeHandle {
    /// Create a new NodeHandle.
    pub fn new(node_id: NodeId, doc: Weak<RefCell<dyn DomDocument>>) -> Self {
        Self { node_id, doc }
    }

    /// The document, for an operation on it — after running any effects the
    /// current batch has queued.
    ///
    /// **Program order across a batch.** An event handler runs inside a
    /// [`batch`](crate::reactive::batch), which defers effects to the end of
    /// the handler. A handler that writes a signal and then touches the DOM
    /// itself — `open.set(true); field.focus()`, `rows.update(..);
    /// list.scroll_to_bottom()`, `cls.set(..); node.get_attribute("class")` —
    /// wrote that code assuming the write had already reached the DOM, as it
    /// always had. So every `NodeHandle` operation first runs the effects the
    /// batch has queued so far ([`flush_pending_effects`]), the way a browser
    /// flushes pending style before answering a layout query. A handler that
    /// only writes signals still flushes once, at the end; one that interleaves
    /// writes and DOM calls flushes at each DOM call that has something
    /// pending, which is exactly the order it would have seen unbatched.
    ///
    /// Outside a batch, and inside an effect or memo computation (where the
    /// queue is the flush's own business), this is a no-op.
    ///
    /// [`flush_pending_effects`]: crate::reactive::flush_pending_effects
    fn accessed_doc(&self) -> Option<Rc<RefCell<dyn DomDocument>>> {
        crate::reactive::flush_pending_effects();
        self.doc.upgrade()
    }

    /// Get the underlying node ID.
    pub fn node_id(&self) -> NodeId {
        self.node_id
    }

    /// Check if this handle still points to a valid node.
    pub fn is_valid(&self) -> bool {
        self.doc.upgrade().is_some()
    }

    /// Whether this node is in its document's tree: its parent chain reaches
    /// the root ([`DomTree::is_connected`]). `false` once the document is
    /// gone. Runs no pending effects, unlike the accessors that read the
    /// document for an operation.
    ///
    /// It asks about the node this handle's id names, and an id carries its
    /// slot's generation ([`NodeId::new`]): a backend that bumps the
    /// generation when it reuses a slot answers `false` for a handle to the
    /// slot's earlier node. The desktop backend reuses slots at generation 0
    /// today (#723's second half), so there a handle to a freed node whose
    /// slot went to a new, attached node answers `true`.
    pub fn is_connected(&self) -> bool {
        self.doc
            .upgrade()
            .is_some_and(|doc| doc.borrow().is_connected(self.node_id))
    }

    /// Whether the document has let go of this node: it was
    /// [`discard`](Self::discard)ed, alone or under an ancestor
    /// ([`DomTree::is_retired`]). `false` once the document is gone, and on
    /// a backend whose discard reclaims nothing, where a discarded node is
    /// only detached.
    ///
    /// For a component that moved a node out of a subtree it does not own and
    /// must not outlive (the `Stepper`'s shown step content, issue #2195): when
    /// the subtree it came from is retired, the moved node goes with it.
    pub fn is_retired(&self) -> bool {
        self.doc
            .upgrade()
            .is_some_and(|doc| doc.borrow().is_retired(self.node_id))
    }

    /// This node's document identity (see [`DomTree::doc_key`]), or `0` if
    /// the document is already gone.
    ///
    /// Node ids are per-document slab indices, so anything that keys a registry
    /// by node id has to pair it with this or two documents on one thread will
    /// collide (issue #134). Two such registries live outside this crate — the
    /// mounted-editor registry and the focus-target registry (issue #147) — and
    /// both are handed a `NodeHandle`, which is why this is public.
    pub fn doc_key(&self) -> u64 {
        self.doc
            .upgrade()
            .map(|doc| doc.borrow().doc_key())
            .unwrap_or(0)
    }
}

impl std::fmt::Debug for NodeHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NodeHandle")
            .field("node_id", &self.node_id)
            .field("valid", &self.is_valid())
            .finish()
    }
}

#[cfg(test)]
mod replace_classes_tests;
#[cfg(test)]
mod tests;
