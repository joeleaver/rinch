//! A `for` inside a reactive `if` or a `match` arm (issue #3126).
//!
//! The view (and the key) closure captured a value from outside the branch,
//! so it was emitted as the tail of a shadow-clone block. rustc type-checks a
//! block argument before the closure arguments that would tell it the item
//! type, so a field read like `entry.0` failed with E0282. The `fn`s below
//! failed to compile without the fix; the `#[test]` runs the first one.

#![allow(dead_code)]

use crate::support::task_owner::mount;

use rinch::prelude::*;

pub const STATUSES: &[(&str, &str)] = &[("a", "A"), ("b", "B")];

#[derive(Clone, PartialEq)]
pub struct Chip {
    pub id: u64,
    pub name: String,
}

fn chips() -> Vec<Chip> {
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

/// The issue's repro: `selected:` captures `status` from outside the branch,
/// so the view is shadow-wrapped, and reads `entry.0`.
#[component]
fn for_in_if_reads_an_item_field(status: Signal<String>, open: Signal<bool>) -> NodeHandle {
    rsx! {
        div {
            if open.get() {
                select {
                    for entry in STATUSES.iter().copied() {
                        option {
                            key: entry.0,
                            value: entry.0,
                            selected: {move || status.get() == entry.0},
                            {entry.1}
                        }
                    }
                }
            }
        }
    }
}

/// The key closure is shadow-wrapped too when its `key:` names something from
/// outside the branch, and it reads a field of the item just the same.
#[component]
fn for_in_if_key_captures_an_outer_string() -> NodeHandle {
    let open = Signal::new(true);
    let prefix = String::from("row-");
    rsx! {
        div {
            if open.get() {
                for entry in STATUSES.iter().copied() {
                    span { key: prefix.clone() + entry.0, {entry.1} }
                }
            }
        }
    }
}

/// A view in a `match` arm: the same shadow wrapping, from a different frame.
#[component]
fn for_in_match_arm_reads_an_item_field() -> NodeHandle {
    let mode = Signal::new(1u8);
    let picked = Signal::new(String::new());
    rsx! {
        div {
            match mode.get() {
                1 => {
                    for chip in chips() {
                        button {
                            key: chip.id,
                            onclick: move || picked.set(chip.name.clone()),
                            "pick"
                        }
                    }
                }
                _ => { span { "none" } }
            }
        }
    }
}

// ============================================================
// Runtime
// ============================================================

/// The text of every `option` under `node`, with whether it is selected.
fn options(node: &NodeHandle) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    if node.get_attribute("value").is_some() {
        out.push((
            node.text_content().unwrap_or_default(),
            node.get_attribute("selected").is_some(),
        ));
    }
    for child in node.children() {
        out.extend(options(&child));
    }
    out
}

#[test]
fn a_for_inside_a_reactive_if_renders_and_tracks_its_outer_signal() {
    let status = Signal::new(String::from("b"));
    let open = Signal::new(true);
    let mounted = mount(|scope| for_in_if_reads_an_item_field(scope, status, open));
    assert_eq!(
        options(&mounted.root),
        [("A".to_string(), false), ("B".to_string(), true)]
    );
    status.set("a".into());
    assert_eq!(
        options(&mounted.root),
        [("A".to_string(), true), ("B".to_string(), false)],
        "the view's `selected:` effect follows the signal it captured from outside"
    );
    open.set(false);
    assert!(options(&mounted.root).is_empty(), "the branch closed");
    open.set(true);
    assert_eq!(options(&mounted.root).len(), 2, "and rebuilt its rows");
}
