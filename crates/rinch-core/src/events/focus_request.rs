//! Programmatic focus requests: the parked [`FocusRequest`] slot, releases,
//! and the order the runtime applies them in.

use std::cell::Cell;

// Allows the document/editor to request that a specific element be focused.
// The runtime checks for and applies focus requests during event processing.

/// What a parked focus request asks the runtime to do (issue #695).
///
/// One slot, so the **last** request posted before the runtime next looks is
/// the one that happens. That is why an overlay's close posts a single
/// [`Restore`](Self::Restore) carrying everything the decision needs, rather
/// than deciding in the component and posting one of two things: two writes
/// would silently discard the first, and the component cannot see the facts
/// anyway — see [`needs_layout`](Self::needs_layout).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusRequest {
    /// Focus this node — [`DomFocus::focus_element`](crate::dom::DomFocus::focus_element).
    Node(u64),
    /// Focus this node with options —
    /// [`DomFocus::focus_element_with`](crate::dom::DomFocus::focus_element_with)
    /// (#3767). Applied as [`Node`](Self::Node) is, then the options.
    NodeWith(u64, crate::dom::FocusOptions),
    /// Move focus into this subtree —
    /// [`DomFocus::focus_into`](crate::dom::DomFocus::focus_into).
    Into(u64, crate::dom::FocusIntoPolicy),
    /// Give the keyboard back to `opener` now that the overlay rooted at `root`
    /// has closed, or release it — the decision is the runtime's, at apply
    /// time. [`DomFocus::restore_focus`](crate::dom::DomFocus::restore_focus).
    Restore {
        /// Whoever held the keyboard when the overlay opened, if anyone.
        opener: Option<u64>,
        /// The closing overlay's root, which bounds the release: a claim that
        /// has moved *outside* it belongs to the user and is left alone.
        root: u64,
    },
}

impl FocusRequest {
    /// Whether resolving this needs a **fresh layout**, and so must not be
    /// answered inside the event dispatch that posted it (issue #695).
    ///
    /// Both of the overlay requests do, for the same reason and in opposite
    /// directions. An overlay opening is a class removal in the same effect
    /// flush, so its children still carry the zero-size boxes a `display: none`
    /// ancestor gave them and every "is this reachable" filter rejects the lot.
    /// An overlay *closing* is the mirror image: the opener it wants to hand the
    /// keyboard back to may itself have gone away or gone dark, and the box that
    /// says so is a layout behind.
    ///
    /// [`Node`](Self::Node) and [`NodeWith`](Self::NodeWith) do not — they are
    /// the pre-#695 `request_focus`, whose target is a node the caller already
    /// has in hand, and answering it
    /// immediately after a click handler is behaviour this must not change.
    ///
    /// A consumer that cannot promise a fresh layout **re-parks** these instead
    /// of applying them; taking one and resolving it against the stale tree
    /// consumes the slot and loses the move for good, which is what
    /// `click_handling` and `activate_focused_node` did to every
    /// click-opened and Enter-opened overlay.
    pub fn needs_layout(&self) -> bool {
        matches!(self, Self::Into(..) | Self::Restore { .. })
    }
}

/// The one parked focus request, `(doc_key, request, seq)`. Swept by
/// document (#2797) by hand: one slot for every document, not a map, so a
/// request is last-wins across documents as it always was; the sweep clears it
/// when it is the dying document's.
struct FocusSlot(Option<(u64, FocusRequest, u64)>);

impl crate::ForgetDoc for FocusSlot {
    fn take_doc(&mut self, doc: u64) -> crate::Removed {
        match self.0 {
            Some((key, ..)) if key == doc => {
                self.0 = None;
            }
            _ => {}
        }
        // A request is plain data: nothing to drop later.
        Vec::new()
    }

    fn entries_for_doc(&self, doc: u64) -> usize {
        usize::from(matches!(self.0, Some((key, ..)) if key == doc))
    }
}

crate::doc_keyed! {
    /// `(doc_key, request, seq)` — the document key scopes the request so a runtime
    /// driving one document never consumes (and misapplies) a focus request
    /// posted by another document on the same thread (issue #134). `seq` orders
    /// it against the parked releases ([`post_release_request`]).
    static PENDING_FOCUS_REQUEST: FocusSlot = FocusSlot(None);
    /// `(doc_key, node_id, seq)` for every parked release, in posting order: a
    /// list, swept by its entries' documents, because the order is the order
    /// they apply in.
    static PENDING_RELEASES: crate::DocList<(u64, u64, u64)> =
        crate::DocList::new(|r| Some(r.0));
}

thread_local! {
    /// The posting order shared by [`PENDING_FOCUS_REQUEST`] and
    /// [`PENDING_RELEASES`].
    static FOCUS_SEQ: Cell<u64> = const { Cell::new(0) };
}

fn next_focus_seq() -> u64 {
    FOCUS_SEQ.with(|c| {
        let seq = c.get().wrapping_add(1);
        c.set(seq);
        seq
    })
}

/// Request that a specific element be focused, identified by its document's
/// [`doc_key`](crate::dom::DomTree::doc_key) and node id.
/// The runtime will apply this focus before the next event processing cycle.
pub fn request_focus(doc_key: u64, node_id: u64) {
    post_focus_request(doc_key, FocusRequest::Node(node_id));
}

/// [`request_focus`] with [`FocusOptions`](crate::dom::FocusOptions) (#3767).
/// Options that ask for nothing post a plain [`FocusRequest::Node`].
pub fn request_focus_with(doc_key: u64, node_id: u64, options: crate::dom::FocusOptions) {
    let request = if options == crate::dom::FocusOptions::default() {
        FocusRequest::Node(node_id)
    } else {
        FocusRequest::NodeWith(node_id, options)
    };
    post_focus_request(doc_key, request);
}

/// Park any [`FocusRequest`] for `doc_key`, replacing whatever was parked.
///
/// Replaces only the parked *request*: a release parked before it
/// ([`post_release_request`]) stays, and is applied first.
pub fn post_focus_request(doc_key: u64, request: FocusRequest) {
    let seq = next_focus_seq();
    PENDING_FOCUS_REQUEST.with_mut(|c| c.0 = Some((doc_key, request, seq)));
}

/// Consume the pending focus request **if it targets the given document**.
/// Called by the runtime during event processing with its own document's key;
/// a request posted by a different document is left in place for that
/// document's runtime to pick up.
///
/// Takes the request alone. A runtime that also honours releases
/// ([`post_release_request`]) drains both, in posting order, with
/// [`take_pending_focus_steps`].
pub fn take_pending_focus_request(doc_key: u64) -> Option<FocusRequest> {
    PENDING_FOCUS_REQUEST.with_mut(|c| match c.0 {
        Some((key, request, _)) if key == doc_key => {
            c.0 = None;
            Some(request)
        }
        _ => None,
    })
}

/// Ask the runtime to take the keyboard away from `node_id` **if it holds it**
/// when the request is applied, leaving nothing focused — what a press on
/// page content that takes no focus does. If something else holds the
/// keyboard by then, nothing happens. `EditorHandle::blur` posts one for its
/// container.
///
/// Applied at the same points as a [`FocusRequest`], and **in posting order
/// with it**: a `focus()` then a release of the same node in one turn leaves
/// nothing focused, and a release then a `focus()` leaves the node focused.
/// A release does not take the request slot, so it never discards a parked
/// request, and a later request never discards it. Releases accumulate: two
/// editors released in one turn are both released.
pub fn post_release_request(doc_key: u64, node_id: u64) {
    let seq = next_focus_seq();
    PENDING_RELEASES.with_mut(|r| r.push((doc_key, node_id, seq)));
}

/// One parked piece of focus work, as [`take_pending_focus_steps`] hands it out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusStep {
    /// The parked [`FocusRequest`].
    Request(FocusRequest),
    /// Release the keyboard from this node if it holds it
    /// ([`post_release_request`]).
    Release(u64),
}

/// Whether `doc_key` has a parked [`FocusRequest`] that
/// [needs a layout](FocusRequest::needs_layout) — the one kind
/// [`take_pending_focus_steps`] leaves parked for a consumer that has not
/// laid out. A runtime about to route a key asks this, and lays out first
/// when it answers `true`, so the key reaches the field the request focuses
/// rather than going nowhere (issue #2731).
pub fn pending_focus_request_needs_layout(doc_key: u64) -> bool {
    PENDING_FOCUS_REQUEST.with(
        |c| matches!(c.0, Some((key, request, _)) if key == doc_key && request.needs_layout()),
    )
}

/// Consume the focus work parked for `doc_key` — its [`FocusRequest`], if the
/// slot holds one for this document, and every release posted for it — **in
/// posting order**, for the runtime to apply one after another.
///
/// `layout_is_fresh: false` is for a consumer that has not run a layout since
/// the code that posted (the drains right after an event handler): if the
/// parked request [needs a layout](FocusRequest::needs_layout), **nothing** is
/// taken, so the request and the releases around it wait together for a
/// consumer that has laid out and keep their order. (Taking the releases
/// alone would apply one posted *after* the request before it.)
pub fn take_pending_focus_steps(doc_key: u64, layout_is_fresh: bool) -> Vec<FocusStep> {
    let request = PENDING_FOCUS_REQUEST.with(|c| match c.0 {
        Some((key, request, seq)) if key == doc_key => Some((request, seq)),
        _ => None,
    });
    if let Some((request, _)) = request
        && !layout_is_fresh
        && request.needs_layout()
    {
        return Vec::new();
    }
    if request.is_some() {
        PENDING_FOCUS_REQUEST.with_mut(|c| c.0 = None);
    }
    let mut steps: Vec<(u64, FocusStep)> = PENDING_RELEASES.with_mut(|r| {
        let mut mine = Vec::new();
        r.retain(|&(key, node, seq)| {
            if key == doc_key {
                mine.push((seq, FocusStep::Release(node)));
                false
            } else {
                true
            }
        });
        mine
    });
    if let Some((request, seq)) = request {
        steps.push((seq, FocusStep::Request(request)));
    }
    // Sequence numbers wrap only after 2^64 posts; a plain sort is the order.
    steps.sort_by_key(|&(seq, _)| seq);
    steps.into_iter().map(|(_, step)| step).collect()
}
