//! **Node views**: an app's own live component drawn inside an editor document —
//! a sheet, a canvas, a counter — in place of a leaf node of the document (the
//! starter kit's `embed`).
//!
//! An app registers a [`NodeViewSpec`] on an [`EditorHandle`]
//! ([`EditorHandle::register_node_view`]). For every node of its
//! [`node_type`](NodeViewSpec::node_type) whose attributes the spec
//! [`matches`](NodeViewSpec::matches) (the first registered spec that matches
//! wins), the view renders the spec's component into the node's host element,
//! with a [`NodeViewCtx`] that follows the node's attributes, whether it is
//! selected, and the editor's read-only and dark-mode switches.
//!
//! # Lifetime and identity
//!
//! A view is mounted when its node's host is built and disposed when the node
//! leaves the document: its [`RenderScope`] belongs to the node's descriptor, and
//! every signal, effect and handler the component made goes with it. Typing
//! elsewhere never touches it. A view is **never handed a different node**: its
//! node keeps one identity for the whole mount, and only that node's attributes
//! change (a `SetNodeAttrStep` — a [`NodeViewCtx::set_attrs`], its undo and redo,
//! or a collaborator's change, which arrives the same way). Anything else that
//! puts a node where the view's node stood — a replace, a move, an undo of a
//! delete, a node that moved to another parent — is a different node, and the
//! view is remounted for it: app state keyed to one node never moves to another.
//!
//! # When the app's code runs
//!
//! `matches`, `render`, `on_caret_enter` and `on_key` run with no editor borrow
//! held, after the transaction that made the work has been stored and projected
//! (never inside the diff), and untracked: they may read the editor, dispatch to
//! it and write signals. `render` runs with the view's own scope as the owner.

use std::fmt;
use std::rc::{Rc, Weak};

use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::reactive::Memo;
use rinch_editor_core::{Attrs, Pos, Selection, SetNodeAttrStep};

use crate::handle::{EditorHandle, WeakHandle};
use crate::keys::EditorKey;

mod slots;
mod specs;

pub(crate) use slots::{HostCx, Kept, Slot, Work, dispose_all, offer_caret_enter, offer_key, run};
pub(crate) use specs::Registry;

/// The attribute the host element of a mounted node view carries (`""`), so a
/// platform can tell a press or a key inside an app's component from one on the
/// editor's own content.
pub const NODE_VIEW_ATTR: &str = "data-pm-node-view";

/// The side a keyboard caret arrived at a node view from — see
/// [`NodeViewSpec::on_caret_enter`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CaretFrom {
    /// From above: ArrowDown onto the node.
    Above,
    /// From below: ArrowUp onto the node.
    Below,
    /// From the left: ArrowRight onto the node.
    Left,
    /// From the right: ArrowLeft onto the node.
    Right,
}

/// A node view's key callback — see [`NodeViewSpec::on_key`].
pub type NodeViewKey = Rc<dyn Fn(&EditorKey<'_>) -> bool>;

/// What renders an app's component for a node: given the view's own scope and its
/// [`NodeViewCtx`], the root node it built.
pub type NodeViewRender = Rc<dyn Fn(&mut RenderScope, NodeViewCtx) -> NodeHandle>;

/// A node view: which nodes it draws, and how — see the `module` docs and
/// [`EditorHandle::register_node_view`].
#[derive(Clone)]
pub struct NodeViewSpec {
    /// The node type it draws (`"embed"`). Only a **leaf** node type (one with no
    /// content of its own) can have a view; for any other the spec is never used.
    pub node_type: String,
    /// Whether it draws a node with these attributes. Asked when the node's host is
    /// built and whenever its attributes change; a node it stops matching is
    /// unmounted (and mounted by the next spec that matches, if any).
    pub matches: Rc<dyn Fn(&Attrs) -> bool>,
    /// Build the component. Its root is placed inside the node's host element.
    pub render: NodeViewRender,
    /// Offered when a keyboard caret moves onto the node (an arrow key), after the
    /// node has been node-selected: `true` says the view took the keyboard (it
    /// focused something of its own), `false` leaves the node selected.
    pub on_caret_enter: Option<Rc<dyn Fn(CaretFrom) -> bool>>,
    /// Offered every key pressed while the keyboard is **inside** the view (an
    /// input in it holds focus), before that element sees it: `true` consumes it.
    /// An Escape it does not consume gives the keyboard back to the editor, with
    /// the caret right after the node ([`NodeViewCtx::return_focus`]).
    pub on_key: Option<NodeViewKey>,
}

impl NodeViewSpec {
    /// A view of every node of `node_type`, drawn by `render`.
    pub fn new(
        node_type: impl Into<String>,
        render: impl Fn(&mut RenderScope, NodeViewCtx) -> NodeHandle + 'static,
    ) -> NodeViewSpec {
        NodeViewSpec {
            node_type: node_type.into(),
            matches: Rc::new(|_| true),
            render: Rc::new(render),
            on_caret_enter: None,
            on_key: None,
        }
    }

    /// Draw only the nodes whose attributes `matches` accepts.
    pub fn matches(mut self, matches: impl Fn(&Attrs) -> bool + 'static) -> NodeViewSpec {
        self.matches = Rc::new(matches);
        self
    }

    /// See [`NodeViewSpec::on_caret_enter`].
    pub fn on_caret_enter(mut self, f: impl Fn(CaretFrom) -> bool + 'static) -> NodeViewSpec {
        self.on_caret_enter = Some(Rc::new(f));
        self
    }

    /// See [`NodeViewSpec::on_key`].
    pub fn on_key(mut self, f: impl Fn(&EditorKey<'_>) -> bool + 'static) -> NodeViewSpec {
        self.on_key = Some(Rc::new(f));
        self
    }
}

impl fmt::Debug for NodeViewSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeViewSpec")
            .field("node_type", &self.node_type)
            .field("on_caret_enter", &self.on_caret_enter.is_some())
            .field("on_key", &self.on_key.is_some())
            .finish_non_exhaustive()
    }
}

/// What a node view's component is given: its node's attributes and state, and
/// the verbs that change its node.
///
/// The memos follow the node for the whole mount; read them in reactive closures
/// (`{|| ctx.attrs.get().get_str("data-sheet")…}`). They belong to the view's
/// scope and are freed with it.
#[derive(Clone)]
pub struct NodeViewCtx {
    /// The node's attributes (its `data-*` keys, for an `embed`).
    pub attrs: Memo<Attrs>,
    /// Whether the node is node-selected (a click on its frame, an arrow onto it).
    pub selected: Memo<bool>,
    /// Whether the editor is [read-only](EditorHandle::set_read_only).
    pub read_only: Memo<bool>,
    /// Whether the editor is in [dark mode](EditorHandle::set_dark_mode).
    pub dark_mode: Memo<bool>,
    editor: WeakHandle,
    slot: Weak<Slot>,
}

impl fmt::Debug for NodeViewCtx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeViewCtx").finish_non_exhaustive()
    }
}

impl NodeViewCtx {
    fn live(&self) -> Option<(EditorHandle, Rc<Slot>)> {
        let slot = self.slot.upgrade()?;
        if slot.state.borrow().removed {
            return None;
        }
        Some((self.editor.upgrade()?, slot))
    }

    /// The model position just before the node, or `None` once it has left the
    /// document (or the editor is gone).
    pub fn pos(&self) -> Option<Pos> {
        let (editor, slot) = self.live()?;
        editor.node_view_pos(&slot).map(Pos)
    }

    /// Change the node's attributes: `f` is handed a copy to edit, and every key it
    /// changed is written with a `SetNodeAttrStep` — one transaction, one undo
    /// step, sent to collaborators key by key. The view stays mounted. `false`
    /// when nothing changed, the node is gone, or the editor refuses edits
    /// ([read-only](EditorHandle::set_read_only)).
    pub fn set_attrs(&self, f: impl FnOnce(&mut Attrs)) -> bool {
        let Some((editor, _)) = self.live() else {
            return false;
        };
        let Some(pos) = self.pos() else {
            return false;
        };
        let Some(node) = editor.doc().node_at(pos.0) else {
            return false;
        };
        let old = node.attrs().clone();
        let mut new = old.clone();
        f(&mut new);
        if new == old {
            return false;
        }
        editor.update(move |state| {
            let mut tr = state.tr();
            for (key, value) in new.iter() {
                if old.get(key) != Some(value) {
                    tr.step(Box::new(SetNodeAttrStep::new(pos.0, key, value.clone())))
                        .ok()?;
                }
            }
            for (key, _) in old.iter() {
                if new.get(key).is_none() {
                    tr.step(Box::new(SetNodeAttrStep {
                        pos: pos.0,
                        attr: key.to_string(),
                        value: None,
                    }))
                    .ok()?;
                }
            }
            Some(tr)
        })
    }

    /// Delete the node (one undo step). `false` when it is gone already or the
    /// editor refuses edits.
    pub fn delete(&self) -> bool {
        let Some((editor, _)) = self.live() else {
            return false;
        };
        let Some(pos) = self.pos() else {
            return false;
        };
        editor.update(|state| {
            let size = state.doc.node_at(pos.0)?.node_size();
            let mut tr = state.tr();
            tr.delete(pos.0, pos.0 + size).ok()?;
            Some(tr)
        })
    }

    /// Node-select the node and give the editor the keyboard.
    pub fn select(&self) {
        let Some((editor, _)) = self.live() else {
            return;
        };
        if let Some(pos) = self.pos()
            && let Some(sel) = Selection::node_at(&editor.doc(), pos)
        {
            editor.set_selection(sel);
        }
        editor.focus();
    }

    /// Give the keyboard back to the editor with the caret right after the node:
    /// the start of the next textblock, or — when nothing follows the node — the
    /// node itself, node-selected. What an unconsumed Escape in the view does.
    pub fn return_focus(&self) {
        let Some((editor, _)) = self.live() else {
            return;
        };
        if let Some(pos) = self.pos() {
            editor.return_focus_after(pos);
        }
    }

    /// The editor the node is in.
    pub fn editor(&self) -> Option<EditorHandle> {
        self.editor.upgrade()
    }
}

/// Keeps a [`register_node_view`](EditorHandle::register_node_view)
/// registration: dropping it unregisters the spec, and every view it drew is
/// unmounted (and remounted by the next spec that matches its node, if any).
///
/// A registration made while a component renders is also released when that
/// component unmounts. To keep it for exactly that long — or, made outside any
/// render, for the editor's life — call [`keep`](Self::keep).
#[must_use = "dropping the registration unregisters the node view at once; call `.keep()` to tie it to the rendering component (or the editor)"]
pub struct NodeViewRegistration {
    editor: WeakHandle,
    token: u64,
}

impl NodeViewRegistration {
    pub(crate) fn new(editor: WeakHandle, token: u64) -> NodeViewRegistration {
        NodeViewRegistration { editor, token }
    }

    /// Keep the registration until its registering component unmounts — or, when
    /// it was made outside any render, for as long as the editor lives.
    pub fn keep(self) {
        std::mem::forget(self);
    }
}

impl fmt::Debug for NodeViewRegistration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeViewRegistration")
            .field("token", &self.token)
            .finish()
    }
}

impl Drop for NodeViewRegistration {
    fn drop(&mut self) {
        if let Some(editor) = self.editor.upgrade() {
            editor.unregister_node_view(self.token);
        }
    }
}

// ─── The editor's side ────────────────────────────────────────────────────────

// The registered specs are in `specs`, the slots and the work that mounts their
// views in `slots`.
