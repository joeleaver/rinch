//! Show component for conditional rendering.
//!
//! The Show component enables fine-grained conditional rendering in Rinch.
//! Unlike full re-renders, Show surgically updates only the affected DOM nodes
//! when the condition changes.
//!
//! # How It Works
//!
//! 1. On initial render, Show evaluates the condition and renders either
//!    children (true) or fallback (false)
//! 2. An Effect is created that watches the condition
//! 3. When the condition changes:
//!    - The old content's scope is disposed (cleaning up nested effects)
//!    - Old DOM nodes are removed
//!    - New content is rendered with a fresh scope
//!
//! # Marker-Based Rendering
//!
//! Show uses a comment marker node (`<!-- show -->`) instead of a wrapper
//! `<span>` element. Content is inserted as siblings after the marker in the
//! parent. This avoids polluting the DOM tree with extra elements that would
//! break CSS flex/grid layouts.
//!
//! # Example
//!
//! ```ignore
//! let visible = Signal::new(true);
//!
//! rsx! {
//!     Show {
//!         when: {|| visible.get()},
//!         fallback: |__scope| rsx! { div { "Hidden" } },
//!         div { "Shown!" }
//!     }
//! }
//! ```
//!
//! # Nested Shows
//!
//! Shows can be nested. Each Show manages its own scope, so disposing
//! a parent Show also disposes all nested Shows.
//!
//! # Scope Lifecycle
//!
//! When the condition changes, the old content's scope is disposed BEFORE
//! removing DOM nodes. This ensures all nested effects are cleaned up
//! properly, preventing:
//! - Memory leaks from accumulated effects
//! - Wasted CPU from effects running on removed content
//! - Potential crashes from effects updating removed nodes

use std::cell::RefCell;
use std::rc::Rc;

use crate::dom::{NodeHandle, RenderScope};
use crate::reactive::Effect;

/// Fine-grained conditional rendering that surgically updates the DOM.
///
/// Uses a comment marker node instead of a wrapper element. Content is
/// inserted as siblings after the marker in the parent, avoiding any
/// interference with CSS flex/grid layouts.
///
/// # Arguments
///
/// * `scope` - The render scope for creating DOM nodes
/// * `parent` - The parent node to insert the marker and content into
/// * `when` - A closure that returns the condition to evaluate
/// * `then_fn` - A closure that builds content when condition is true
/// * `else_fn` - Optional closure that builds content when condition is false
///
/// # Returns
///
/// The comment marker NodeHandle. The caller should NOT append this to
/// the parent — it is already inserted.
///
/// # How It Works
///
/// 1. Creates a `<!-- show -->` comment marker and appends it to the parent
/// 2. Evaluates the condition and renders initial content as sibling after marker
/// 3. Creates an Effect that watches the condition
/// 4. When condition changes:
///    - Disposes the old child scope (cleaning up nested effects)
///    - Removes old DOM content nodes
///    - Creates new child scope and renders new content after the marker
pub fn show_dom<W, T, E>(
    scope: &mut RenderScope,
    parent: &NodeHandle,
    when: W,
    then_fn: T,
    else_fn: Option<E>,
) -> NodeHandle
where
    W: Fn() -> bool + 'static,
    T: Fn(&mut RenderScope) -> NodeHandle + 'static,
    E: Fn(&mut RenderScope) -> NodeHandle + 'static,
{
    show_dom_impl(scope, parent, when, then_fn, else_fn, false)
}

/// [`show_dom`] for a then-branch that reads a value out of the condition:
/// the target of an rsx `if let` whose pattern binds a name (issue #2105).
///
/// Everything [`show_dom`] does, plus one thing: while the condition stays
/// `true`, every re-run of `when` — that is, every change to a reactive value
/// it read — **rebuilds** the then-branch (old scope disposed, old markup
/// removed, `then_fn` run again), because `then_fn` re-reads the value the
/// pattern bound and the branch it built from the old one is stale.
///
/// There is no value comparison: `when` returns only a `bool`, and the value
/// it matched need not be `PartialEq`, `Clone` or `'static`. The equality
/// cut-off is upstream — a [`Memo`](crate::reactive::Memo) scrutinee does not
/// re-run `when` when its value is equal, and neither does
/// [`Signal::set_if_changed`](crate::reactive::Signal::set_if_changed). The
/// else branch is never rebuilt by a re-run (it binds nothing).
pub fn show_dom_rebinding<W, T, E>(
    scope: &mut RenderScope,
    parent: &NodeHandle,
    when: W,
    then_fn: T,
    else_fn: Option<E>,
) -> NodeHandle
where
    W: Fn() -> bool + 'static,
    T: Fn(&mut RenderScope) -> NodeHandle + 'static,
    E: Fn(&mut RenderScope) -> NodeHandle + 'static,
{
    show_dom_impl(scope, parent, when, then_fn, else_fn, true)
}

fn show_dom_impl<W, T, E>(
    scope: &mut RenderScope,
    parent: &NodeHandle,
    when: W,
    then_fn: T,
    else_fn: Option<E>,
    rebind_then: bool,
) -> NodeHandle
where
    W: Fn() -> bool + 'static,
    T: Fn(&mut RenderScope) -> NodeHandle + 'static,
    E: Fn(&mut RenderScope) -> NodeHandle + 'static,
{
    // Create comment marker and insert into parent
    let marker = scope.create_comment("show");
    parent.append_child(&marker);

    let parent_id = parent.node_id();

    // Every content scope this call builds — now, or from the effect much
    // later — names the scope `show_dom` was called from as its parent, so
    // what it builds belongs to that render (issue #732). Captured once: by
    // the time the effect re-runs, nothing of that render is on the stack.
    let creator_scope_id = scope.id();

    // Store render functions as Rc for sharing with Effect
    let then_fn = Rc::new(then_fn);
    let else_fn = else_fn.map(Rc::new);

    // Track current state
    let showing = Rc::new(RefCell::new(when()));
    // Track owned content nodes (siblings after marker)
    let current_content: Rc<RefCell<Vec<NodeHandle>>> = Rc::new(RefCell::new(Vec::new()));
    // Track the current child scope for proper disposal
    let current_scope: Rc<RefCell<Option<RenderScope>>> = Rc::new(RefCell::new(None));

    // Get weak doc reference for creating new scopes in Effect
    let doc_weak = scope.doc_weak();
    let marker_clone = marker.clone();

    // Helper: render content and insert after marker
    fn insert_content_after_marker(
        doc_weak: &std::rc::Weak<RefCell<dyn crate::dom::DomDocument>>,
        parent_id: crate::dom::NodeId,
        marker: &NodeHandle,
        render_fn: &dyn Fn(&mut RenderScope) -> NodeHandle,
        current_content: &Rc<RefCell<Vec<NodeHandle>>>,
        current_scope: &Rc<RefCell<Option<RenderScope>>>,
        creator_scope_id: crate::dom::ScopeId,
    ) {
        if let Some(doc) = doc_weak.upgrade() {
            let mut child_scope = RenderScope::with_parent(doc, parent_id, Some(creator_scope_id));
            // Resources the branch creates belong to the branch's own scope, so
            // flipping the condition takes them with it (issue #141). Covers
            // both entry paths — initial render and the effect-driven swap.
            let content = {
                let _owner = child_scope.push_owner();
                render_fn(&mut child_scope)
            };
            marker.insert_after(&content);
            current_content.borrow_mut().push(content);
            *current_scope.borrow_mut() = Some(child_scope);
        }
    }

    // Create Effect that swaps content when condition changes
    let showing_clone = showing.clone();
    let current_content_clone = current_content.clone();
    let current_scope_clone = current_scope.clone();
    let doc_weak_clone = doc_weak.clone();
    let then_fn_init = then_fn.clone();
    let else_fn_init = else_fn.clone();
    let then_fn_clone = then_fn;
    let else_fn_clone = else_fn;
    let marker_effect = marker_clone.clone();
    // The effect's first run only subscribes: the initial branch is built
    // after it, below.
    let first_run = std::cell::Cell::new(true);
    // The effect is created *before* the initial branch is built, so it
    // subscribes to the condition's signals ahead of every effect the branch
    // creates and so runs first on a write (effects run in creation order,
    // issue #154). A nested `if let` on the same signal is then disposed by
    // this effect's rebuild before it can rebuild itself for nothing (issue
    // #2105). A write that lands *during* the initial build (the branch writing
    // a signal the condition reads) is parked in `pending` and replayed once
    // the build is in place, so it cannot swap content that is half-built.
    let building = Rc::new(std::cell::Cell::new(true));
    let pending = Rc::new(std::cell::Cell::new(false));
    let building_effect = building.clone();
    let pending_effect = pending.clone();

    let effect = Effect::new(crate::leftovers::runs_again(move || {
        let new_showing = when();
        let old_showing = *showing_clone.borrow();
        let first = first_run.replace(false);
        if building_effect.get() && !first {
            pending_effect.set(true);
            return;
        }

        // Swap when the condition flipped. A rebinding then-branch is also
        // rebuilt when `when` re-ran and still holds: a value it read changed,
        // and the branch destructured the old one (issue #2105).
        let rebind = rebind_then && new_showing && old_showing && !first;
        if new_showing != old_showing || rebind {
            *showing_clone.borrow_mut() = new_showing;

            // The `take()` is deliberately a separate statement: an `if let`
            // scrutinee's temporaries live through the then-block, so the
            // obvious one-liner holds `current_scope`'s `RefMut` across the
            // dispose. That used to be harmless, but disposal now runs user code
            // — cleanups, handler-closure drops, signal value drops (issue
            // #141) — and any of it that writes a signal flushes effects
            // synchronously, re-entering this very closure and panicking on the
            // outstanding borrow.
            let old_scope = current_scope_clone.borrow_mut().take();

            // Which verb each content node leaves by is decided by **who built
            // it** (issue #719), and the branch's own scope is the only thing
            // that knows. A root the closure built through that scope can never
            // be shown again once the branch flips, so it is `discard`ed and the
            // backend lets go of it — without this, an ordinary
            // `if open { p { "hi" } }` stranded a fresh subtree in `rinch-web`'s
            // two node maps on every toggle, which is #184's unbounded leak
            // restored. A root the closure was *handed* — the captured
            // `NodeHandle` of `if open { {panel} }` — is only detached, so the
            // next show puts it back.
            //
            // Read before the dispose below, not after: `dispose` runs user
            // code, and the ownership answer must be the one that was true when
            // the branch rendered. A content root the branch built may itself
            // hold a *captured* handle nested further in (issue #732); that
            // has to be found while `old_scope` is still alive too, since
            // discarding is recursive and the capture must come out of the
            // tree before the discard reaches it.
            let mut captured: Vec<NodeHandle> = Vec::new();
            let doomed: Vec<(NodeHandle, bool)> = current_content_clone
                .borrow_mut()
                .drain(..)
                .map(|node| {
                    let owned = old_scope
                        .as_ref()
                        .is_some_and(|s| s.created(node.node_id()));
                    if owned && let Some(s) = old_scope.as_ref() {
                        crate::dom::sweep_for_discard(&node, Some(s.id()), &mut captured);
                    }
                    (node, owned)
                })
                .collect();

            // DISPOSE the old scope BEFORE touching the DOM nodes, so nested
            // effects are cleaned up first.
            if let Some(old_scope) = old_scope {
                old_scope.dispose();
            }

            // Detach every captured descendant before any discard below can
            // reach it (issue #732).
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

            // Render new content after marker. Wrapped in untracked so
            // signal reads during branch rendering don't subscribe the
            // Show's condition-watching Effect. Branch content creates
            // its own effects for reactivity.
            if new_showing {
                crate::reactive::untracked(|| {
                    insert_content_after_marker(
                        &doc_weak_clone,
                        parent_id,
                        &marker_effect,
                        then_fn_clone.as_ref(),
                        &current_content_clone,
                        &current_scope_clone,
                        creator_scope_id,
                    );
                });
            } else if let Some(ref else_fn) = else_fn_clone {
                crate::reactive::untracked(|| {
                    insert_content_after_marker(
                        &doc_weak_clone,
                        parent_id,
                        &marker_effect,
                        else_fn.as_ref(),
                        &current_content_clone,
                        &current_scope_clone,
                        creator_scope_id,
                    );
                });
            }
        }
    }));

    // Initial render, after the effect exists (see `building` above).
    {
        let is_showing = *showing.borrow();
        if is_showing {
            insert_content_after_marker(
                &doc_weak,
                parent_id,
                &marker,
                then_fn_init.as_ref(),
                &current_content,
                &current_scope,
                creator_scope_id,
            );
        } else if let Some(ref else_fn) = else_fn_init {
            insert_content_after_marker(
                &doc_weak,
                parent_id,
                &marker,
                else_fn.as_ref(),
                &current_content,
                &current_scope,
                creator_scope_id,
            );
        }
    }

    building.set(false);
    if pending.replace(false) {
        effect.run();
    }

    // Attach the toggle effect to the parent scope so it lives as long as
    // the Show's container node. Previously stored globally which leaked.
    scope.create_effect_from(effect);

    marker
}

/// Builder for fine-grained Show rendering.
///
/// Provides a fluent API for building conditional content with RenderScope.
///
/// # Example
///
/// ```ignore
/// let visible = Signal::new(true);
///
/// FineShowBuilder::new(move || visible.get())
///     .then(|scope| {
///         let div = scope.create_element("div");
///         div.set_text("Shown!");
///         div
///     })
///     .fallback(|scope| {
///         let div = scope.create_element("div");
///         div.set_text("Hidden");
///         div
///     })
///     .build(scope, &parent)
/// ```
pub struct FineShowBuilder<W, T, E>
where
    W: Fn() -> bool + Clone + 'static,
    T: Fn(&mut RenderScope) -> NodeHandle + 'static,
    E: Fn(&mut RenderScope) -> NodeHandle + 'static,
{
    when: W,
    then_fn: Option<T>,
    else_fn: Option<E>,
}

impl<W> FineShowBuilder<W, fn(&mut RenderScope) -> NodeHandle, fn(&mut RenderScope) -> NodeHandle>
where
    W: Fn() -> bool + Clone + 'static,
{
    /// Create a new FineShowBuilder with the given condition.
    pub fn new(when: W) -> Self {
        FineShowBuilder {
            when,
            then_fn: None,
            else_fn: None,
        }
    }
}

impl<W, T, E> FineShowBuilder<W, T, E>
where
    W: Fn() -> bool + Clone + 'static,
    T: Fn(&mut RenderScope) -> NodeHandle + 'static,
    E: Fn(&mut RenderScope) -> NodeHandle + 'static,
{
    /// Set the content to render when condition is true.
    pub fn then<T2>(self, then_fn: T2) -> FineShowBuilder<W, T2, E>
    where
        T2: Fn(&mut RenderScope) -> NodeHandle + 'static,
    {
        FineShowBuilder {
            when: self.when,
            then_fn: Some(then_fn),
            else_fn: self.else_fn,
        }
    }

    /// Set the content to render when condition is false.
    pub fn fallback<E2>(self, else_fn: E2) -> FineShowBuilder<W, T, E2>
    where
        E2: Fn(&mut RenderScope) -> NodeHandle + 'static,
    {
        FineShowBuilder {
            when: self.when,
            then_fn: self.then_fn,
            else_fn: Some(else_fn),
        }
    }

    /// Build the Show and return the marker NodeHandle.
    ///
    /// The marker and content are inserted directly into `parent`.
    /// The returned handle should NOT be appended again.
    ///
    /// # Panics
    ///
    /// Panics if `then` was not called.
    pub fn build(self, scope: &mut RenderScope, parent: &NodeHandle) -> NodeHandle {
        let then_fn = self
            .then_fn
            .expect("FineShowBuilder: then() must be called");
        show_dom(scope, parent, self.when, then_fn, self.else_fn)
    }
}

#[cfg(test)]
#[path = "show_tests.rs"]
mod tests;
