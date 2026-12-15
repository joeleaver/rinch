//! #3127: one `for` view in which two `move` sites name overlapping places of
//! the item. Each moved it (E0382). Every `fn` here failed to compile before
//! the fix; the `#[test]`s run them and check what each row renders and what
//! its handlers do.
//!
//! The shapes that compiled before and must keep compiling (including the
//! three that earlier attempts at #3127 broke) are in `rsx_for_item_3127_corpus`.

#![allow(dead_code)]

use crate::support::task_owner::{click_handlers, mount};

use crate::rsx_for_item_3127_corpus::{Inner, Wrap};
use rinch::prelude::*;
use rinch_core::events::dispatch_event;

#[derive(Clone, PartialEq)]
pub struct Chip {
    pub id: u64,
    pub name: String,
}

pub fn chips() -> Vec<Chip> {
    vec![
        Chip {
            id: 1,
            name: "one".into(),
        },
        Chip {
            id: 2,
            name: "two".into(),
        },
    ]
}

/// Every value of `attr` under `node`, in tree order.
pub fn attributes(node: &NodeHandle, attr: &str) -> Vec<String> {
    let mut out: Vec<String> = node.get_attribute(attr).into_iter().collect();
    for child in node.children() {
        out.extend(attributes(&child, attr));
    }
    out
}

/// The issue's repro.
#[component]
fn attribute_and_handler_name_one_field(
    items: Signal<Vec<Chip>>,
    announce: Signal<String>,
) -> NodeHandle {
    rsx! {
        div {
            for chip in items.get() {
                span { key: chip.id,
                    {chip.name.clone()}
                    button {
                        aria-label: format!("Remove {}", chip.name),
                        onclick: move || announce.set(format!("Removed {}", chip.name)),
                        "x"
                    }
                }
            }
        }
    }
}

/// Two handlers, the field named outside any macro.
#[component]
fn two_handlers_name_one_field(announce: Signal<String>) -> NodeHandle {
    rsx! {
        div {
            for chip in chips() {
                button {
                    key: chip.id,
                    onclick: move || announce.set(chip.name.clone()),
                    onmouseenter: move || announce.set(chip.name.clone()),
                    "x"
                }
            }
        }
    }
}

/// A `move` closure attribute: its effect clones the item on every fire, so
/// it takes the whole item.
#[component]
fn a_closure_attribute_and_a_handler(announce: Signal<String>) -> NodeHandle {
    rsx! {
        div {
            for chip in chips() {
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

/// A reactive `if` in the view is a site too: its branch closure takes the
/// item's field, and so does the handler beside it.
#[component]
fn a_branch_and_a_handler(announce: Signal<String>, show: Signal<bool>) -> NodeHandle {
    rsx! {
        div {
            for chip in chips() {
                div {
                    key: chip.id,
                    if show.get() {
                        span { class: "name", {chip.name.clone()} }
                    }
                    button { onclick: move || announce.set(chip.name.clone()), "x" }
                }
            }
        }
    }
}

/// An `if` whose condition and branch both name the item clones it at both
/// of its closures (the sibling rule). A handler before it that moved a field
/// left a partially moved item to clone; the `if` now reads a clone made at
/// the top of the view.
#[component]
fn a_handler_before_an_if_that_clones_the_item(announce: Signal<String>) -> NodeHandle {
    rsx! {
        div {
            for chip in chips() {
                div {
                    key: chip.id,
                    button { onclick: move || announce.set(chip.name.clone()), "x" }
                    if !chip.name.is_empty() {
                        span { class: "name", {chip.name.clone()} }
                    }
                }
            }
        }
    }
}

/// A destructured tuple item: each binding is tracked, because the tuple is
/// `Clone` only when each element is. The handler names `name` through a
/// format string's inline argument.
#[component]
fn tuple_bindings_named_by_two_sites(announce: Signal<String>) -> NodeHandle {
    let rows = vec![(1u64, String::from("one"))];
    rsx! {
        div {
            for (id, name) in rows.clone() {
                button {
                    key: id,
                    title: name.clone(),
                    onclick: move || announce.set(format!("Removed {name}")),
                    "x"
                }
            }
        }
    }
}

/// A struct pattern: its bindings are destructured from a clone of the whole
/// item at the second site.
#[component]
fn struct_bindings_named_by_two_sites(announce: Signal<String>) -> NodeHandle {
    rsx! {
        div {
            for Chip { id, name } in chips() {
                button {
                    key: id,
                    title: name.clone(),
                    onclick: move || announce.set(format!("Removed {name}")),
                    "x"
                }
            }
        }
    }
}

/// A struct pattern whose binding is not `Clone` (`Inner`), though the item
/// (`Wrap`) is: the item is what gets cloned.
#[component]
fn a_binding_that_is_not_clone(rows: Vec<Wrap>, announce: Signal<String>) -> NodeHandle {
    rsx! {
        div {
            for Wrap { inner } in rows.clone() {
                button {
                    key: inner.id,
                    title: inner.label.clone(),
                    onclick: move || announce.set(inner.label.clone()),
                    "x"
                }
            }
        }
    }
}

/// A static component's `move` handler prop is built in the view body too.
#[component]
fn a_component_handler_and_an_attribute(announce: Signal<String>) -> NodeHandle {
    rsx! {
        div {
            for chip in chips() {
                div {
                    key: chip.id,
                    data-name: chip.name.clone(),
                    Button { onclick: move || announce.set(chip.name.clone()), "x" }
                }
            }
        }
    }
}

/// An `Rc` item: `chip.id` goes through `Deref`, so each site took the whole
/// `Rc`.
#[component]
fn an_rc_item(items: Vec<std::rc::Rc<Chip>>, picked: Signal<u64>) -> NodeHandle {
    rsx! {
        div {
            for chip in items.clone() {
                button {
                    key: chip.id,
                    onclick: move || picked.set(chip.id),
                    onmouseenter: move || picked.set(chip.id + 100),
                    "x"
                }
            }
        }
    }
}

/// A field moved out first, and another named by an attribute and by a
/// handler inside a nested `if`, whose branch clones the whole item: that
/// clone borrowed a partially moved item. The branch now reads a clone made at
/// the top of the view, before the move.
#[component]
fn a_moved_field_and_a_nested_handler(picked: Signal<u64>, show: Signal<bool>) -> NodeHandle {
    rsx! {
        div {
            for chip in chips() {
                let name = chip.name;
                div {
                    key: chip.id,
                    data-id: chip.id.to_string(),
                    {name}
                    if show.get() {
                        button { onclick: move || picked.set(chip.id), "x" }
                    }
                }
            }
        }
    }
}

// ============================================================
// Runtime
// ============================================================

#[test]
fn the_repro_labels_each_row_and_announces_its_own_name() {
    let items = Signal::new(chips());
    let announce = Signal::new(String::new());
    let mounted = mount(|scope| attribute_and_handler_name_one_field(scope, items, announce));
    assert_eq!(
        attributes(&mounted.root, "aria-label"),
        ["Remove one", "Remove two"]
    );
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert_eq!(clicks.len(), 2);
    assert!(dispatch_event(clicks[1]));
    assert_eq!(announce.get(), "Removed two");
    assert!(dispatch_event(clicks[0]));
    assert_eq!(announce.get(), "Removed one");
}

#[test]
fn a_closure_attribute_and_a_handler_each_read_the_row() {
    let announce = Signal::new(String::new());
    let mounted = mount(|scope| a_closure_attribute_and_a_handler(scope, announce));
    assert_eq!(attributes(&mounted.root, "title"), ["one", "two"]);
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert!(dispatch_event(clicks[1]));
    assert_eq!(announce.get(), "Removed two");
}

#[test]
fn a_branch_beside_a_handler_follows_its_signal() {
    let announce = Signal::new(String::new());
    let show = Signal::new(false);
    let mounted = mount(|scope| a_branch_and_a_handler(scope, announce, show));
    assert!(attributes(&mounted.root, "class").is_empty());
    show.set(true);
    assert_eq!(attributes(&mounted.root, "class"), ["name", "name"]);
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert!(dispatch_event(clicks[0]));
    assert_eq!(announce.get(), "one");
}

#[test]
fn a_handler_that_moves_a_field_and_an_if_that_reads_it() {
    let announce = Signal::new(String::new());
    let mounted = mount(|scope| a_handler_before_an_if_that_clones_the_item(scope, announce));
    assert_eq!(attributes(&mounted.root, "class"), ["name", "name"]);
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert!(dispatch_event(clicks[1]));
    assert_eq!(announce.get(), "two");
}

#[test]
fn tuple_bindings_read_their_row() {
    let announce = Signal::new(String::new());
    let mounted = mount(|scope| tuple_bindings_named_by_two_sites(scope, announce));
    assert_eq!(attributes(&mounted.root, "title"), ["one"]);
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert!(dispatch_event(clicks[0]));
    assert_eq!(announce.get(), "Removed one");
}

#[test]
fn a_component_handler_reads_its_row() {
    let announce = Signal::new(String::new());
    let mounted = mount(|scope| a_component_handler_and_an_attribute(scope, announce));
    assert_eq!(attributes(&mounted.root, "data-name"), ["one", "two"]);
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert_eq!(clicks.len(), 2);
    assert!(dispatch_event(clicks[1]));
    assert_eq!(announce.get(), "two");
}

#[test]
fn struct_bindings_read_their_row() {
    let announce = Signal::new(String::new());
    let mounted = mount(|scope| struct_bindings_named_by_two_sites(scope, announce));
    assert_eq!(attributes(&mounted.root, "title"), ["one", "two"]);
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert!(dispatch_event(clicks[1]));
    assert_eq!(announce.get(), "Removed two");
}

#[test]
fn a_binding_that_is_not_clone_reads_its_row() {
    let announce = Signal::new(String::new());
    let rows = vec![Wrap {
        inner: Inner {
            id: 7,
            label: "seven".into(),
        },
    }];
    let mounted = mount(|scope| a_binding_that_is_not_clone(scope, rows, announce));
    assert_eq!(attributes(&mounted.root, "title"), ["seven"]);
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert!(dispatch_event(clicks[0]));
    assert_eq!(announce.get(), "seven");
}
