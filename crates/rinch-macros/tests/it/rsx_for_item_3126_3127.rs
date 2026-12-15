//! A `for` view's item, in two shapes that failed to compile.
//!
//! - **#3126:** a `for` inside a reactive `if` branch whose view reads a field
//!   of the item and captures a value from outside. The view closure was the
//!   tail of a shadow-clone block, so rustc type-checked it before the
//!   collection closure and the item's type was unknown at `entry.0` (E0282).
//! - **#3127:** one view in which two `move` sites (a non-literal attribute's
//!   effect and a `move` handler) both name the same field of the item. Each
//!   moved it (E0382).
//!
//! The `fn`s under each heading fail to compile without the fix, except the
//! "must not be cloned" guards, which compile before and after: they pin that
//! the fix clones nothing whose type is not `Clone` where the code compiled
//! before. `rsx_for_item_places_3127` has the reference-item guards. The
//! `#[test]`s run the fixed shapes and check what they render and what their
//! handlers do.

#![allow(dead_code)]

use crate::support::task_owner::{click_handlers, mount};

use rinch::prelude::*;
use rinch_core::events::dispatch_event;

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

// ============================================================
// #3126: a `for` inside a reactive `if`
// ============================================================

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
// #3127: two move sites of one view name the same item field
// ============================================================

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

/// The field named outside any macro, by two handlers.
#[component]
fn two_handlers_name_one_field() -> NodeHandle {
    let announce = Signal::new(String::new());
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

/// A reactive `if` in the view is a site of the view too: its branch closure
/// takes the whole item, and the handler beside it names a field of it.
#[component]
fn a_branch_and_a_handler_share_the_item() -> NodeHandle {
    let announce = Signal::new(String::new());
    let show = Signal::new(true);
    rsx! {
        div {
            for chip in chips() {
                div {
                    key: chip.id,
                    if show.get() {
                        span { {chip.name.clone()} }
                    }
                    button { onclick: move || announce.set(chip.name.clone()), "x" }
                }
            }
        }
    }
}

/// A destructured tuple item: each binding is cloneable because the item is.
/// The handler names `name` through a format string's inline argument.
#[component]
fn tuple_bindings_named_by_two_sites() -> NodeHandle {
    let announce = Signal::new(String::new());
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

/// A handler in an `if` inside the view names the item only inside a macro,
/// which the outer-capture rule cannot read: it moved `chip.name` out of the
/// branch closure (E0507).
#[component]
fn a_branch_handler_names_the_item_inside_a_macro() -> NodeHandle {
    let announce = Signal::new(String::new());
    let show = Signal::new(true);
    rsx! {
        div {
            for chip in chips() {
                div {
                    key: chip.id,
                    if show.get() {
                        button { onclick: move || announce.set(format!("Removed {}", chip.name)), "x" }
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------
// Must not be cloned (compile before and after the fix)
// ------------------------------------------------------------

/// Not `Clone`: any shadow clone of a binding of this type is an E0599.
#[derive(PartialEq)]
pub struct Inner {
    pub id: u64,
    pub label: String,
}

/// `Clone` by hand, without `Inner: Clone` — so a binding a struct pattern
/// takes out of it is not provably cloneable.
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

/// Two sites read the same `Copy` field of a struct-pattern binding: that
/// compiles today (each copies the `u64`), and `inner` must not be cloned.
#[component]
fn a_struct_pattern_binding_is_never_cloned() -> NodeHandle {
    let picked = Signal::new(0u64);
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

/// A `let` in the view that rebinds the item's name to a value that is not
/// `Clone` is no longer the item, so it is not cloned either.
#[component]
fn a_let_that_shadows_the_item_is_not_cloned() -> NodeHandle {
    let picked = Signal::new(0u64);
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

/// A view that moves one field out of the item before two sites name another
/// (the first review of #3127). Cloning the whole `chip` there would borrow a
/// partially moved value (E0382); `chip.id` is copied at the top of the view,
/// before the move.
#[component]
fn a_moved_field_leaves_the_contested_field_cloneable() -> NodeHandle {
    let picked = Signal::new(0u64);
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

/// The same partial move, with the field named by a handler inside a nested
/// `if` (inside a macro), which reads the place it names from a copy made at
/// the top of the view.
#[component]
fn a_moved_field_and_a_nested_handler() -> NodeHandle {
    let show = Signal::new(true);
    let announce = Signal::new(String::new());
    rsx! {
        div {
            for chip in chips() {
                let name = chip.name;
                div {
                    key: chip.id,
                    {name}
                    if show.get() {
                        button { onclick: move || announce.set(format!("{}", chip.id)), "x" }
                    }
                }
            }
        }
    }
}

/// A field of a field, named by two sites: the first reads a clone of it (it
/// is not `Copy`, so this did not compile before).
#[derive(Clone, PartialEq)]
pub struct Row {
    pub id: u64,
    pub label: Label,
}

#[derive(Clone, PartialEq)]
pub struct Label {
    pub text: String,
}

#[component]
fn a_nested_field_named_by_two_sites() -> NodeHandle {
    let announce = Signal::new(String::new());
    let rows = vec![Row {
        id: 1,
        label: Label { text: "a".into() },
    }];
    rsx! {
        div {
            for row in rows.clone() {
                button {
                    key: row.id,
                    title: row.label.text.clone(),
                    onclick: move || announce.set(row.label.text.clone()),
                    "x"
                }
            }
        }
    }
}

/// An item that is a `'static` reference, whose contested field is not
/// `Clone`: each `move` site captured the reference, so this compiled before
/// #3127's fix, and the copy must be of the reference, not of the field.
#[derive(Debug, PartialEq)]
pub struct Tag(u64);

#[derive(PartialEq)]
pub struct Tagged {
    pub id: u64,
    pub tag: Tag,
}

static TAGGED: [Tagged; 1] = [Tagged { id: 1, tag: Tag(7) }];

#[component]
fn a_reference_item_with_a_field_that_is_not_clone() -> NodeHandle {
    let announce = Signal::new(String::new());
    rsx! {
        div {
            for row in TAGGED.iter().collect::<Vec<&'static Tagged>>() {
                button {
                    key: row.id,
                    title: format!("{:?}", row.tag),
                    onclick: move || announce.set(format!("{:?}", row.tag)),
                    "x"
                }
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

/// Every value of `attr` under `node`, in tree order.
fn attributes(node: &NodeHandle, attr: &str) -> Vec<String> {
    let mut out: Vec<String> = node.get_attribute(attr).into_iter().collect();
    for child in node.children() {
        out.extend(attributes(&child, attr));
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

#[test]
fn two_sites_naming_one_item_field_each_get_the_row_value() {
    let items = Signal::new(chips());
    let announce = Signal::new(String::new());
    let mounted = mount(|scope| attribute_and_handler_name_one_field(scope, items, announce));
    assert_eq!(
        attributes(&mounted.root, "aria-label"),
        ["Remove one", "Remove two"]
    );
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert_eq!(clicks.len(), 2, "one handler per row");
    assert!(dispatch_event(clicks[1]));
    assert_eq!(announce.get(), "Removed two");
    assert!(dispatch_event(clicks[0]));
    assert_eq!(announce.get(), "Removed one");
}
