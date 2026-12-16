//! Building with a scope: creating nodes, owners, child scopes, effects and
//! cleanups, and the document handles a render reaches through it.

use super::*;

impl RenderScope {
    /// Create a new element and return a handle to it.
    #[doc(hidden)]
    pub fn create_element(&mut self, tag: &str) -> NodeHandle {
        let doc = self.doc().expect("Document dropped");
        let node_id = doc.borrow_mut().create_element(tag);
        NodeHandle::new(self.own(node_id), self.doc.clone())
    }

    /// Create a new text node and return a handle to it.
    #[doc(hidden)]
    pub fn create_text(&mut self, text: &str) -> NodeHandle {
        let doc = self.doc().expect("Document dropped");
        let node_id = doc.borrow_mut().create_text(text);
        NodeHandle::new(self.own_text(node_id), self.doc.clone())
    }

    /// Create a reactive text node wrapped in a span with a tracking ID.
    ///
    /// Returns `(container_handle, reactive_id)` where:
    /// - `container_handle` is the span element that should be appended to the parent
    /// - `reactive_id` is the unique ID for tracking this reactive text node
    #[doc(hidden)]
    pub fn create_reactive_text(&mut self, initial_text: &str) -> (NodeHandle, usize) {
        let reactive_id = next_reactive_id();
        let doc = self.doc().expect("Document dropped");

        // Create a span wrapper with the reactive ID attribute
        let span_id = doc.borrow_mut().create_element("span");
        let span = NodeHandle::new(self.own(span_id), self.doc.clone());
        span.set_attribute("data-rid-reactive", &reactive_id.to_string());
        span.set_attribute("style", "display:contents"); // Invisible wrapper

        // Create the text node inside the span
        let text_id = doc.borrow_mut().create_text(initial_text);
        self.own_text(text_id);
        doc.borrow_mut().append_child(span_id, text_id);

        tracing::debug!(
            "Created reactive text: id={}, initial='{}', span_id={:?}",
            reactive_id,
            if initial_text.len() > 20 {
                &initial_text[..20]
            } else {
                initial_text
            },
            span_id
        );

        (span, reactive_id)
    }

    /// Create a comment node (useful as a placeholder/marker).
    #[doc(hidden)]
    pub fn create_comment(&mut self, text: &str) -> NodeHandle {
        let doc = self.doc().expect("Document dropped");
        let node_id = doc.borrow_mut().create_comment(text);
        NodeHandle::new(self.own(node_id), self.doc.clone())
    }

    /// Make this scope the ambient owner until the returned guard drops.
    ///
    /// Resources created while the guard is live — signals, memos, effects,
    /// event handlers — are attributed to this scope (issue #141). The render
    /// sites wrap exactly the user render call:
    ///
    /// ```ignore
    /// let node = { let _owner = child_scope.push_owner(); view(&item, &mut child_scope) };
    /// ```
    ///
    /// It says nothing about node ownership (issue #732): that is the parent
    /// a scope is given at construction ([`RenderScope::with_parent`]).
    ///
    /// Takes `&self` and returns a lifetime-free guard, so the `&mut` borrow of
    /// the same scope on the next line is still legal.
    #[doc(hidden)]
    pub fn push_owner(&self) -> crate::reactive::OwnerGuard {
        self.reactive_scope.push_owner()
    }

    /// What this scope owns. See [`OwnedCounts`](crate::reactive::OwnedCounts).
    #[doc(hidden)]
    pub fn owned_counts(&self) -> crate::reactive::OwnedCounts {
        self.reactive_scope.owned_counts()
    }

    /// A non-owning reference to this scope's reactive scope, for comparison
    /// and diagnostics. See [`Owner`](crate::reactive::Owner).
    #[doc(hidden)]
    pub fn owner(&self) -> crate::reactive::Owner {
        self.reactive_scope.owner()
    }

    /// Create a child scope for nested rendering.
    ///
    /// Child scopes are cleaned up when the parent scope is disposed.
    ///
    /// # Warning
    ///
    /// Resources created through the returned `&mut` are attributed to the
    /// **ambient** owner — normally the parent — not to the child, because the
    /// returned reference outlives any guard this method could hand back. Its
    /// only caller is a test; prefer [`RenderScope::with_parent`] plus
    /// [`push_owner`](RenderScope::push_owner).
    #[doc(hidden)]
    pub fn child_scope(&mut self, parent: &NodeHandle) -> &mut RenderScope {
        let scope = RenderScope::with_parent(
            self.doc().expect("Document dropped"),
            parent.node_id,
            Some(self.id),
        );
        self.children.push(scope);
        self.children.last_mut().unwrap()
    }

    /// Create an effect that runs when its dependencies change.
    ///
    /// The effect is stored in this scope's reactive scope. When the scope
    /// is disposed, the effect will be disposed as well, preventing memory
    /// leaks and stale effects trying to update removed DOM nodes.
    pub fn create_effect<F: FnMut() + 'static>(&mut self, f: F) {
        let effect = Effect::new(f);
        // Store effect in this scope - will be disposed when scope is disposed
        self.reactive_scope.add_effect(effect);
    }

    /// Adopt an already-created effect into this scope.
    ///
    /// The effect will be disposed when this scope is disposed.
    pub fn create_effect_from(&mut self, effect: Effect) {
        self.reactive_scope.add_effect(effect);
    }

    /// Create a deferred effect that doesn't run immediately.
    pub fn create_effect_deferred<F: FnMut() + 'static>(&mut self, f: F) {
        let effect = Effect::new_deferred(f);
        self.reactive_scope.add_effect(effect);
    }

    /// Register a cleanup function to run when this scope is disposed.
    ///
    /// Delegates to the reactive [`Scope`], which runs its cleanups from its own
    /// `Drop` as well as from `dispose()`. Keeping a second list on `RenderScope`
    /// meant cleanups were lost on every drop-only teardown, because
    /// `Drop for RenderScope` does nothing and only the by-value `dispose()`
    /// drained that list (issue #141).
    pub fn on_cleanup<F: FnOnce() + 'static>(&mut self, f: F) {
        self.reactive_scope.on_cleanup(f);
    }

    /// Get a handle to the parent node.
    pub fn parent(&self) -> NodeHandle {
        NodeHandle::new(self.parent_id, self.doc.clone())
    }

    /// Get a weak reference to the document for creating NodeHandles.
    pub fn doc_weak(&self) -> Weak<RefCell<dyn DomDocument>> {
        self.doc.clone()
    }

    /// Get a handle to the document root element (html).
    ///
    /// Useful for resetting scroll position on the root element.
    pub fn root_handle(&self) -> NodeHandle {
        let doc = self.doc().expect("Document dropped");
        let root_id = doc.borrow().root();
        NodeHandle::new(root_id, self.doc.clone())
    }

    /// Get a handle to the body element.
    ///
    /// Useful for resetting scroll position on the body element.
    pub fn body_handle(&self) -> NodeHandle {
        let doc = self.doc().expect("Document dropped");
        let body_id = doc.borrow().body();
        NodeHandle::new(body_id, self.doc.clone())
    }

    /// Reset scroll position on root (html) and body elements to zero.
    ///
    /// This is useful for fixed-position overlays (drawers, modals) that need
    /// to appear at the top of the viewport regardless of current scroll state.
    /// Call this when opening such overlays.
    pub fn reset_document_scroll(&self) {
        self.root_handle().set_scroll_top(0.0);
        self.body_handle().set_scroll_top(0.0);
    }
}
