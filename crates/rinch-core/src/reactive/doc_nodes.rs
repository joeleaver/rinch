//! The registry shape the node signals share (bounds, scroll size, direction): entries
//! by `(doc_key, node_id)`, ordered so one document's are a contiguous range,
//! and forgotten with their document ([`crate::forget_doc`], #3744).
//!
//! A refresh walks only its own document's range, so an entry no owner takes
//! away (one made with no owner, an app-lifetime signal) would otherwise stay
//! for the thread's life once its document stops refreshing: a closed window,
//! an unmounted web root. The registries are declared with
//! [`doc_keyed!`](crate::doc_keyed!), and the sweep that runs when a document
//! dies takes its entries out.

use std::any::Any;
use std::collections::BTreeMap;

use crate::doc_keyed::{ForgetDoc, Removed};

/// Entries `E` by `(doc_key, node_id)`. It derefs to its map.
pub(super) struct DocNodes<E> {
    map: BTreeMap<(u64, u64), Vec<E>>,
}

impl<E> DocNodes<E> {
    /// An empty registry, `const` for a thread-local initializer.
    pub(super) const fn new() -> Self {
        Self {
            map: BTreeMap::new(),
        }
    }
}

/// Every key of document `doc_key`.
pub(super) fn doc_range(doc_key: u64) -> std::ops::RangeInclusive<(u64, u64)> {
    (doc_key, 0)..=(doc_key, u64::MAX)
}

impl<E> std::ops::Deref for DocNodes<E> {
    type Target = BTreeMap<(u64, u64), Vec<E>>;
    fn deref(&self) -> &Self::Target {
        &self.map
    }
}

impl<E> std::ops::DerefMut for DocNodes<E> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.map
    }
}

impl<E: 'static> ForgetDoc for DocNodes<E> {
    fn take_doc(&mut self, doc: u64) -> Removed {
        let keys: Vec<(u64, u64)> = self.map.range(doc_range(doc)).map(|(&k, _)| k).collect();
        keys.into_iter()
            .filter_map(|k| self.map.remove(&k))
            .map(|entries| Box::new(entries) as Box<dyn Any>)
            .collect()
    }

    fn entries_for_doc(&self, doc: u64) -> usize {
        self.map.range(doc_range(doc)).map(|(_, es)| es.len()).sum()
    }
}
