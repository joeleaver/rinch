//! The nodes a spec may draw, and the work that mounts, updates and disposes
//! their views.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use rinch_core::attempt::attempt;
use rinch_core::dom::{DomDocument, NodeHandle, RenderScope};
use rinch_core::reactive::{Memo, Signal, untracked_handler};
use rinch_editor_core::{Attrs, Node};

use super::specs::{Entry, Registry};
use super::{CaretFrom, NODE_VIEW_ATTR, NodeViewCtx};
use crate::handle::EditorHandle;
use crate::keys::EditorKey;

#[cfg(doc)]
use super::NodeViewSpec;

/// A node that a spec may draw: its host element, the model node it shows now,
/// and the mounted view, if any. Owned by the node's descriptor in the view.
pub(crate) struct Slot {
    /// The node's host element. An inline leaf's (an `image`'s) is swapped for an
    /// inline-block `<span>` while a view is mounted, and back when it unmounts
    /// ([`EditorHandle::swap_node_view_host`]): an `<img>` cannot hold children.
    host: RefCell<NodeHandle>,
    /// Whether the node is inline — its host is swapped while a view is mounted.
    inline: bool,
    /// Whether [`Self::host`] is the `<span>` a view is mounted in, not the
    /// node's own element.
    view_host: Cell<bool>,
    doc: Weak<RefCell<dyn DomDocument>>,
    pub(super) state: RefCell<SlotState>,
}

pub(super) struct SlotState {
    node: Node,
    pub(super) removed: bool,
    selected: bool,
    mount: Option<Mount>,
    /// `render` is running for this slot. A sync it causes (the component
    /// setting its own node's attributes, a default) must not mount the slot a
    /// second time under it: it is noted in `resync`, and the slot is matched
    /// again once the mount is stored (review of #1575, F7; review 2, N5).
    mounting: bool,
    resync: bool,
}

/// A mounted view: its scope, root, and the signals behind its context's memos
/// (with the values they were last given, so an unchanged value is not written).
struct Mount {
    token: u64,
    scope: RenderScope,
    content: NodeHandle,
    attrs: (Signal<Attrs>, Attrs),
    selected: (Signal<bool>, bool),
    read_only: (Signal<bool>, bool),
    dark: (Signal<bool>, bool),
}

impl Slot {
    pub(crate) fn new(
        host: NodeHandle,
        doc: Weak<RefCell<dyn DomDocument>>,
        node: Node,
    ) -> Rc<Slot> {
        let inline = node.is_inline();
        Rc::new(Slot {
            host: RefCell::new(host),
            inline,
            view_host: Cell::new(false),
            doc,
            state: RefCell::new(SlotState {
                node,
                removed: false,
                selected: false,
                mount: None,
                mounting: false,
                resync: false,
            }),
        })
    }

    /// The node's host element now.
    pub(crate) fn host(&self) -> NodeHandle {
        self.host.borrow().clone()
    }

    /// The host is now `host` (an inline leaf's swap).
    pub(crate) fn set_host(&self, host: NodeHandle, view_host: bool) {
        *self.host.borrow_mut() = host;
        self.view_host.set(view_host);
    }

    /// Whether the host is the `<span>` a view of an inline leaf is mounted in.
    pub(crate) fn has_view_host(&self) -> bool {
        self.view_host.get()
    }

    /// The model node now shown (an attribute change of the same node).
    pub(crate) fn set_node(&self, node: Node) {
        self.state.borrow_mut().node = node;
    }

    /// The node left the document; the view is disposed by the next run.
    pub(crate) fn mark_removed(&self) {
        self.state.borrow_mut().removed = true;
    }

    pub(crate) fn is_removed(&self) -> bool {
        self.state.borrow().removed
    }

    /// Whether the node is node-selected; `true` when this changed it.
    pub(crate) fn set_selected(&self, selected: bool) -> bool {
        let mut st = self.state.borrow_mut();
        let changed = st.selected != selected;
        st.selected = selected;
        changed
    }

    pub(crate) fn is_mounted(&self) -> bool {
        self.state.borrow().mount.is_some()
    }

    /// The registration token of the mounted view.
    fn mounted_token(&self) -> Option<u64> {
        self.state.borrow().mount.as_ref().map(|m| m.token)
    }
}

/// Work the view's diff queues for when no borrow is held — see [`run`].
/// A node a transaction only set attributes of ([`crate::handle::kept_nodes`]):
/// where it stands in the new document, and the node it was before. A node view's
/// descriptor holding `old` may be patched with the node at `pos` — the one way a
/// view's node changes without a remount.
pub(crate) struct Kept {
    pub(crate) pos: usize,
    pub(crate) old: Node,
    /// Where `old` stood in the transaction's first document: one `Rc` can stand in
    /// two places (an in-editor copy), and only this says which of them changed.
    pub(crate) old_pos: usize,
}

pub(crate) enum Work {
    /// Mount, re-match, update or (once removed) dispose this slot's view.
    Sync(Rc<Slot>),
    /// Discard a detached subtree that held views, after they are disposed.
    Discard(NodeHandle),
    /// Bring these views' read-only, dark-mode and selected memos up to date.
    Flags(Vec<Rc<Slot>>),
}

/// The editor's container and document key, for the host listener
/// ([`crate::registry::set_node_view_host_listener`]).
pub(crate) struct HostCx {
    pub(crate) doc_key: u64,
    pub(crate) container: u64,
}

/// Run queued node-view work for `editor`, with no editor borrow held: dispose
/// the views of removed nodes (their scopes first, so a cleanup still sees its own
/// nodes), discard the subtrees they were in, then mount, re-match or update the
/// rest, then the flags.
pub(crate) fn run(editor: &EditorHandle, work: Vec<Work>) {
    let registry = editor.node_view_registry();
    let host_cx = editor.node_view_host_cx();
    let mut syncs = Vec::new();
    let mut discards = Vec::new();
    let mut flags = Vec::new();
    for w in work {
        match w {
            Work::Sync(slot) if slot.is_removed() => unmount(&slot, false, host_cx.as_ref()),
            Work::Sync(slot) => syncs.push(slot),
            Work::Discard(node) => discards.push(node),
            Work::Flags(slots) => flags.extend(slots),
        }
    }
    for node in discards {
        node.discard();
    }
    for slot in syncs {
        sync(editor, &registry, &slot, host_cx.as_ref());
    }
    for slot in flags {
        refresh(&registry, &slot);
    }
}

/// Bring `slot`'s view in line with its node: mount the first matching spec,
/// remount when another spec matches now, unmount when none does, else update
/// the memos.
fn sync(editor: &EditorHandle, registry: &Registry, slot: &Rc<Slot>, host_cx: Option<&HostCx>) {
    if slot.is_removed() {
        unmount(slot, false, host_cx);
        return;
    }
    {
        let mut st = slot.state.borrow_mut();
        if st.mounting {
            st.resync = true;
            return;
        }
    }
    let node = slot.state.borrow().node.clone();
    let matched = registry
        .for_type(node.type_name())
        .into_iter()
        .find(|e| e.invoke(|| (e.spec.matches)(node.attrs())).unwrap_or(false));
    match (slot.mounted_token(), matched) {
        (Some(current), Some(entry)) if current == entry.token => refresh(registry, slot),
        (current, matched) => {
            if current.is_some() {
                unmount(slot, true, host_cx);
            }
            match matched {
                Some(entry) => mount(editor, registry, slot, &entry, host_cx),
                None => give_back_host(editor, slot),
            }
        }
    }
}

/// Mount `entry`'s view for `slot`.
fn mount(
    editor: &EditorHandle,
    registry: &Registry,
    slot: &Rc<Slot>,
    entry: &Rc<Entry>,
    host_cx: Option<&HostCx>,
) {
    let Some(doc) = slot.doc.upgrade() else {
        return;
    };
    let (node, selected) = {
        let st = slot.state.borrow();
        (st.node.clone(), st.selected)
    };
    let (read_only, dark) = (registry.read_only.get(), registry.dark.get());
    // An inline leaf's own element (an `<img>`) cannot hold the component: it is
    // swapped for an inline-block `<span>` first, and back if the mount fails.
    if slot.inline && !slot.has_view_host() && !editor.swap_node_view_host(slot, true) {
        return;
    }
    let mut scope = RenderScope::new(doc, slot.host().node_id());
    let (signals, ctx) = untracked_handler(|| {
        scope.build(|_| {
            let attrs = Signal::new(node.attrs().clone());
            let sel = Signal::new(selected);
            let ro = Signal::new(read_only);
            let dk = Signal::new(dark);
            let ctx = NodeViewCtx {
                attrs: Memo::new(move || attrs.get()),
                selected: Memo::new(move || sel.get()),
                read_only: Memo::new(move || ro.get()),
                dark_mode: Memo::new(move || dk.get()),
                editor: editor.weak(),
                slot: Rc::downgrade(slot),
            };
            ((attrs, sel, ro, dk), ctx)
        })
    });
    let render = entry.spec.render.clone();
    slot.state.borrow_mut().mounting = true;
    // `attempt`, so that a render that panics does not leave the slot "mounting",
    // which would keep every later mount out.
    let content = entry.invoke(|| scope.build(|s| attempt(|| render(s, ctx))));
    let resync = {
        let mut st = slot.state.borrow_mut();
        st.mounting = false;
        std::mem::take(&mut st.resync)
    };
    let content = match content {
        Some(Ok(content)) => content,
        failed => {
            scope.dispose();
            give_back_host(editor, slot);
            if let Some(Err(cut)) = failed {
                cut.resume();
            }
            return;
        }
    };
    // The render is app code: it may have removed its own node, or (re-entering
    // the editor) mounted this slot already.
    if slot.is_removed() || slot.is_mounted() {
        scope.dispose();
        content.discard();
        if !slot.is_mounted() {
            give_back_host(editor, slot);
        }
        return;
    }
    let host = slot.host();
    host.append_child(&content);
    host.set_attribute(NODE_VIEW_ATTR, "");
    let (attrs, sel, ro, dk) = signals;
    slot.state.borrow_mut().mount = Some(Mount {
        token: entry.token,
        scope,
        content,
        attrs: (attrs, node.attrs().clone()),
        selected: (sel, selected),
        read_only: (ro, read_only),
        dark: (dk, dark),
    });
    if let Some(cx) = host_cx {
        crate::registry::notify_node_view_host(cx.doc_key, cx.container, &slot.host(), true);
    }
    // What `render` itself changed (its node's attributes, say) is matched now,
    // as any other change of the node is: the same spec still matching is a
    // refresh of the memos (the token is equal, so no second render), another
    // spec or none remounts or unmounts. A render that keeps flipping which spec
    // matches would recurse here without end, so past `MAX_RESYNC_DEPTH` nested
    // re-matches the memos are refreshed instead (review 2 of #1575, N5).
    if resync {
        if RESYNC_DEPTH.with(|d| d.get()) < MAX_RESYNC_DEPTH {
            RESYNC_DEPTH.with(|d| d.set(d.get() + 1));
            let synced = attempt(|| sync(editor, registry, slot, host_cx));
            RESYNC_DEPTH.with(|d| d.set(d.get() - 1));
            if let Err(cut) = synced {
                cut.resume();
            }
        } else {
            refresh(registry, slot);
        }
    }
}

/// An inline leaf's `<span>` host back to its own element, unless the node left
/// the document (its host goes with it).
fn give_back_host(editor: &EditorHandle, slot: &Rc<Slot>) {
    if slot.has_view_host() && !slot.is_removed() {
        editor.swap_node_view_host(slot, false);
    }
}

/// How many re-matches a render's own change may cause inside one another.
const MAX_RESYNC_DEPTH: u32 = 8;

thread_local! {
    /// The re-matches [`mount`] is running inside one another.
    static RESYNC_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Dispose `slot`'s mounted view, if any: its scope first, then (unless the host
/// subtree goes as a whole) its root.
fn unmount(slot: &Rc<Slot>, discard_content: bool, host_cx: Option<&HostCx>) {
    let mount = slot.state.borrow_mut().mount.take();
    let Some(mount) = mount else {
        return;
    };
    mount.scope.dispose();
    let host = slot.host();
    if discard_content {
        mount.content.discard();
        host.remove_attribute(NODE_VIEW_ATTR);
    }
    if let Some(cx) = host_cx {
        crate::registry::notify_node_view_host(cx.doc_key, cx.container, &host, false);
    }
}

/// Dispose every view in `slots` for good — the editor's unmount: scopes first,
/// then each view's root (the editor's own nodes are its owner's to discard).
pub(crate) fn dispose_all(slots: Vec<Rc<Slot>>, host_cx: Option<&HostCx>) {
    for slot in slots {
        slot.mark_removed();
        unmount(&slot, true, host_cx);
    }
}

/// Write the memos' signals that changed.
fn refresh(registry: &Registry, slot: &Rc<Slot>) {
    let (writes, attrs) = {
        let mut st = slot.state.borrow_mut();
        let node_attrs = st.node.attrs().clone();
        let selected = st.selected;
        let Some(m) = st.mount.as_mut() else {
            return;
        };
        let mut writes: Vec<(Signal<bool>, bool)> = Vec::new();
        for (cell, want) in [
            (&mut m.selected, selected),
            (&mut m.read_only, registry.read_only.get()),
            (&mut m.dark, registry.dark.get()),
        ] {
            if cell.1 != want {
                cell.1 = want;
                writes.push((cell.0, want));
            }
        }
        let attrs = (m.attrs.1 != node_attrs).then(|| {
            m.attrs.1 = node_attrs.clone();
            (m.attrs.0, node_attrs)
        });
        (writes, attrs)
    };
    // No borrow held: a write runs effects.
    if let Some((signal, value)) = attrs {
        signal.set(value);
    }
    for (signal, value) in writes {
        signal.set(value);
    }
}

/// Offer `key` to the view mounted on `slot`; see [`NodeViewSpec::on_key`].
pub(crate) fn offer_key(registry: &Registry, slot: &Rc<Slot>, key: &EditorKey<'_>) -> Option<bool> {
    let entry = registry.entry(slot.mounted_token()?)?;
    let on_key = entry.spec.on_key.clone()?;
    entry.invoke(|| on_key(key))
}

/// Offer a caret arriving from `from` to the view mounted on `slot`.
pub(crate) fn offer_caret_enter(registry: &Registry, slot: &Rc<Slot>, from: CaretFrom) -> bool {
    let Some(entry) = slot.mounted_token().and_then(|t| registry.entry(t)) else {
        return false;
    };
    let Some(f) = entry.spec.on_caret_enter.clone() else {
        return false;
    };
    entry.invoke(|| f(from)).unwrap_or(false)
}
