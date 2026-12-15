//! Shapes of a `for` item that compiled before #3127's fix and must compile and
//! behave the same after it, and the shapes the fix's first two attempts broke.
//!
//! The fix reads a place of the item from a copy the view makes at its top
//! (`rinch_core::for_item_place`), at every site but the last that names it.
//! Its first attempt cloned the whole item at each such site, which borrowed a
//! partially moved item (E0382; `rsx_for_item_3126_3127`'s
//! `a_moved_field_*`). Its second cloned the place itself: that broke an item
//! read through a `&'static` reference, where each site had captured the
//! reference — a field that is not `Clone` (E0277,
//! [`a_reference_item_compares_a_field_that_is_not_clone`]), and worse, a
//! `Cell` field that a handler then wrote to its own clone of
//! ([`a_handler_writes_the_static_cell_not_a_clone`]). Both are pinned here, and
//! the places read through a reference inside an owned item.

#![allow(dead_code)]

use std::cell::Cell;

use crate::support::task_owner::{click_handlers, mount};

use rinch::prelude::*;
use rinch_core::events::dispatch_event;

// ============================================================
// Reference items (compiled before the fix)
// ============================================================

#[derive(Debug, PartialEq)]
pub struct Tag(u64);

/// Neither `Clone` nor `Copy`: reachable only through the item's reference.
#[derive(PartialEq)]
pub struct Counter {
    pub id: u64,
    pub hits: Cell<u32>,
    pub tag: Tag,
}

fn counters() -> Vec<&'static Counter> {
    vec![Box::leak(Box::new(Counter {
        id: 1,
        hits: Cell::new(0),
        tag: Tag(7),
    }))]
}

/// Two sites compare a field that is not `Clone`, through the item's
/// reference. Each captured `row`.
#[component]
fn a_reference_item_compares_a_field_that_is_not_clone(rows: Vec<&'static Counter>) -> NodeHandle {
    let seen = Signal::new(false);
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

/// The second review's case: an attribute reads the `Cell`, and the handler
/// writes it. Both reach the one `Cell` behind the reference.
#[component]
fn an_attribute_and_a_handler_share_a_static_cell(rows: Vec<&'static Counter>) -> NodeHandle {
    rsx! {
        div {
            for row in rows.clone() {
                button {
                    key: row.id,
                    data-start: row.hits.get().to_string(),
                    onclick: move || row.hits.set(row.hits.get() + 1),
                    "+"
                }
            }
        }
    }
}

/// Two handlers write the `Cell`: the first is the site that reads a copy.
#[component]
fn two_handlers_write_a_static_cell(rows: Vec<&'static Counter>) -> NodeHandle {
    rsx! {
        div {
            for row in rows.clone() {
                div {
                    key: row.id,
                    button { onclick: move || row.hits.set(row.hits.get() + 1), "+" }
                    button { onclick: move || row.hits.set(row.hits.get() + 10), "++" }
                }
            }
        }
    }
}

// ============================================================
// A reference inside an owned item (compiled before the fix)
// ============================================================

#[derive(Clone, PartialEq)]
pub struct Card {
    pub id: u64,
    pub counter: &'static Counter,
}

/// `card.counter.hits` and `card.counter.tag` are read through `card.counter`,
/// a `Copy` reference, which is what each site captured.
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
// Newly compiling
// ============================================================

#[derive(Clone, PartialEq)]
pub struct Chip {
    pub id: u64,
    pub name: String,
}

/// A `move` closure attribute and a handler name one `String` field. The
/// attribute's effect runs again on every change, so it reads its own copy
/// each run.
#[component]
fn a_closure_attribute_and_a_handler_name_one_field(
    chips: Vec<Chip>,
    announce: Signal<String>,
) -> NodeHandle {
    rsx! {
        div {
            for chip in chips.clone() {
                button {
                    key: chip.id,
                    title: move || chip.name.clone(),
                    onclick: move || announce.set(format!("Removed {}", chip.name)),
                    "x"
                }
            }
        }
    }
}

// ============================================================
// Runtime
// ============================================================

/// Every value of `attr` under `node`, in tree order.
fn attributes(node: &NodeHandle, attr: &str) -> Vec<String> {
    let mut out: Vec<String> = node.get_attribute(attr).into_iter().collect();
    for child in node.children() {
        out.extend(attributes(&child, attr));
    }
    out
}

/// The second attempt cloned `row.hits` for the handler, which then wrote its
/// own `Cell`: the item's `Cell` stayed at 0.
#[test]
fn a_handler_writes_the_static_cell_not_a_clone() {
    let rows = counters();
    let row = rows[0];
    let mounted = mount(|scope| an_attribute_and_a_handler_share_a_static_cell(scope, rows));
    assert_eq!(attributes(&mounted.root, "data-start"), ["0"]);
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert!(dispatch_event(clicks[0]));
    assert!(dispatch_event(clicks[0]));
    assert_eq!(row.hits.get(), 2, "the handler wrote the item's own `Cell`");
}

/// The handler that reads its place from a copy (the first) writes the item's
/// `Cell` through the reference just as the last one does.
#[test]
fn the_handler_reading_a_copy_writes_the_static_cell_too() {
    let rows = counters();
    let row = rows[0];
    let mounted = mount(|scope| two_handlers_write_a_static_cell(scope, rows));
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert_eq!(clicks.len(), 2);
    assert!(dispatch_event(clicks[0]));
    assert!(dispatch_event(clicks[1]));
    assert!(dispatch_event(clicks[0]));
    assert_eq!(row.hits.get(), 12);
}

#[test]
fn a_field_that_is_not_clone_is_compared_through_the_reference() {
    let mounted =
        mount(|scope| a_reference_item_compares_a_field_that_is_not_clone(scope, counters()));
    assert_eq!(attributes(&mounted.root, "data-seven"), ["true"]);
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

#[test]
fn a_closure_attribute_and_a_handler_each_read_the_row() {
    let announce = Signal::new(String::new());
    let chips = vec![
        Chip {
            id: 1,
            name: "one".into(),
        },
        Chip {
            id: 2,
            name: "two".into(),
        },
    ];
    let mounted =
        mount(|scope| a_closure_attribute_and_a_handler_name_one_field(scope, chips, announce));
    assert_eq!(attributes(&mounted.root, "title"), ["one", "two"]);
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert!(dispatch_event(clicks[1]));
    assert_eq!(announce.get(), "Removed two");
}
