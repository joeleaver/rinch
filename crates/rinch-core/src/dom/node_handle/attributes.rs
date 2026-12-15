//! `NodeHandle`: Attributes and text: a node's attributes, text and live value.

use crate::dom::*;

impl NodeHandle {
    /// Set the text content of this node.
    ///
    /// For text nodes, this updates the text directly.
    /// For element nodes, this replaces all children with a single text node:
    /// the children are detached as [`remove`](Self::remove) detaches one (a
    /// handle to one still re-inserts), and an [`on_child_removed`] observer
    /// above this node is told they left (issue #1440).
    ///
    /// A child **this element's own render built** — minted by the
    /// [`RenderScope`] that minted this element, or by one descended from it —
    /// is filed under that scope (or, if it is gone, its nearest live
    /// ancestor) and discarded when that scope goes, if it is still detached
    /// then (issue #1487): nothing else could ever reclaim it. Putting it into
    /// a tree again with any insertion verb (`append_child`, `insert_before`,
    /// `insert_after`, `replace_with`) unfiles it, so from then on it is like
    /// any other node — kept at the scope's end if it is in a tree then, and
    /// discarded with the scope if it was `remove()`d again ([`remove`](Self::remove),
    /// issue #1508). A child the render was handed (another scope's, a
    /// [`cache_scope`](RenderScope::cache_scope)'s), or with no owner on
    /// record, is never filed.
    #[doc(hidden)]
    pub fn set_text(&self, text: &str) {
        if let Some(doc) = self.accessed_doc() {
            tracing::debug!(
                "NodeHandle::set_text(node={}, text_len={})",
                self.node_id.0,
                text.len()
            );
            release_focus_within(&doc, self.node_id, true, |_| true);
            // On an element the text replaces the child list, and a container
            // above that counts its children has to hear they left (issue
            // #1440). `None` — and no read — unless a removal observer is
            // registered and this node has children.
            let at_stake = late_child::children_at_stake(self);
            // The children this element's own render built: once the text
            // has orphaned them nothing can show them again, and no hide will
            // ever walk to them (issue #1487).
            let built = render_scope::orphans_at_stake(self, &doc);
            doc.borrow_mut().set_text_content(self.node_id, text);
            render_scope::file_orphans(self, built);
            late_child::notify_children_replaced(self, at_stake);
        } else {
            tracing::warn!(
                "NodeHandle::set_text FAILED - doc Weak reference is dead (node={})",
                self.node_id.0
            );
        }
    }

    /// Set an attribute on this element.
    ///
    /// # Panics
    /// May panic if called on a non-element node.
    #[doc(hidden)]
    pub fn set_attribute(&self, name: &str, value: &str) {
        if let Some(doc) = self.accessed_doc() {
            before_attribute_write(&doc, self.node_id, name, Some(value));
            doc.borrow_mut().set_attribute(self.node_id, name, value);
        }
    }

    /// Write an attribute the way markup means it — the entry point `rsx!`
    /// generates, for both a literal and a reactive binding.
    ///
    /// For an **HTML boolean attribute** ([`is_boolean_attribute`]) the value is
    /// a *shape*, not a string: a truthy value writes the bare presence form and
    /// a falsey one removes the attribute. Writing the string `"false"` there
    /// would leave the attribute *present*, which HTML reads as true — a
    /// reactive `disabled`/`checked`/`readonly` that could only ever turn on
    /// (issue #551). Every other attribute is written verbatim.
    ///
    /// [`Self::set_attribute`] stays the literal primitive: it writes exactly
    /// what it is given, and the fixtures that probe the `"false"` escape
    /// (`node_is_disabled`, `data-nofocus`) depend on that. That holds on **both**
    /// backends since issue #622 — the web backend used to presence-map `checked`
    /// and `selected` there, so one call meant two things. Reach for this one
    /// from anything that renders a *value* into an attribute; reach for
    /// `set_attribute` when you have already decided the markup, and for
    /// [`Self::remove_attribute`] when you mean off.
    pub fn write_attribute(&self, name: &str, value: &str) {
        if !is_boolean_attribute(name) {
            self.set_attribute(name, value);
            return;
        }
        if attr_is_truthy(value) {
            // The presence form, not the incoming string: `checked="true"` and
            // `checked=""` must be one state, or `[checked]`-style selectors and
            // a browser's attribute/property mirroring disagree with each other.
            self.set_attribute(name, "");
        } else if is_presence_reflected_attribute(name) || self.get_attribute(name).is_some() {
            // Guarded so the overwhelmingly common case — a static `false`, or an
            // effect re-firing while already off — costs no style invalidation.
            //
            // The guard asks "is the attribute already absent" as a proxy for
            // "is the control already off", and for `checked` / `selected` that
            // proxy is false on the web: a user toggle sets the browser's dirty
            // checkedness flag and moves the live property alone, so the
            // attribute reads absent while the box is checked, the write is
            // skipped, and the binding never recovers (issue #687). Those two
            // go to the backend unconditionally, which is the only layer that
            // can see the property — `WebDocument::remove_attribute` mirrors the
            // removal onto it. Desktop pays nothing for the extra call:
            // `RinchDocument::remove_attribute` returns early for an attribute
            // the node does not carry.
            self.remove_attribute(name);
        }
    }

    /// Remove an attribute from this element.
    pub fn remove_attribute(&self, name: &str) {
        if let Some(doc) = self.accessed_doc() {
            before_attribute_write(&doc, self.node_id, name, None);
            doc.borrow_mut().remove_attribute(self.node_id, name);
        }
    }

    /// Get an attribute value from this element.
    pub fn get_attribute(&self, name: &str) -> Option<String> {
        let doc = self.accessed_doc()?;
        doc.borrow().get_attribute(self.node_id, name)
    }

    /// Look at attribute `name` without copying it out: `read` gets what
    /// [`get_attribute`](Self::get_attribute) would answer, borrowed where
    /// the backend can lend it ([`DomContent::with_attribute`], #3389).
    /// `None` when the element does not carry it or the document is gone.
    ///
    /// The document stays borrowed while `read` runs, so `read` must not
    /// write to it.
    pub fn with_attribute<R>(&self, name: &str, read: impl FnOnce(Option<&str>) -> R) -> R {
        let Some(doc) = self.accessed_doc() else {
            return read(None);
        };
        let mut read = Some(read);
        let mut out = None;
        doc.borrow()
            .with_attribute(self.node_id, name, &mut |value| {
                if let Some(read) = read.take() {
                    out = Some(read(value));
                }
            });
        match (out, read) {
            (Some(out), _) => out,
            // A backend that never called back answered nothing.
            (None, Some(read)) => read(None),
            (None, None) => unreachable!("`read` ran without an answer"),
        }
    }

    /// Give this element a fresh backing element under the same handle
    /// ([`DomTree::renew_element`]): on the web, a new `<canvas>` for one
    /// whose context kind is spent (#1768). Whether the backend did.
    #[doc(hidden)]
    pub fn renew_element(&self) -> bool {
        self.accessed_doc()
            .is_some_and(|doc| doc.borrow_mut().renew_element(self.node_id))
    }

    /// This element's border-box size as laid out, before a CSS transform on
    /// it or an ancestor scales it ([`DomLayout::layout_size`]); compare
    /// [`Self::bounding_rect`], the painted box. `None` without a layout.
    pub fn layout_size(&self) -> Option<(f32, f32)> {
        self.accessed_doc()
            .and_then(|doc| doc.borrow().layout_size(self.node_id))
    }

    /// Every attribute of this element as (name, value) pairs, in no promised
    /// order ([`DomContent::attribute_list`]). Empty for a text node, a node
    /// that is gone, or a host that cannot list them.
    pub fn attributes(&self) -> Vec<(String, String)> {
        self.accessed_doc()
            .map(|doc| doc.borrow().attribute_list(self.node_id))
            .unwrap_or_default()
    }

    /// The text this form control holds **right now** (issue #238) — the live
    /// text the user sees and edits, which on the web is the element's `.value`
    /// property and not the `value` attribute
    /// [`get_attribute`](Self::get_attribute) reads.
    ///
    /// Use it, not `get_attribute("value")`, whenever the question is "what
    /// does the field say?": the two agree on desktop and part ways in a
    /// browser as soon as the user types. See [`DomContent::live_value`] for
    /// each backend's answer and what `None` means.
    pub fn live_value(&self) -> Option<String> {
        let doc = self.accessed_doc()?;
        doc.borrow().live_value(self.node_id)
    }
}
