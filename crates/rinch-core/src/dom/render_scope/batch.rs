//! [`UpdateBatch`] and [`DomUpdate`]: a queue of property writes.

use super::*;

/// A list of **property writes** — text, attributes, inline style — applied
/// to a document in push order.
///
/// It is a plain queue: [`apply`](Self::apply) is one loop of
/// [`DomDocument`] calls and saves no layout work a run of
/// [`NodeHandle`] calls would not.
///
/// It carries no structural change (issue #756). Appending, inserting,
/// removing and replacing nodes belong to [`NodeHandle`]'s
/// verbs (`append_child`, `insert_before`, `remove_child`, `replace_with`,
/// `remove`, `discard`), which are what tell a registered container
/// ([`on_child_inserted`](crate::dom::on_child_inserted),
/// [`on_child_removed`](crate::dom::on_child_removed)) that its children changed.
pub struct UpdateBatch {
    updates: Vec<DomUpdate>,
}

/// A single property write. See [`UpdateBatch`].
///
/// The `AppendChild`, `InsertBefore`, `RemoveChild` and `ReplaceNode`
/// variants were removed in #756: use the [`NodeHandle`]
/// verbs of the same names (`replace_with` for the last).
#[derive(Debug)]
pub enum DomUpdate {
    /// [`DomContent::set_text_content`](crate::dom::DomContent::set_text_content). On an **element** that replaces its
    /// children with one text node, as `NodeHandle::set_text` does — the one
    /// write here that can change a child list. `NodeHandle::set_text` tells a
    /// removal observer the children left; this route does not (issue #1440,
    /// see [`UpdateBatch::apply`]). Target a text node.
    SetText { node: NodeId, text: String },
    /// [`DomContent::set_attribute`](crate::dom::DomContent::set_attribute): the literal write.
    SetAttribute {
        node: NodeId,
        name: String,
        value: String,
    },
    /// [`DomContent::remove_attribute`](crate::dom::DomContent::remove_attribute).
    RemoveAttribute { node: NodeId, name: String },
    /// [`DomContent::set_style`](crate::dom::DomContent::set_style): one inline declaration, merged.
    SetStyle {
        node: NodeId,
        property: String,
        value: String,
    },
}

impl UpdateBatch {
    /// Create a new empty batch.
    pub fn new() -> Self {
        Self {
            updates: Vec::new(),
        }
    }

    /// Add an update to the batch.
    pub fn push(&mut self, update: DomUpdate) {
        self.updates.push(update);
    }

    /// Apply all updates to a document, in push order.
    ///
    /// Each arm is the [`DomDocument`] call of its name and nothing more, so
    /// two things a [`NodeHandle`] does are **not** done
    /// here:
    ///
    /// - **`SetAttribute` is the literal write**, not
    ///   `NodeHandle::write_attribute`: a boolean attribute given `"false"`
    ///   stays *present* (`disabled="false"` is disabled, issue #551). Push a
    ///   `RemoveAttribute` to turn one off.
    /// - **No pending effect is flushed first.** Inside an event handler a
    ///   `NodeHandle` call runs the effects queued so far before it touches
    ///   the document; this takes the document as the caller borrowed it.
    /// - **`SetText` over an element's children tells no removal observer**
    ///   ([`on_child_removed`](crate::dom::on_child_removed), issue #1440), where
    ///   `NodeHandle::set_text` does. It cannot: an observer edits the tree
    ///   through `NodeHandle`s, each of which borrows the document this
    ///   function is holding mutably for its caller. A container that counts
    ///   positions (`Stepper`) is therefore not re-derived; write over an
    ///   element's children with `NodeHandle::set_text`.
    pub fn apply(self, doc: &mut dyn DomDocument) {
        for update in self.updates {
            match update {
                DomUpdate::SetText { node, text } => {
                    doc.set_text_content(node, &text);
                }
                DomUpdate::SetAttribute { node, name, value } => {
                    doc.set_attribute(node, &name, &value);
                }
                DomUpdate::RemoveAttribute { node, name } => {
                    doc.remove_attribute(node, &name);
                }
                DomUpdate::SetStyle {
                    node,
                    property,
                    value,
                } => {
                    doc.set_style(node, &property, &value);
                }
            }
        }
    }

    /// Check if the batch is empty.
    pub fn is_empty(&self) -> bool {
        self.updates.is_empty()
    }

    /// Get the number of updates in the batch.
    pub fn len(&self) -> usize {
        self.updates.len()
    }
}

impl Default for UpdateBatch {
    fn default() -> Self {
        Self::new()
    }
}
