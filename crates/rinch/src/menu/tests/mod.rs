//! The menu registry's tests, by topic.

use super::*;
use rinch_core::reactive::{Scope, Signal};
use std::cell::Cell;
#[cfg(feature = "windowing")]
use std::collections::BTreeSet;

/// Every registry here is `thread_local!` and `cargo test` gives each test
/// its own thread, so the tests are isolated without a mutex — but ids must
/// still be distinct per test, because a test that leaves state behind would
/// otherwise be indistinguishable from the leak being pinned.
///
/// The callbacks never construct a `muda::MenuItem`: muda is GTK-backed on
/// Linux and a headless runner has no `gtk_init`. Synthetic id strings
/// exercise the registry directly, which is where the defect lives.
fn probe() -> (Rc<Cell<u32>>, Rc<dyn Fn()>) {
    let fired = Rc::new(Cell::new(0u32));
    let seen = fired.clone();
    (fired, Rc::new(move || seen.set(seen.get() + 1)))
}

/// A `key_without_modifiers` that types no Latin letter at all — the
/// `match_shortcut` tests below that predate #1170 pass this, which makes
/// `chord_key_matches` fall back to the physical key exactly as it always
/// matched, so none of them has to know what a US layout types for the
/// key under test.
#[cfg(feature = "windowing")]
fn no_latin_letter() -> winit::keyboard::Key {
    winit::keyboard::Key::Unidentified(winit::keyboard::NativeKey::Unidentified)
}

/// Register under the ambient owner, the way a caller that both creates and
/// registers a callback in one place would. The builders instead carry the
/// item's own owner, which is what
/// [`the_owner_is_the_scope_that_created_the_callback_not_the_one_that_built_the_menu`]
/// pins.
fn register_callback(menu_id: &str, cb: Rc<dyn Fn()>) {
    register_callback_owned(menu_id, cb, current_owner(), CallbackFrame::current());
}

mod callbacks;
mod dom_bar;
mod key_tables;
mod layout_matching;

mod key_table_refactor_differential;
#[cfg(feature = "windowing")]
mod modifier_spelling_tests;
/// Issue #1520: checkbox and radio items. The signal is the state, both ways:
/// activating an item writes it, and a write from the app is what every
/// backend's mark follows.
mod toggle_tests;
