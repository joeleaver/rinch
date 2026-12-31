//! `reactive_component_dom` and the site bundles `rsx!` compiles a
//! re-rendering component into (generated code only).

use crate::dom::*;

// ============================================================================
// reactive_component_dom
// ============================================================================

/// One call into a re-rendering component's **site bundle** (issue #1190).
///
/// `rsx!` compiles a component that re-renders for a reactive struct prop, and
/// that carries reactive root bindings (`style:`, `class:`, a style shorthand,
/// a hyphenated attribute), into a single closure — a [`SiteFn`] — that both
/// renders the component and evaluates each binding. Everything the caller's
/// tokens name is captured by that one closure, exactly once, as it was when
/// the bindings were evaluated inside the render closure; the bindings
/// themselves run in effects owned by the render, which call back into the
/// bundle with [`SiteCall::Binding`]. Generated code only.
#[doc(hidden)]
pub enum SiteCall<'a> {
    /// Render into the per-render child scope. The second field is the bundle
    /// itself, so a binding effect created during the render can hold it.
    Render(&'a mut RenderScope, &'a Rc<SiteFn>),
    /// Evaluate the root binding with this index and hand its value, as
    /// text, to the sink. The text is formatted into a buffer kept across
    /// runs ([`with_formatted`](crate::dom::with_formatted)) and only lent, so
    /// a run allocates no `String` of its own (#3389).
    Binding(u32, &'a mut dyn FnMut(&str)),
}

/// What a [`SiteFn`] answers: a [`SiteCall::Render`] a node, a
/// [`SiteCall::Binding`] nothing (its value went to the sink). Generated code
/// only.
#[doc(hidden)]
pub enum SiteOut {
    /// The rendered component root.
    Node(NodeHandle),
    /// A binding handed its value to the sink.
    Written,
}

impl SiteOut {
    /// The node of a [`SiteCall::Render`].
    pub fn into_node(self) -> NodeHandle {
        match self {
            SiteOut::Node(node) => node,
            SiteOut::Written => unreachable!("a site render answered a binding's value"),
        }
    }
}

/// A re-rendering component's site bundle; see [`SiteCall`].
#[doc(hidden)]
pub type SiteFn = dyn Fn(SiteCall<'_>) -> SiteOut;

/// Re-render a component whenever signals read inside `render_fn` change.
///
/// This uses the same marker + Effect + DOM swap pattern as `show_dom`.
/// The entire component is reconstructed on each signal change — suitable for
/// component props that are closures (e.g., `variant: {|| if active.get() { "filled" } else { "light" }}`).
///
/// Unlike `show_dom`/`match_dom`/`for_each_dom`, `render_fn` runs **tracked**:
/// its signal reads are the only thing that can schedule a re-render, and the
/// runtime cannot tell a prop read from a subtree read — only the caller knows
/// where that line is. So a caller whose `render_fn` renders a user subtree
/// must draw it itself: read the driving values in the tracked region and wrap
/// the subtree render in [`crate::reactive::untracked`], or an incidental read
/// deep in the subtree rebuilds the whole component — and resets its
/// component-local state — on every change (issue #390). The `rsx!` macro's
/// generated `render_fn` does exactly that: prop closures tracked, children +
/// `Component::render` untracked.
///
pub(crate) use render_scope::sweep_for_discard;

/// **Test-only.** `(retired nodes handed to an insertion verb, warnings
/// logged)` on this thread so far (issues #733, #1456). See
/// `render_scope::note_retired_insertion`.
#[doc(hidden)]
pub fn __retired_insertions() -> (u64, usize) {
    render_scope::__retired_insertion_counts()
}

/// Release the scratch container an `rsx!` component site builds its children
/// in (issue #719).
///
/// A component site mints a `<template>`, renders the site's children into it,
/// reads them back out with [`NodeHandle::children`] and hands them to
/// `Component::render`, which re-parents the ones it adopts into its own tree.
/// The container is then dead — and it is dead in the one way scope ownership
/// cannot see: **it is in no subtree**, never having been attached to anything,
/// so the recursive discard of a branch's content root never reaches it. One
/// orphan per component render, measured at `+100` over 200 toggles of
/// `if open { Card {} }` on `rinch-web`.
///
/// Anything still under the container was **not** adopted, so it leaves with it —
/// by the same ownership rule the reactive helpers use, applied one level down:
/// a leftover the site built is discarded, a leftover the site was *handed*
/// (`Card { {captured.clone()} }` where `Card` ignores its children) is only
/// detached, so a caller's subtree is never retired out from under it. A
/// leftover the site built may itself hold a captured handle nested further
/// in (issue #732), which is detached before the leftover is discarded.
///
/// Call it **after** `Component::render`, so the children it adopted have
/// already been re-parented out.
pub fn release_scratch_container(scope: &RenderScope, container: &NodeHandle) {
    for leftover in container.children() {
        if scope.created(leftover.node_id()) {
            let mut captured = Vec::new();
            sweep_for_discard(&leftover, Some(scope.id()), &mut captured);
            for node in captured {
                node.remove();
            }
            leftover.discard_swept();
        } else {
            leftover.remove();
        }
    }
    container.discard();
}

/// What `ref: target` on an element in `rsx!` does (issue #1779): hand the app
/// the element's [`NodeHandle`] through `target`, and take it back when the
/// element goes.
///
/// `target` is set to `Some(node)` now — `rsx!` calls this once the element's
/// attributes and children are built, before it is appended to its parent — and
/// to `None` when `scope` is disposed: the branch it was in is hidden, its `for`
/// row is removed, its component re-renders or unmounts. The clear happens only
/// while `target` still holds **this** node, so an element that replaced it (a
/// re-shown branch, a component's next render) is not cleared by the old one's
/// cleanup, whichever order the two run in; and only while `target` is alive.
/// It is made untracked, so a cleanup that runs inside an effect subscribes
/// that effect to nothing.
///
/// The set runs a reader at once when no batch is open (a mount, an effect
/// re-rendering a branch): the node is not attached to its parent yet, so
/// [`NodeHandle::bounding_rect`] answers `None` there — read the handle from
/// an event handler, or after mount. A `target` named by two elements holds
/// the last one built and is cleared when **that** one goes, even if the other
/// is still mounted.
///
/// On a component, `rsx!` binds the component's **root** element.
pub fn bind_node_ref(
    scope: &mut RenderScope,
    target: crate::reactive::Signal<Option<NodeHandle>>,
    node: &NodeHandle,
) {
    let (doc, node_id) = (node.doc.clone(), node.node_id);
    target.set(Some(node.clone()));
    scope.on_cleanup(move || {
        crate::reactive::untracked_handler(|| {
            let holds_this = target
                .try_with(|held| {
                    held.as_ref()
                        .is_some_and(|h| h.node_id == node_id && Weak::ptr_eq(&h.doc, &doc))
                })
                .unwrap_or(false);
            if holds_this {
                target.set(None);
            }
        });
    });
}

/// A `render_fn` that **memoises** — one that hands back a subtree it built
/// once, rather than building afresh — is supported on both backends, and is the
/// #654 shape. The previous output leaves by whichever verb its ownership says
/// (issue #719): built through this call's scope, it is discarded and the
/// backend reclaims it; handed in from outside, it is only detached and comes
/// back on the next run.
///
/// Returns the marker comment node. The caller should NOT append it again.
pub fn reactive_component_dom<R>(
    scope: &mut RenderScope,
    parent: &NodeHandle,
    render_fn: R,
) -> NodeHandle
where
    R: Fn(&mut RenderScope) -> NodeHandle + 'static,
{
    // The owner of the code placing this component: each render's handler
    // props are built under it, not under that render's scope (issue #3027).
    let caller_owner = crate::reactive::CreatorOwner::capture();
    reactive_component_dom_for_caller(scope, parent, caller_owner, render_fn)
}

/// [`reactive_component_dom`] with the caller's owner given rather than
/// captured: what each render's
/// [`RenderScope::caller_owner`](RenderScope::caller_owner) answers.
///
/// `rsx!` passes one for a re-rendering component nested among the children of
/// another (issue #3030): that code is built inside the outer component's
/// render, whose scope is the ambient owner there, but the caller of the outer
/// component wrote it, so the inner one's handler props are that caller's too.
#[doc(hidden)]
pub fn reactive_component_dom_for_caller<R>(
    scope: &mut RenderScope,
    parent: &NodeHandle,
    caller_owner: crate::reactive::CreatorOwner,
    render_fn: R,
) -> NodeHandle
where
    R: Fn(&mut RenderScope) -> NodeHandle + 'static,
{
    let marker = scope.create_comment("component");
    parent.append_child(&marker);

    let current_content: Rc<RefCell<Vec<NodeHandle>>> = Rc::new(RefCell::new(Vec::new()));
    let current_scope: Rc<RefCell<Option<RenderScope>>> = Rc::new(RefCell::new(None));
    let doc_weak = scope.doc_weak();
    let parent_id = parent.node_id();
    // Every output scope names the scope this call was made from as its
    // parent (issue #732) — see the matching note in `show_dom`.
    let creator_scope_id = scope.id();

    let cc = current_content.clone();
    let cs = current_scope.clone();
    let m = marker.clone();

    let effect = crate::reactive::Effect::new(crate::leftovers::runs_again(move || {
        // Dispose old scope (cleans up nested effects).
        //
        // `take()` on its own line so the `RefMut` is not held across the
        // dispose — see the matching note in `show_dom` (issue #141).
        let old = cs.borrow_mut().take();

        // Ownership decides the verb, exactly as in `show_dom` (issue #719).
        // A `render_fn` that *builds* its output — what `rsx!` generates —
        // creates it through this scope, so the previous output is `discard`ed
        // and the backend lets go of it. A `render_fn` that memoises and hands
        // back a subtree it built once is supported too: that node is not this
        // scope's, so it is only detached and the next run re-inserts it. A
        // *nested* captured handle (issue #732) has to be found while `old` can
        // still answer `created`, before it is disposed below.
        let mut captured: Vec<NodeHandle> = Vec::new();
        let doomed: Vec<(NodeHandle, bool)> = cc
            .borrow_mut()
            .drain(..)
            .map(|node| {
                let owned = old.as_ref().is_some_and(|s| s.created(node.node_id()));
                if owned && let Some(s) = old.as_ref() {
                    sweep_for_discard(&node, Some(s.id()), &mut captured);
                }
                (node, owned)
            })
            .collect();

        if let Some(old) = old {
            old.dispose();
        }
        // Detach every captured descendant before any discard below can reach
        // it (issue #732).
        for node in captured {
            node.remove();
        }
        // Removal of either kind cancels the subtree's transitions and
        // animations in the document implementation (#699); stamping inline
        // `transition: none` here disarmed it permanently (#704).
        for (node, owned) in doomed {
            if owned {
                node.discard_swept();
            } else {
                node.remove();
            }
        }
        // Render fresh
        if let Some(doc) = doc_weak.upgrade() {
            let mut child_scope = RenderScope::with_parent(doc, parent_id, Some(creator_scope_id));
            child_scope.set_caller_owner(caller_owner.clone());
            // The component's own resources belong to its own scope, not to the
            // effect that re-renders it (issue #141). This is the deepest reach
            // of the ambient owner: `render_fn` runs arbitrary user
            // `Component::render` code.
            let node = {
                let _owner = child_scope.push_owner();
                render_fn(&mut child_scope)
            };
            m.insert_after(&node);
            cc.borrow_mut().push(node);
            *cs.borrow_mut() = Some(child_scope);
        }
    }));
    scope.create_effect_from(effect);
    marker
}

// ============================================================================
// Tests
// ============================================================================

/// How many distinct invalid selectors [`warn_invalid_selector`] reports
/// before it stops.
pub const MAX_WARNED_SELECTORS: usize = 32;

/// Report that `selector` is not a valid CSS selector (#1796): a backend's
/// `query_selector` answers nothing for it where a browser throws a
/// `SyntaxError`. One `tracing::warn!` per distinct string, for the first
/// [`MAX_WARNED_SELECTORS`] strings in the process; the backends call it.
#[doc(hidden)]
pub fn warn_invalid_selector(selector: &str) {
    use std::collections::HashSet;
    use std::sync::{LazyLock, Mutex};
    static WARNED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);
    let mut warned = WARNED.lock().unwrap_or_else(|e| e.into_inner());
    if warned.len() < MAX_WARNED_SELECTORS && warned.insert(selector.to_owned()) {
        tracing::warn!(
            selector,
            "query_selector: not a valid CSS selector, so it matches nothing \
             (a browser throws a SyntaxError)"
        );
    }
}
