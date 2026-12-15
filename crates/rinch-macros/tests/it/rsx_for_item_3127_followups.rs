//! Follow-ups to #3127's `for` item clone. Every `fn` in the first two
//! sections failed to compile before its fix; the `#[test]`s run them.
//!
//! - #3574: a `move` closure that names a value whole **only inside a macro**
//!   (`format!("{:?}", chip)`) is rebuilt on every fire of its effect, and its
//!   per-fire shadow clone was missing because the capture scan did not read
//!   macro arguments: E0507.
//! - #3576: a `for` with no `key:` keyed its rows by `format!("{:?}", PAT)`,
//!   the loop's pattern in expression position, so a struct pattern (`Chip {
//!   id, .. }`), a `_` or a tuple with a `_` failed to compile (E0797/E0308).
//!
//! - #3577: a view whose sites overlap is generated twice, and each nested
//!   view's body was generated again by every enclosing second pass. The
//!   body is now kept; the nested views below check what the kept bodies do.
//!
//! The shapes that compiled before and must keep compiling are in the
//! "Compiled before" section and in `rsx_for_item_3127_corpus`.

#![allow(dead_code)]

use crate::rsx_for_item_3127::{Chip, attributes, chips};
use crate::support::task_owner::{click_handlers, mount};

use rinch::prelude::*;
use rinch_core::events::dispatch_event;

/// The text of every `<p>` under `node`, in tree order.
pub(crate) fn paragraphs(node: &NodeHandle) -> Vec<String> {
    let mut out = Vec::new();
    if node.tag_name().as_deref() == Some("p") {
        out.push(node.text_content().unwrap_or_default());
    }
    for child in node.children() {
        out.extend(paragraphs(&child));
    }
    out
}

/// `Chip` with `Debug`, which the whole-item formats below need.
#[derive(Clone, PartialEq, Debug)]
pub struct Card {
    pub id: u64,
    pub name: String,
}

fn cards() -> Vec<Card> {
    chips()
        .into_iter()
        .map(|Chip { id, name }| Card { id, name })
        .collect()
}

// ============================================================
// #3574: a value named whole only inside a macro
// ============================================================

/// The issue's repro.
#[component]
fn reactive_text_formats_the_item(cards: Vec<Card>) -> NodeHandle {
    rsx! { div { for card in cards.clone() {
        p { key: card.id, {move || format!("{:?}", card)} }
    } } }
}

/// The item named by a format string's inline argument.
#[component]
fn reactive_text_formats_the_item_inline(cards: Vec<Card>) -> NodeHandle {
    rsx! { div { for card in cards.clone() {
        p { key: card.id, {move || format!("{card:?}")} }
    } } }
}

/// A reactive attribute's effect rebuilds its closure on every fire too.
#[component]
fn reactive_attribute_formats_the_item(cards: Vec<Card>) -> NodeHandle {
    rsx! { div { for card in cards.clone() {
        span { key: card.id, title: move || format!("{}", Some(card).map_or(0, |c| c.id)), data-row: move || format!("{card:?}") }
    } } }
}

/// Not a `for` item: a non-`Copy` value of the component, named whole inside
/// a macro by reactive text.
#[component]
fn reactive_text_formats_an_outer_string(count: Signal<u32>) -> NodeHandle {
    let label = String::from("clicks");
    rsx! { div { p { {move || format!("{}: {}", label, count.get())} } } }
}

/// #3127's documented limit: the item named only inside a macro by a site in
/// a nested `if` is an outer capture of the branch closure.
#[component]
fn a_branch_handler_formats_the_item(
    cards: Vec<Card>,
    show: Signal<bool>,
    announce: Signal<String>,
) -> NodeHandle {
    rsx! { div { for card in cards.clone() {
        div { key: card.id,
            if show.get() {
                button { onclick: move || announce.set(format!("{:?}", card)), "x" }
            }
        }
    } } }
}

/// `assert!`'s condition and `vec!`'s elements are read like code.
#[component]
fn other_std_macros_name_the_item(cards: Vec<Card>) -> NodeHandle {
    rsx! { div { for card in cards.clone() {
        p { key: card.id, {move || { assert!(card.id > 0, "{card:?}"); vec![card].len().to_string() }} }
    } } }
}

// ============================================================
// #3576: a pattern that is not an expression, with no `key:`
// ============================================================

/// The issue's repro: `Chip` is not `Debug`; its keys are its `id`s.
#[component]
fn struct_pattern_without_a_key(rows: Vec<Chip>) -> NodeHandle {
    rsx! { div { for Chip { id, .. } in rows.clone() {
        p { {id.to_string()} }
    } } }
}

#[component]
fn wildcard_pattern_without_a_key() -> NodeHandle {
    rsx! { div { for _ in 0..3 { p { "row" } } } }
}

#[component]
fn tuple_with_a_wildcard_without_a_key() -> NodeHandle {
    let pairs = vec![(1u64, "a"), (2, "b")];
    rsx! { div { for (n, _) in pairs.clone() { p { {n.to_string()} } } } }
}

#[derive(Clone, PartialEq)]
pub struct Boxed(u64);

#[component]
fn tuple_struct_pattern_without_a_key() -> NodeHandle {
    rsx! { div { for Boxed(n) in vec![Boxed(4), Boxed(5)] { p { {n.to_string()} } } } }
}

// ============================================================
// #3577: nested views that each need a clone plan
// ============================================================

/// Three nested views, each with two sites naming one field of its item, the
/// innermost also naming the items around it.
#[component]
fn three_nested_views_with_overlapping_sites(announce: Signal<String>) -> NodeHandle {
    rsx! { div { for outer in chips() {
        div { key: outer.id, title: outer.name.clone(),
            button { onclick: move || announce.set(outer.name.clone()), "o" }
            for middle in chips() {
                div { key: middle.id, title: middle.name.clone(),
                    button { onclick: move || announce.set(middle.name.clone()), "m" }
                    for inner in chips() {
                        p { key: inner.id, title: inner.name.clone(),
                            onclick: move || announce.set([outer.name.clone(), middle.name.clone(), inner.name.clone()].join("/")),
                            "i"

                        }
                    }
                }
            }
        }
    } } }
}

// ============================================================
// Compiled before; must still compile and behave the same
// ============================================================

/// Neither `Clone` nor `Debug`.
pub struct Settings {
    pub step: u32,
    pub handle: std::sync::Mutex<()>,
}

/// A field of a value that is not `Clone`, named inside a macro: the closure
/// captures only the `Copy` field, and nothing may try to clone the value.
#[component]
fn a_copy_field_of_a_non_clone_value_in_a_macro(count: Signal<u32>) -> NodeHandle {
    let settings = Settings {
        step: 5,
        handle: std::sync::Mutex::new(()),
    };
    rsx! { div { p { {move || format!("{}", count.get() * settings.step)} } } }
}

/// A named format argument is not a variable, nor is the inline name it
/// defines; `matches!`'s pattern binds its own names.
#[component]
fn named_format_args_and_a_matches_pattern(count: Signal<u32>) -> NodeHandle {
    rsx! { div {
        p { {move || format!("{v}/{v:>w$}", v = count.get(), w = 3)} }
        p { {move || matches!(Some(count.get()), Some(n) if n > 1).to_string()} }
    } }
}

/// A user macro's arguments are not read: `field` is not a variable here.
macro_rules! field_of {
    ($value:expr, $field:ident) => {
        $value.$field
    };
}

#[component]
fn a_user_macro_naming_a_field(cards: Vec<Card>) -> NodeHandle {
    rsx! { div { for card in cards.clone() {
        p { key: card.id, {move || field_of!(card, id).to_string()} }
    } } }
}

/// Moved into a `for`'s collection closure at the root, where it is built
/// once: a name the iterator names only inside a macro is not cloned there,
/// so `Settings` need not be `Clone`.
#[component]
fn a_non_clone_value_inside_a_macro_in_a_for_source() -> NodeHandle {
    let settings = Settings {
        step: 2,
        handle: std::sync::Mutex::new(()),
    };
    fn step_of(settings: &Settings) -> u32 {
        settings.step
    }
    rsx! { div { for n in vec![step_of(&settings)] { p { {n.to_string()} } } } }
}

/// The same inside a branch, where the collection closure is rebuilt: the
/// `Copy`-today rule clones the name (E0507 before #3574).
#[component]
fn a_string_inside_a_macro_in_a_branch_for_source(show: Signal<bool>) -> NodeHandle {
    let label = String::from("abc");
    rsx! { div { if show.get() { for n in vec![label.len()] { p { {n.to_string()} } } } } }
}

/// The plain item with no `key:` is still keyed by its `Debug` text, a
/// reference pattern by the value behind it.
#[component]
fn plain_and_reference_patterns_without_a_key() -> NodeHandle {
    static NUMS: [u32; 2] = [7, 8];
    rsx! { div {
        for n in vec![1u32, 2] { p { {n.to_string()} } }
        for &n in NUMS.iter() { p { {n.to_string()} } }
        for (a, (b, c)) in vec![(1u8, (2u8, 3u8))] { p { {format!("{a}{b}{c}")} } }
    } }
}

#[test]
fn the_3574_repro_formats_each_row() {
    let mounted = mount(|scope| reactive_text_formats_the_item(scope, cards()));
    assert_eq!(
        paragraphs(&mounted.root),
        [
            r#"Card { id: 1, name: "one" }"#,
            r#"Card { id: 2, name: "two" }"#
        ]
    );
    let mounted = mount(|scope| reactive_text_formats_the_item_inline(scope, cards()));
    assert_eq!(
        paragraphs(&mounted.root)[1],
        r#"Card { id: 2, name: "two" }"#
    );
}

#[test]
fn a_reactive_attribute_formats_each_row() {
    let mounted = mount(|scope| reactive_attribute_formats_the_item(scope, cards()));
    assert_eq!(attributes(&mounted.root, "title"), ["1", "2"]);
    assert_eq!(
        attributes(&mounted.root, "data-row")[0],
        r#"Card { id: 1, name: "one" }"#
    );
}

#[test]
fn an_outer_string_formatted_by_reactive_text_follows_its_signal() {
    let count = Signal::new(1);
    let mounted = mount(|scope| reactive_text_formats_an_outer_string(scope, count));
    assert_eq!(paragraphs(&mounted.root), ["clicks: 1"]);
    count.set(2);
    assert_eq!(paragraphs(&mounted.root), ["clicks: 2"]);
}

#[test]
fn a_branch_handler_announces_its_own_row() {
    let show = Signal::new(true);
    let announce = Signal::new(String::new());
    let mounted = mount(|scope| a_branch_handler_formats_the_item(scope, cards(), show, announce));
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert_eq!(clicks.len(), 2);
    assert!(dispatch_event(clicks[1]));
    assert_eq!(announce.get(), r#"Card { id: 2, name: "two" }"#);
}

#[test]
fn other_std_macros_render() {
    let mounted = mount(|scope| other_std_macros_name_the_item(scope, cards()));
    assert_eq!(paragraphs(&mounted.root), ["1", "1"]);
}

#[test]
fn the_3576_repro_renders_each_row() {
    let mounted = mount(|scope| struct_pattern_without_a_key(scope, chips()));
    assert_eq!(paragraphs(&mounted.root), ["1", "2"]);
}

#[test]
fn patterns_that_are_not_expressions_render_every_row() {
    let mounted = mount(wildcard_pattern_without_a_key);
    assert_eq!(paragraphs(&mounted.root), ["row", "row", "row"]);
    let mounted = mount(tuple_with_a_wildcard_without_a_key);
    assert_eq!(paragraphs(&mounted.root), ["1", "2"]);
    let mounted = mount(tuple_struct_pattern_without_a_key);
    assert_eq!(paragraphs(&mounted.root), ["4", "5"]);
}

/// Two rows whose bindings are equal share a key; the fallback keeps both.
#[test]
fn rows_with_equal_bindings_are_all_kept() {
    let mut rows = chips();
    rows[1].id = 1;
    let mounted = mount(|scope| struct_pattern_without_a_key(scope, rows));
    assert_eq!(paragraphs(&mounted.root), ["1", "1"]);
}

#[test]
fn the_corpus_still_renders() {
    let count = Signal::new(2);
    let mounted = mount(|scope| a_copy_field_of_a_non_clone_value_in_a_macro(scope, count));
    assert_eq!(paragraphs(&mounted.root), ["10"]);
    count.set(3);
    assert_eq!(paragraphs(&mounted.root), ["15"]);

    let mounted = mount(|scope| named_format_args_and_a_matches_pattern(scope, count));
    assert_eq!(paragraphs(&mounted.root), ["3/  3", "true"]);

    let mounted = mount(|scope| a_user_macro_naming_a_field(scope, cards()));
    assert_eq!(paragraphs(&mounted.root), ["1", "2"]);

    let mounted = mount(a_non_clone_value_inside_a_macro_in_a_for_source);
    assert_eq!(paragraphs(&mounted.root), ["2"]);

    let mounted =
        mount(|scope| a_string_inside_a_macro_in_a_branch_for_source(scope, Signal::new(true)));
    assert_eq!(paragraphs(&mounted.root), ["3"]);

    let mounted = mount(plain_and_reference_patterns_without_a_key);
    assert_eq!(paragraphs(&mounted.root), ["1", "2", "7", "8", "123"]);
}

#[test]
fn nested_views_render_and_handle_their_own_rows() {
    let announce = Signal::new(String::new());
    let mounted = mount(|scope| three_nested_views_with_overlapping_sites(scope, announce));
    assert_eq!(paragraphs(&mounted.root).len(), 8);
    assert_eq!(attributes(&mounted.root, "title").len(), 2 + 4 + 8);
    // Handlers in tree order: outer, middle, its two inner rows, middle, ...
    let clicks = click_handlers(&mounted.root, &|_| true);
    assert_eq!(clicks.len(), 2 * (1 + 2 * (1 + 2)));
    assert!(dispatch_event(clicks[0]));
    assert_eq!(announce.get(), "one");
    assert!(dispatch_event(clicks[4]));
    assert_eq!(announce.get(), "two");
    assert!(dispatch_event(clicks[13]));
    assert_eq!(announce.get(), "two/two/two");
    assert!(dispatch_event(clicks[9]));
    assert_eq!(announce.get(), "two/one/one");
}
