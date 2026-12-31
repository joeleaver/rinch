//! `NodeHandle`: Tree operations: insertion, removal, replacement and traversal.

use crate::dom::*;

impl NodeHandle {
    /// Append a child node to this element.
    #[doc(hidden)]
    pub fn append_child(&self, child: &NodeHandle) {
        // A child that already has a parent is *moved*, and the parent it came
        // from has lost a child (issue #745). Read before the document changes,
        // and `None` unless something on the thread is watching for removals.
        let vacated = late_child::vacated_parent(child);
        if let Some(doc) = self.accessed_doc() {
            let (parent, moved) = (self.node_id, child.node_id);
            render_scope::note_retired_insertion(&*doc.borrow(), moved);
            release_focus_within(&doc, moved, false, |d| moves_in(d, parent, moved));
            doc.borrow_mut().append_child(self.node_id, child.node_id);
        }
        render_scope::unfile(child);
        late_child::notify_vacated(vacated.as_ref(), self);
        late_child::notify_inserted(self, child);
    }

    /// Remove a child node from this element. A node that is not this
    /// element's child is left where it is; [`remove`](Self::remove) takes a
    /// node out of whatever parent it has.
    pub fn remove_child(&self, child: &NodeHandle) {
        if let Some(doc) = self.accessed_doc() {
            let (parent, gone) = (self.node_id, child.node_id);
            release_focus_within(&doc, gone, false, |d| d.parent_node(gone) == Some(parent));
            // Nothing left this node, so no one is told that something did. A
            // node with no parent at all is filed as `remove()` files it.
            let (held_by, doc_key) = {
                let d = doc.borrow();
                (d.parent_node(gone), d.doc_key())
            };
            if held_by != Some(parent) {
                if held_by.is_none() {
                    render_scope::file_removed(child, doc_key);
                }
                return;
            }
            doc.borrow_mut().remove_child(self.node_id, child.node_id);
            // Detached as `remove()` detaches: filed under its minting scope
            // the same way (issue #1508).
            let detached = doc.borrow().parent_node(gone).is_none();
            if detached {
                render_scope::file_removed(child, doc_key);
            }
            // This node *is* the parent that lost a child, so there is no
            // parent to capture beforehand (issue #745).
            late_child::notify_removed(self);
        }
    }

    /// Insert a child before a reference node.
    ///
    /// A call that changes nothing (see
    /// [`DomTree::insert_before`](crate::dom::DomTree::insert_before)) tells no
    /// child observer and takes no focus.
    pub fn insert_before(&self, child: &NodeHandle, reference: &NodeHandle) {
        let Some(doc) = self.accessed_doc() else {
            return;
        };
        let (parent, moved, before) = (self.node_id, child.node_id, reference.node_id);
        {
            let d = doc.borrow();
            render_scope::note_retired_insertion(&*d, moved);
            let in_place =
                || d.parent_node(moved) == Some(parent) && d.next_sibling(moved) == Some(before);
            if d.is_retired(moved)
                || moved == before
                || d.parent_node(before) != Some(parent)
                || in_place()
            {
                return;
            }
        }
        let vacated = late_child::vacated_parent(child);
        release_focus_within(&doc, moved, false, |d| {
            d.parent_node(before) == Some(parent) && moves_in(d, parent, moved)
        });
        doc.borrow_mut().insert_before(parent, moved, before);
        // A keyed `for` reorder relocates a row with this verb, and the row's
        // parent does not change; `notify_vacated` declines that case, so a
        // reorder still fires one notification and not two (issue #745).
        render_scope::unfile(child);
        late_child::notify_vacated(vacated.as_ref(), self);
        late_child::notify_inserted(self, child);
    }

    /// Replace this node with another node.
    pub fn replace_with(&self, replacement: &NodeHandle) {
        let parent = self.parent_node();
        let vacated = late_child::vacated_parent(replacement);
        if let Some(doc) = self.accessed_doc() {
            // Both nodes leave where they are, when there is a place to
            // replace this one in and the replacement can go there.
            let (old, new) = (self.node_id, replacement.node_id);
            render_scope::note_retired_insertion(&*doc.borrow(), new);
            let replaces = move |d: &dyn DomDocument| {
                old != new
                    && d.parent_node(old)
                        .is_some_and(|parent| can_take(d, parent, new))
            };
            release_focus_within(&doc, old, false, replaces);
            release_focus_within(&doc, new, false, replaces);
            doc.borrow_mut()
                .replace_node(self.node_id, replacement.node_id);
            // The displaced node is detached as `remove()` detaches it, and
            // filed the same way (issue #1508).
            let (displaced, doc_key) = {
                let d = doc.borrow();
                (
                    old != new && parent.is_some() && d.parent_node(old).is_none(),
                    d.doc_key(),
                )
            };
            if displaced {
                render_scope::file_removed(self, doc_key);
            }
        }
        if let Some(parent) = parent {
            // Two nodes move: this one is displaced out of `parent`, and the
            // replacement may have come from somewhere else (issue #745).
            late_child::notify_removed(&parent);
            late_child::notify_vacated(vacated.as_ref(), &parent);
            // Unfiled only when it actually went in (issue #1508).
            if replacement
                .parent_node()
                .is_some_and(|p| p.node_id == parent.node_id)
            {
                render_scope::unfile(replacement);
            }
            late_child::notify_inserted(&parent, replacement);
        }
    }

    /// Remove this node from its parent, **leaving it re-insertable**.
    ///
    /// The subtree keeps its identity on every backend: append this handle again
    /// and the whole thing comes back (issue #719). Use it when the node may be
    /// shown again — a branch that toggles a captured handle.
    ///
    /// It stays re-insertable **for as long as the [`RenderScope`] that minted
    /// it lives** (issue #1508). A node still detached when that scope goes —
    /// the branch hides, the row leaves, the component unmounts, the
    /// [`Cached`] entry is dropped — is discarded then, subtree and all (a node
    /// another scope minted, nested inside, is only detached). Putting it back
    /// with any insertion verb (`append_child`, `insert_before`,
    /// `insert_after`, `replace_with`) before then makes it an ordinary node
    /// again: kept at the scope's end if it is in a tree. A node with no
    /// minting scope on record (raw backend access) is never discarded this
    /// way. Content that must outlive the scope that is rendering is built
    /// through [`RenderScope::build_cached`].
    ///
    /// When you are finished with the subtree for good, call
    /// [`discard`](Self::discard) instead, which releases it now. See
    /// [`DomTree::remove_node`] and [`DomTree::discard_node`] for what
    /// each backend reclaims.
    pub fn remove(&self) {
        let vacated = late_child::vacated_parent(self);
        if let Some(doc) = self.accessed_doc() {
            release_focus_within(&doc, self.node_id, false, |_| true);
            doc.borrow_mut().remove_node(self.node_id);
            let doc_key = doc.borrow().doc_key();
            render_scope::file_removed(self, doc_key);
        }
        if let Some(vacated) = vacated {
            late_child::notify_removed(&vacated);
        }
    }

    /// Remove this node and **release the backend's bookkeeping** for it and
    /// every descendant — you are finished with the subtree for good.
    ///
    /// Treat this handle, and every handle into the subtree, as **dead**: do not
    /// re-attach it, build a fresh node instead. Every backend retires it,
    /// making every operation on it a silent no-op: `rinch-dom` frees its slab
    /// slots and Taffy nodes (issue #723), `rinch-web` drops it from its node
    /// maps, and `MockDomDocument` forgets it. See
    /// [`DomTree::discard_node`] for the full contract.
    pub fn discard(&self) {
        // Before the backend lets go: a discarded id may be handed to the next
        // node the document mints, and an observer left behind under it would
        // then fire for a container that no longer exists (issue #716). Read the
        // parent here too, for the same reason — afterwards this node is
        // detached and may be retired (issue #745).
        let mut none = Vec::new();
        render_scope::unfile(self);
        render_scope::sweep_for_discard(self, None, &mut none);
        self.discard_swept();
    }

    /// [`discard`](Self::discard) for a subtree whose ownership records
    /// `render_scope::sweep_for_discard` has already dropped (issue #732).
    pub(crate) fn discard_swept(&self) {
        late_child::forget_node(self);
        let vacated = late_child::vacated_parent(self);
        if let Some(doc) = self.accessed_doc() {
            release_focus_within(&doc, self.node_id, false, |_| true);
            doc.borrow_mut().discard_node(self.node_id);
        }
        if let Some(vacated) = vacated {
            late_child::notify_removed(&vacated);
        }
    }

    /// Get the children of this node as NodeHandles.
    pub fn children(&self) -> Vec<NodeHandle> {
        if let Some(doc) = self.accessed_doc() {
            let child_ids = doc.borrow().get_children(self.node_id);
            child_ids
                .into_iter()
                .map(|id| NodeHandle::new(id, self.doc.clone()))
                .collect()
        } else {
            Vec::new()
        }
    }

    /// The document this handle points into, if it is still alive.
    ///
    /// For code that walks several nodes at once and would otherwise upgrade the
    /// same `Weak` once per step — [`late_child::notify_inserted`] does, on every
    /// insertion.
    pub(in crate::dom) fn doc_upgrade(&self) -> Option<Rc<RefCell<dyn DomDocument>>> {
        self.doc.upgrade()
    }

    /// Get the parent node.
    pub fn parent_node(&self) -> Option<NodeHandle> {
        let doc = self.accessed_doc()?;
        let parent_id = doc.borrow().parent_node(self.node_id)?;
        Some(NodeHandle::new(parent_id, self.doc.clone()))
    }

    /// A handle to another node of this handle's document, by id — for an id
    /// an event reported, such as [`WheelEvent::target`]. Like any handle, it
    /// answers as an absent node does if no node has that id.
    ///
    /// [`WheelEvent::target`]: crate::events::WheelEvent::target
    pub fn handle_for(&self, id: NodeId) -> NodeHandle {
        NodeHandle::new(id, self.doc.clone())
    }

    /// Get the next sibling node.
    pub fn next_sibling(&self) -> Option<NodeHandle> {
        let doc = self.accessed_doc()?;
        let sibling_id = doc.borrow().next_sibling(self.node_id)?;
        Some(NodeHandle::new(sibling_id, self.doc.clone()))
    }

    /// Insert a node after this node (as next sibling).
    pub fn insert_after(&self, new_node: &NodeHandle) {
        let vacated = late_child::vacated_parent(new_node);
        let mut inserted_into = None;
        if let Some(doc) = self.accessed_doc() {
            // Asked before the anchor's parent: a retired node handed in after
            // a retired anchor (a cached row after another) is still a loss
            // (issue #1456).
            let moved = new_node.node_id;
            render_scope::note_retired_insertion(&*doc.borrow(), moved);
            let (parent_id, mut next) = {
                let d = doc.borrow();
                // A discarded node, the anchor itself, or the node already
                // right after it: nothing changes (#356, #4000).
                let unchanged = d.is_retired(moved) || moved == self.node_id;
                let parent = d.parent_node(self.node_id).filter(|_| !unchanged);
                let next = parent.and_then(|_| d.next_sibling(self.node_id));
                (parent.filter(|_| next != Some(moved)), next)
            };
            if let Some(parent_id) = parent_id {
                let released = std::cell::Cell::new(false);
                release_focus_within(&doc, moved, false, |d| {
                    released.set(moves_in(d, parent_id, moved));
                    released.get()
                });
                // A backend may scan the siblings for this, so it is asked
                // again only when a focus listener has run.
                if released.get() {
                    next = doc.borrow().next_sibling(self.node_id);
                }
                if let Some(next_id) = next {
                    doc.borrow_mut().insert_before(parent_id, moved, next_id);
                } else {
                    doc.borrow_mut().append_child(parent_id, moved);
                }
                inserted_into = Some(parent_id);
            }
        }
        if let Some(parent_id) = inserted_into {
            let parent = NodeHandle::new(parent_id, self.doc.clone());
            late_child::notify_vacated(vacated.as_ref(), &parent);
            render_scope::unfile(new_node);
            late_child::notify_inserted(&parent, new_node);
        }
    }
}
