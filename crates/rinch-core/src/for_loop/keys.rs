//! Making a list's keys unique before the reconcile sees them (issue #185).

use std::cell::RefCell;
use std::collections::HashMap;

use super::KeySource;
use crate::element::ForItem;

/// Separates a fabricated key from its occurrence ordinal.
///
/// U+0001 (START OF HEADING). Every derived `Debug` routes strings and chars
/// through `escape_debug`, which renders a literal U+0001 as the four-character
/// text `\u{1}`, so a fabricated key can only contain a raw one if a hand-written
/// `Debug` impl writes it.
///
/// **If it does collide** — a `Debug` impl that emits U+0001 such that a
/// synthesized key equals some other item's key — nothing breaks: the
/// disambiguated list is re-checked and any remaining duplicate falls back to
/// the explicit-key rule (first occurrence wins, repeat dropped, warning
/// logged). The invariant the reconcile rests on holds in every case; only the
/// "never drop an unkeyed row" nicety is lost, for a list whose `Debug` output
/// contains a control character.
pub(super) const FALLBACK_KEY_ORDINAL_SEP: char = '\u{1}';

/// True if any key in `items` repeats one earlier in the list.
///
/// This runs on every reconcile pass and the overwhelmingly common list is
/// duplicate-free, so it borrows the keys rather than cloning each one into an
/// owned set. Only a list that actually repeats a key pays for anything more.
fn has_duplicate_key(items: &[ForItem]) -> bool {
    let mut seen: std::collections::HashSet<&str> =
        std::collections::HashSet::with_capacity(items.len());
    items.iter().any(|item| !seen.insert(item.key.as_str()))
}

/// Make a fabricated key unique by appending its occurrence ordinal.
///
/// The first `rust` keys as `rust`, the second as `rust\u{1}2`, the third as
/// `rust\u{1}3`. Two properties matter and both come from keying off the
/// ordinal rather than the item's index:
///
/// - **Stable pass to pass.** The ordinal follows multiset order, so a list that
///   is re-evaluated unchanged produces byte-identical keys and the reconcile
///   emits no operations at all.
/// - **Identity still follows the value.** `[a, a, b] -> [b, a, a]` keys as
///   `[a, a2, b] -> [b, a, a2]`: the same key set, so `diff_keyed` emits moves
///   and every row keeps its DOM node and its state. An index-primary key would
///   make identity follow position and re-render every row on any reorder —
///   which is exactly the per-row state loss `key:` exists to prevent.
fn disambiguate_fallback_keys(mut items: Vec<ForItem>) -> Vec<ForItem> {
    let mut counts: HashMap<String, usize> = HashMap::with_capacity(items.len());
    for item in &mut items {
        let n = counts.entry(item.key.clone()).or_insert(0);
        *n += 1;
        if *n > 1 {
            item.key = format!("{}{}{}", item.key, FALLBACK_KEY_ORDINAL_SEP, n);
        }
    }
    items
}

/// Hand the reconcile a list whose keys are unique, whatever the caller passed.
///
/// One key, one item (issue #185). Rendering a repeat used to displace the first
/// occurrence's [`ItemState`](super::rows::ItemState) out of `items_state`; dropping the displaced state
/// disposed its [`RenderScope`](crate::dom::RenderScope) — handlers deregistered, signals freed — while
/// its DOM node stayed a sibling of the marker, because [`NodeHandle`](crate::dom::NodeHandle) has no
/// `Drop` and nothing else held the node. The result was a row that renders,
/// swallows clicks and never updates again, unreachable from every data
/// structure and so beyond the reach of any later `ListOp::Remove`.
///
/// The repair depends on [`KeySource`]: an explicit repeat is dropped (first
/// wins), a fabricated one is uniquified by ordinal. A fabricated key that is
/// *still* duplicated after uniquification — only reachable through a `Debug`
/// impl that emits [`FALLBACK_KEY_ORDINAL_SEP`] — falls through to the drop.
///
/// `warned` records which keys have already been reported, so a list with two
/// distinct collisions reports both. It is cleared by any duplicate-free pass,
/// which both bounds it to one pass's worth of keys and makes a collision that
/// comes back after going away newsworthy again. (A plain one-shot latch would
/// spend the entire budget on the first duplicate a list ever sees — a
/// placeholder row before data loads — and then silently drop rows forever.)
pub(super) fn prepare_keys(
    mut items: Vec<ForItem>,
    key_source: KeySource,
    warned: &RefCell<std::collections::HashSet<String>>,
) -> Vec<ForItem> {
    if !has_duplicate_key(&items) {
        warned.borrow_mut().clear();
        return items;
    }

    if key_source == KeySource::Fallback {
        items = disambiguate_fallback_keys(items);
        if !has_duplicate_key(&items) {
            warned.borrow_mut().clear();
            return items;
        }
    }

    let mut seen: std::collections::HashSet<String> =
        std::collections::HashSet::with_capacity(items.len());
    // Rejected items are dropped by `retain`, and dropping a `ForItem` drops the
    // user's data — user code. Run it untracked: a `Drop` impl that reads a
    // signal would otherwise subscribe the whole reconcile effect to that
    // signal, so an unrelated write to it would re-run the entire list diff. The
    // `Insert` arm wraps `view` in `untracked` for the same reason.
    crate::reactive::untracked(|| {
        items.retain(|item| {
            if seen.insert(item.key.clone()) {
                return true;
            }
            if warned.borrow_mut().insert(item.key.clone()) {
                tracing::warn!(
                    "duplicate `for` key {:?}: this item is not rendered. \
                     Give each item a unique `key:`.",
                    item.key
                );
            }
            false
        });
    });
    items
}
