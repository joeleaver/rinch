//! `for` views that compiled before #3127's fix and must compile, and behave,
//! the same after it. Each earlier attempt at #3127 (PR #3547) broke one of
//! these:
//!
//! 1. Cloning the whole item **at the site** broke a view that moves a field
//!    out first (`let name = chip.name;`) and names another at two sites: the
//!    clone borrowed a partially moved value (E0382).
//! 2. Cloning the contested **field** broke reference items
//!    (`T = &'static Counter`): a `Cell` field became a separate copy that the
//!    handler wrote, and a field that is not `Clone` became a `&Tag`
//!    (`row.tag == Tag(7)` stopped compiling).
//! 3. Copying the field into a **local at the top of the view** tied a borrow
//!    through a `&'static` item to that local (`row.name.as_str()` as
//!    `&'static str`).
//!
//! The fix clones the whole binding at the top of the view, before any of its
//! statements, so none of these can recur; they are pinned here with the
//! untracked bindings (struct pattern, a rebinding `let`).

#![allow(dead_code)]

use std::cell::Cell;

use crate::rsx_for_item_3127::{attributes, chips};
use crate::support::task_owner::{click_handlers, mount};

use rinch::prelude::*;
use rinch_core::events::dispatch_event;

// ============================================================
// 1. A field moved out before two sites name another
// ============================================================

#[component]
fn a_moved_field_then_a_copy_field_at_two_sites(picked: Signal<u64>) -> NodeHandle {
    rsx! {
        div {
            for chip in chips() {
                let name = chip.name;
                button {
                    key: chip.id,
                    data-id: chip.id.to_string(),
                    onclick: move || picked.set(chip.id),
                    {name}
                }
            }
        }
    }
}

// ============================================================
// 2. and 3. Reference items
// ============================================================

#[derive(Debug, PartialEq)]
pub struct Tag(u64);

/// Neither `Clone` nor `Copy`: reachable only through the item's reference.
#[derive(PartialEq)]
pub struct Counter {
    pub id: u64,
    pub name: String,
    pub hits: Cell<u32>,
    pub tag: Tag,
}

fn counters() -> Vec<&'static Counter> {
    vec![Box::leak(Box::new(Counter {
        id: 1,
        name: "one".into(),
        hits: Cell::new(0),
        tag: Tag(7),
    }))]
}

/// Two sites compare a field that is not `Clone`, through the reference.
#[component]
fn a_reference_item_compares_a_field_that_is_not_clone(
    rows: Vec<&'static Counter>,
    seen: Signal<bool>,
) -> NodeHandle {
    rsx! {
        div {
            for row in rows.clone() {
                button {
                    key: row.id,
                    data-seven: (row.tag == Tag(7)).to_string(),
                    onclick: move || seen.set(row.tag == Tag(7)),
                    "x"
                }
            }
        }
    }
}

/// An attribute reads the `Cell`, and two handlers write it: all reach the
/// one `Cell` behind the reference.
#[component]
fn sites_share_a_static_cell(rows: Vec<&'static Counter>) -> NodeHandle {
    rsx! {
        div {
            for row in rows.clone() {
                div {
                    key: row.id,
                    data-start: row.hits.get().to_string(),
                    button { onclick: move || row.hits.set(row.hits.get() + 1), "+" }
                    button { onclick: move || row.hits.set(row.hits.get() + 10), "++" }
                }
            }
        }
    }
}

/// A borrow through the reference stays `'static` at every site.
#[component]
fn a_static_borrow_through_a_reference_item(
    rows: Vec<&'static Counter>,
    picked: Signal<&'static str>,
) -> NodeHandle {
    rsx! {
        div {
            for row in rows.clone() {
                button {
                    key: row.id,
                    title: move || row.name.as_str(),
                    onclick: move || picked.set(row.name.as_str()),
                    onmouseenter: move || picked.set(row.name.as_str()),
                    "x"
                }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Card {
    pub id: u64,
    pub counter: &'static Counter,
}

/// Places read through a reference field of an owned item: each site captured
/// `card.counter`, a `Copy` reference.
#[component]
fn places_behind_a_reference_field(cards: Vec<Card>) -> NodeHandle {
    rsx! {
        div {
            for card in cards.clone() {
                div {
                    key: card.id,
                    data-seven: (card.counter.tag == Tag(7)).to_string(),
                    button { onclick: move || card.counter.hits.set(card.counter.hits.get() + 1), "+" }
                    button { onclick: move || card.counter.hits.set(card.counter.hits.get() + 10), "++" }
                }
            }
        }
    }
}

// ============================================================
// Untracked bindings
// ============================================================

/// Not `Clone`.
#[derive(PartialEq)]
pub struct Inner {
    pub id: u64,
    pub label: String,
}

/// `Clone` by hand, without `Inner: Clone`: a binding a struct pattern takes
/// out of it is not provably cloneable.
#[derive(PartialEq)]
pub struct Wrap {
    pub inner: Inner,
}

impl Clone for Wrap {
    fn clone(&self) -> Self {
        Wrap {
            inner: Inner {
                id: self.inner.id,
                label: self.inner.label.clone(),
            },
        }
    }
}

/// Two sites read the same `Copy` field of a struct-pattern binding.
#[component]
fn a_struct_pattern_binding(picked: Signal<u64>) -> NodeHandle {
    let rows = vec![Wrap {
        inner: Inner {
            id: 1,
            label: "one".into(),
        },
    }];
    rsx! {
        div {
            for Wrap { inner } in rows.clone() {
                button {
                    key: inner.id,
                    data-id: inner.id.to_string(),
                    onclick: move || picked.set(inner.id),
                    {inner.label.clone()}
                }
            }
        }
    }
}

/// A `let` rebinding the item's name to a value that is not `Clone`.
#[component]
fn a_let_that_shadows_the_item(picked: Signal<u64>) -> NodeHandle {
    rsx! {
        div {
            for chip in chips() {
                let chip = Inner { id: chip.id, label: chip.name.clone() };
                button {
                    key: chip.id,
                    data-id: chip.id.to_string(),
                    onclick: move || picked.set(chip.id),
                    {chip.label.clone()}
                }
            }
        }
    }
}

/// Disjoint fields at two sites: compiled before, and nothing is cloned.
#[component]
fn disjoint_fields(announce: Signal<String>) -> NodeHandle {
    rsx! {
        div {
            for chip in chips() {
                button {
                    key: chip.id,
                    data-id: chip.id.to_string(),
                    onclick: move || announce.set(chip.name.clone()),
                    "x"
                }
            }
        }
    }
}

// ============================================================
// Runtime
// ============================================================

#[test]
fn a_moved_field_view_still_renders_and_picks() {
    let picked = Signal::new(0);
    let mounted = mount(|scope| a_moved_field_then_a_copy_field_at_two_sites(scope, picked));
    assert_eq!(attributes(&mounted.root, "data-id"), ["1", "2"]);
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert!(dispatch_event(clicks[1]));
    assert_eq!(picked.get(), 2);
}

#[test]
fn the_static_cell_is_the_one_every_site_writes() {
    let rows = counters();
    let row = rows[0];
    let mounted = mount(|scope| sites_share_a_static_cell(scope, rows));
    assert_eq!(attributes(&mounted.root, "data-start"), ["0"]);
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert_eq!(clicks.len(), 2);
    assert!(dispatch_event(clicks[0]));
    assert!(dispatch_event(clicks[1]));
    assert!(dispatch_event(clicks[0]));
    assert_eq!(row.hits.get(), 12);
}

#[test]
fn a_field_that_is_not_clone_is_compared_through_the_reference() {
    let seen = Signal::new(false);
    let mounted =
        mount(|scope| a_reference_item_compares_a_field_that_is_not_clone(scope, counters(), seen));
    assert_eq!(attributes(&mounted.root, "data-seven"), ["true"]);
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert!(dispatch_event(clicks[0]));
    assert!(seen.get());
}

#[test]
fn a_static_borrow_reaches_the_signal() {
    let picked = Signal::new("");
    let mounted =
        mount(|scope| a_static_borrow_through_a_reference_item(scope, counters(), picked));
    assert_eq!(attributes(&mounted.root, "title"), ["one"]);
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert!(dispatch_event(clicks[0]));
    assert_eq!(picked.get(), "one");
}

#[test]
fn a_place_behind_a_reference_field_is_read_through_it() {
    let counter = counters()[0];
    let cards = vec![Card { id: 1, counter }];
    let mounted = mount(|scope| places_behind_a_reference_field(scope, cards));
    assert_eq!(attributes(&mounted.root, "data-seven"), ["true"]);
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert!(dispatch_event(clicks[0]));
    assert!(dispatch_event(clicks[1]));
    assert_eq!(counter.hits.get(), 11);
}
