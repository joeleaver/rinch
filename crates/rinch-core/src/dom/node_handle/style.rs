//! `NodeHandle`: Inline style and classes.

use crate::dom::*;

impl NodeHandle {
    /// Set a CSS style property.
    #[doc(hidden)]
    pub fn set_style(&self, property: &str, value: &str) {
        if let Some(doc) = self.accessed_doc() {
            doc.borrow_mut().set_style(self.node_id, property, value);
        }
    }

    /// Set multiple CSS style properties in a single operation.
    /// More efficient than calling `set_style` multiple times because it only
    /// parses the style string once.
    pub fn set_styles(&self, properties: &[(&str, &str)]) {
        if let Some(doc) = self.accessed_doc() {
            doc.borrow_mut().set_styles(self.node_id, properties);
        }
    }

    /// Take the inline declaration of `property` off this element, as CSSOM's
    /// `removeProperty` does: afterwards its inline style does not name it, so
    /// a stylesheet rule decides it (#2210). Only that exact (normalised) name
    /// goes: removing `margin-left` leaves a `margin` shorthand standing. A
    /// no-op, writing nothing, when the inline style does not declare it.
    ///
    /// Unlike `set_style(property, "")`, which leaves a literal empty
    /// declaration for the parser to throw away, the attribute is rewritten
    /// without it.
    pub fn remove_style(&self, property: &str) {
        let Some(style) = self.get_attribute("style") else {
            return;
        };
        let property = normalize_property_name(property);
        let mut decls = inline_style::split_declarations_keeping_duplicates(&style);
        let before = decls.len();
        decls.retain(|(k, _)| normalize_property_name(k) != property);
        if decls.len() == before {
            return;
        }
        if decls.is_empty() {
            self.remove_attribute("style");
        } else {
            self.set_attribute("style", &serialize_declarations(&decls));
        }
    }

    /// Paint this positioned box as a highlight of `owner`'s content: over its
    /// backgrounds, under its text ([`DomContent::set_highlight_owner`],
    /// #2666). `None` returns it to its own place in the stacking order.
    pub fn set_highlight_owner(&self, owner: Option<NodeId>) {
        if let Some(doc) = self.accessed_doc() {
            doc.borrow_mut().set_highlight_owner(self.node_id, owner);
        }
    }

    /// Name the text this highlight box covers, for a host that paints the
    /// highlight on the text itself ([`DomContent::set_highlight_text`],
    /// #2667). `None`: it covers no text. Whether the host paints it there.
    pub fn set_highlight_text(&self, text: Option<HighlightText<'_>>) -> bool {
        self.accessed_doc()
            .is_some_and(|doc| doc.borrow_mut().set_highlight_text(self.node_id, text))
    }

    /// Lay an author-written inline style string **over** this node's own,
    /// last-wins per property (issue #647).
    ///
    /// This is what a component-level `style:` prop means: "applied to the
    /// component's root", not "instead of whatever the root already has". A
    /// component publishes its props through inline declarations on that root
    /// — every overlay's `z_index` is a custom property written there — and
    /// `set_attribute("style", …)` would erase all of them, silently and with
    /// the prop still compiling.
    ///
    /// Stateless, so a caller that writes repeatedly to the **same** node wants
    /// [`StyleProp`] instead: it takes its own previous declarations off before
    /// laying the new ones on, which is what stops a reactive binding from
    /// accumulating properties it no longer declares.
    pub fn merge_style(&self, css: &str) {
        StyleProp::default().apply(self, css);
    }

    /// Set the class attribute.
    pub fn set_class(&self, class: &str) {
        self.set_attribute("class", class);
    }

    /// Add a class to the element's class list.
    ///
    /// **Idempotent**, as `DOMTokenList.add` is: a class already on the element
    /// is not added a second time, and the attribute is left untouched. That
    /// matters because a reactive effect that owns one modifier class (issue
    /// #717) re-runs whenever anything it read changes, not only when its own
    /// answer flips — `Signal::set` notifies on every write, equal value or not
    /// (`set_if_changed` is the other method) — so a non-idempotent `add_class`
    /// grew the attribute by one word per write and healed only when the class
    /// came off again.
    #[doc(hidden)]
    pub fn add_class(&self, class: &str) {
        if let Some(doc) = self.accessed_doc() {
            // Get current class attribute (borrow ends here)
            let current = doc.borrow().get_attribute(self.node_id, "class");
            let new_class = match current {
                Some(existing) if existing.split_whitespace().any(|c| c == class) => return,
                Some(existing) if !existing.is_empty() => format!("{} {}", existing, class),
                _ => class.to_string(),
            };
            // Now safe to borrow_mut
            doc.borrow_mut()
                .set_attribute(self.node_id, "class", &new_class);
        }
    }

    /// Remove a class from the element's class list.
    ///
    /// Symmetric with [`add_class`](Self::add_class): a class that is **not** on
    /// the element is not removed a second time, and the attribute is left
    /// untouched (issue #730). #717 made that the common path rather than a rare
    /// one — ten components' effects call this on every run whose answer is
    /// `false`, and an effect re-runs whenever anything it read changes, not only
    /// when its own answer flips.
    ///
    /// The early return also means an elided removal no longer *tidies* the
    /// attribute: this rebuilds the class list by splitting on whitespace and
    /// joining with single spaces, so padding and double spaces used to be
    /// normalised away by a removal that took nothing off, and now survive.
    /// Everything that *matches* a class splits on whitespace — Stylo's
    /// selector matching, `query_selector`, `rinch-components`' list walk, the
    /// menu bar's — so the spelling reaches neither styling nor hit testing.
    /// It does reach `html_serializer`, which writes every attribute through
    /// verbatim: a padded `class` now serialises padded.
    #[doc(hidden)]
    pub fn remove_class(&self, class: &str) {
        if let Some(doc) = self.accessed_doc() {
            // Get current class attribute (borrow ends here)
            let existing = doc.borrow().get_attribute(self.node_id, "class");
            if let Some(existing) = existing {
                if !existing.split_whitespace().any(|c| c == class) {
                    return;
                }
                let new_class: String = existing
                    .split_whitespace()
                    .filter(|c| *c != class)
                    .collect::<Vec<_>>()
                    .join(" ");
                // Now safe to borrow_mut
                doc.borrow_mut()
                    .set_attribute(self.node_id, "class", &new_class);
            }
        }
    }

    /// Toggle a class on the element.
    pub fn toggle_class(&self, class: &str) {
        if let Some(doc) = self.accessed_doc() {
            // Get current class attribute (borrow ends here)
            let has_class = doc
                .borrow()
                .get_attribute(self.node_id, "class")
                .map(|c| c.split_whitespace().any(|c| c == class))
                .unwrap_or(false);

            // Now safe to call methods that borrow
            if has_class {
                self.remove_class(class);
            } else {
                self.add_class(class);
            }
        }
    }
}
