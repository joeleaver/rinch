//! The specs registered on an editor, and the switches every view follows.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rinch_core::reactive::{Owner, current_owner, unowned, untracked_handler};

use super::NodeViewSpec;

#[cfg(doc)]
use super::Slot;

/// One registered spec, with the scope that registered it.
pub(crate) struct Entry {
    pub(crate) token: u64,
    pub(crate) spec: NodeViewSpec,
    owner: Option<Owner>,
}

impl Entry {
    fn is_live(&self) -> bool {
        self.owner.as_ref().is_none_or(Owner::is_alive)
    }

    /// Run app code of this spec: untracked, inside its registering owner, or not
    /// at all once that owner is gone.
    pub(super) fn invoke<R>(&self, call: impl FnOnce() -> R) -> Option<R> {
        match &self.owner {
            Some(owner) if !owner.is_alive() => None,
            Some(owner) => Some(untracked_handler(|| owner.run(call))),
            None => Some(untracked_handler(|| unowned(call))),
        }
    }
}

/// An editor's registered specs and the switches every view follows. Shared by
/// the handle and its view (`Rc`); never borrowed across app code.
#[derive(Default)]
pub(crate) struct Registry {
    entries: RefCell<Vec<Rc<Entry>>>,
    next: Cell<u64>,
    pub(crate) read_only: Cell<bool>,
    pub(crate) dark: Cell<bool>,
}

impl Registry {
    /// Add `spec`, owned by the ambient owner; its token.
    pub(crate) fn add(&self, spec: NodeViewSpec) -> u64 {
        let token = self.next.get();
        self.next.set(token + 1);
        self.entries.borrow_mut().push(Rc::new(Entry {
            token,
            spec,
            owner: current_owner(),
        }));
        token
    }

    /// Remove the spec registered with `token`; whether it was there.
    pub(crate) fn remove(&self, token: u64) -> bool {
        let mut entries = self.entries.borrow_mut();
        let before = entries.len();
        entries.retain(|e| e.token != token);
        entries.len() != before
    }

    /// Whether a live spec draws nodes of `type_name` (the view gives such a node
    /// a [`Slot`]).
    pub(crate) fn claims(&self, type_name: &str) -> bool {
        self.entries
            .borrow()
            .iter()
            .any(|e| e.spec.node_type == type_name && e.is_live())
    }

    /// Whether any spec is registered at all.
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.borrow().is_empty()
    }

    pub(super) fn for_type(&self, type_name: &str) -> Vec<Rc<Entry>> {
        self.entries
            .borrow()
            .iter()
            .filter(|e| e.spec.node_type == type_name)
            .cloned()
            .collect()
    }

    /// The live spec registered with `token`.
    pub(super) fn entry(&self, token: u64) -> Option<Rc<Entry>> {
        self.entries
            .borrow()
            .iter()
            .find(|e| e.token == token && e.is_live())
            .cloned()
    }
}
