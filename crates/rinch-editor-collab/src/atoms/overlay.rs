//! The [`ATOMS`] map read once per operation, and an atom's value with its
//! entries laid over it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use yrs::{Any, Map, Out, ReadTxn, TextRef};

use rinch_editor_core::{AttrValue, Attrs};

use super::ATOMS;
use super::scan::ScannedText;
use crate::attr_value::decode_attr_value;
use crate::error::Result;
use crate::projection::RESERVED_PREFIX;

#[cfg(doc)]
use super::{carry::find_atoms, scan::scan_text, write::write_atom_change};

/// Every entry of the [`ATOMS`] map, grouped by identity.
pub(crate) type Overlay = HashMap<String, Vec<(String, Any)>>;

thread_local! {
    /// While an [`overlay_scope`] is held: the [`ATOMS`] map read once for the whole
    /// scope (`Some(None)` until something first needs it). `None` outside a scope.
    static OVERLAY: RefCell<Option<Option<Arc<Overlay>>>> = const { RefCell::new(None) };
    /// How many [`ATOMS`] entries this thread has read ([`read_overlay`]).
    static OVERLAY_ENTRY_READS: Cell<u64> = const { Cell::new(0) };
    /// How many block texts this thread has scanned ([`scan_text`]), plus the blocks
    /// [`find_atoms`] visited.
    pub(super) static TEXT_SCANS: Cell<u64> = const { Cell::new(0) };
}

/// How many block texts this thread has scanned, and blocks [`find_atoms`] visited, so
/// far (`testing::text_scans`).
#[cfg_attr(not(feature = "test-util"), allow(dead_code))]
pub(crate) fn text_scans() -> u64 {
    TEXT_SCANS.with(Cell::get)
}

/// Both of this thread's counts, for [`set_counts`].
pub(crate) fn counts() -> (u64, u64) {
    (
        OVERLAY_ENTRY_READS.with(Cell::get),
        TEXT_SCANS.with(Cell::get),
    )
}

/// Put both of this thread's counts back to what [`counts`] gave.
pub(crate) fn set_counts((entries, scans): (u64, u64)) {
    OVERLAY_ENTRY_READS.with(|c| c.set(entries));
    TEXT_SCANS.with(|c| c.set(scans));
}

/// How many [`ATOMS`] entries this thread has read so far (`testing::overlay_entry_reads`).
#[cfg_attr(not(feature = "test-util"), allow(dead_code))]
pub(crate) fn overlay_entry_reads() -> u64 {
    OVERLAY_ENTRY_READS.with(Cell::get)
}

/// Every entry of the [`ATOMS`] map, grouped by identity. Empty when the map does not
/// exist or holds nothing. Reads the whole map: callers go through [`with_overlay`],
/// which reads it once per [`overlay_scope`].
fn read_overlay<T: ReadTxn>(txn: &T) -> Overlay {
    let mut out: Overlay = HashMap::new();
    let Some(map) = txn.get_map(ATOMS) else {
        return out;
    };
    let mut n = 0u64;
    for (key, value) in map.iter(txn) {
        n += 1;
        let (Some((identity, attr)), Out::Any(any)) = (key.split_once('/'), value) else {
            continue;
        };
        out.entry(identity.to_string())
            .or_default()
            .push((attr.to_string(), any));
    }
    OVERLAY_ENTRY_READS.with(|c| c.set(c.get() + n));
    out
}

/// A `CollabDoc`'s read of the [`ATOMS`] map, kept between operations and dropped
/// whenever the map changes (an observer on it, local and remote writes alike).
pub(crate) type OverlayCache = Arc<Mutex<Option<Arc<Overlay>>>>;

/// While the returned guard lives, the [`ATOMS`] map is read at most once on this
/// thread, and the per-attribute writes made meanwhile ([`write_atom_change`]) are laid
/// into that read. Held by the operations that read many blocks (`CollabDoc::to_doc`,
/// `CollabDoc::project_change`): without it every block holding an atom read the whole
/// map, which made a remote integrate quadratic in edited atoms (review of #1503, F4).
/// The scope starts from `cache` (the doc's read, when the map has not changed since)
/// and leaves its read there, so a keystroke reads no entry at all unless the map
/// changed. Nested scopes share the outermost one.
///
/// A scope must not outlive a change it did not see: one is held only for the length
/// of one call on one `CollabDoc`, during which nothing else writes to it.
pub(crate) fn overlay_scope(cache: &OverlayCache) -> OverlayScope {
    let outer = OVERLAY.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_some() {
            false
        } else {
            *c = Some(lock_cache(cache).clone());
            true
        }
    });
    OverlayScope {
        cache: outer.then(|| cache.clone()),
    }
}

fn lock_cache(cache: &OverlayCache) -> std::sync::MutexGuard<'_, Option<Arc<Overlay>>> {
    cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The guard [`overlay_scope`] returns.
pub(crate) struct OverlayScope {
    /// The doc's cache, for the outermost scope.
    cache: Option<OverlayCache>,
}

impl Drop for OverlayScope {
    fn drop(&mut self) {
        if let Some(cache) = &self.cache {
            let read = OVERLAY.with(|c| c.borrow_mut().take()).flatten();
            if read.is_some() {
                *lock_cache(cache) = read;
            }
        }
    }
}

/// Drop `cache`: the [`ATOMS`] map changed (called by its observer).
pub(crate) fn invalidate(cache: &OverlayCache) {
    *lock_cache(cache) = None;
}

/// Run `f` over the [`ATOMS`] map: the scope's read when an [`overlay_scope`] is held
/// (made now if this is the first need), a fresh read otherwise. `f` must not reach
/// [`with_overlay`] again.
pub(super) fn with_overlay<T: ReadTxn, R>(txn: &T, f: impl FnOnce(&Overlay) -> R) -> R {
    let scoped = OVERLAY.with(|c| c.borrow().is_some());
    if !scoped {
        return f(&read_overlay(txn));
    }
    let loaded = OVERLAY.with(|c| matches!(&*c.borrow(), Some(Some(_))));
    if !loaded {
        let read = Arc::new(read_overlay(txn));
        OVERLAY.with(|c| *c.borrow_mut() = Some(Some(read)));
    }
    let overlay = OVERLAY.with(|c| match &*c.borrow() {
        Some(Some(overlay)) => overlay.clone(),
        _ => unreachable!("loaded above"),
    });
    f(&overlay)
}

/// Lay one entry just written into the scope's read, if the scope has read the map.
pub(super) fn note_entry(identity: &str, attr: &str, value: &Any) {
    OVERLAY.with(|c| {
        if let Some(Some(overlay)) = &mut *c.borrow_mut() {
            let entries = Arc::make_mut(overlay)
                .entry(identity.to_string())
                .or_default();
            match entries.iter_mut().find(|(k, _)| k == attr) {
                Some(slot) => slot.1 = value.clone(),
                None => entries.push((attr.to_string(), value.clone())),
            }
        }
    });
}

/// An atom's value with the entries of its identity laid over it. An entry for a
/// reserved key is ignored (the type is never changed this way: a retype writes a
/// fresh identity); `Undefined` removes the attr.
pub(crate) fn merged(value: &Attrs, entries: Option<&Vec<(String, Any)>>) -> Result<Attrs> {
    let Some(entries) = entries.filter(|e| !e.is_empty()) else {
        return Ok(value.clone());
    };
    // One map for every entry (not `Attrs::with` per entry, which copies the
    // map each time: quadratic in the attribute count).
    let mut out: std::collections::BTreeMap<Box<str>, AttrValue> = value
        .iter()
        .map(|(k, v)| (Box::from(k), v.clone()))
        .collect();
    for (k, v) in entries {
        if k.starts_with(RESERVED_PREFIX) {
            continue;
        }
        match v {
            Any::Undefined => {
                out.remove(k.as_str());
            }
            other => {
                out.insert(k.as_str().into(), decode_attr_value(k, other)?);
            }
        }
    }
    Ok(Attrs::from_iter(out))
}

/// The merged value of every char of `scanned` carrying `@atom`, in order, each with
/// its char offset. Identities are looked up only when the [`ATOMS`] map holds an entry.
pub(crate) fn merged_atoms<T: ReadTxn>(
    txn: &T,
    text: &TextRef,
    scanned: &ScannedText,
) -> Result<Vec<(usize, Attrs)>> {
    if scanned.atoms.is_empty() {
        return Ok(Vec::new());
    }
    with_overlay(txn, |overlay| {
        let mut out = Vec::with_capacity(scanned.atoms.len());
        for a in &scanned.atoms {
            // A stray `@atom` over an ordinary char is no atom and has no identity.
            let value = if a.placeholder && !overlay.is_empty() {
                let entries = a.identity(txn, text).and_then(|id| overlay.get(&id));
                merged(&a.value, entries)?
            } else {
                a.value.clone()
            };
            out.push((a.index, value));
        }
        Ok(out)
    })
}
