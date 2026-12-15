//! Names a `move` closure does not capture, which the capture scan took for
//! variables and shadow-cloned (issue #3585). Every `fn` in the first two
//! sections failed to compile before the fix (E0425: the shadow named a
//! binding that is not in scope where it is made); the `#[test]`s run them.
//!
//! The third section compiled before and must keep compiling: what a
//! user's macro passes on is still std's format string, and a `use` of a
//! module hides no variable, so the outer value keeps its per-fire shadow.

#![allow(dead_code, non_upper_case_globals)]

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use crate::rsx_for_item_3127::chips;
use crate::rsx_for_item_3127_followups::{Card, paragraphs};
use crate::support::task_owner::mount;

use rinch::prelude::*;

/// A module named like a variable, which a `use` imports beside it.
mod label {}

// ============================================================
// 1. A block's own items are not variables
// ============================================================

/// The issue's shape, with the static declared in the closure's own block.
#[component]
fn a_block_static_in_reactive_text(count: Signal<u32>) -> NodeHandle {
    rsx! { div {
        p { {move || {
            static counter: AtomicU32 = AtomicU32::new(7);
            format!("{}+{}", counter.load(Relaxed), count.get())
        }} }
    } }
}

/// In a `for` view the static sits beside the item, which is still cloned.
#[component]
fn a_block_const_beside_the_item(cards: Vec<Card>) -> NodeHandle {
    rsx! { div { for card in cards.clone() {
        p { key: card.id, {move || {
            const sep: &str = "/";
            format!("{}{sep}{card:?}", card.id)
        }} }
    } } }
}

// ============================================================
// 2. A user's macro of a std macro's name is not read as std's
// ============================================================

/// A `macro_rules! format` written in the closure, whose arguments are words.
#[component]
fn a_local_macro_named_format(count: Signal<u32>) -> NodeHandle {
    rsx! { div {
        p { {move || {
            macro_rules! format {
                ($l:literal, $w:ident) => { ::std::format!("{}{}", $l, stringify!($w)) };
            }
            format!("w:", word) + &count.get().to_string()
        }} }
    } }
}

/// A module-level `macro_rules! format` the `rsx!` cannot see: its body is
/// not one std's `format!` accepts (no format string first).
mod user_format {
    use super::*;

    macro_rules! format {
        ($a:ident, $b:ident) => {
            concat!(stringify!($a), "-", stringify!($b)).to_string()
        };
    }

    #[component]
    pub(super) fn a_user_format_of_two_words(count: Signal<u32>) -> NodeHandle {
        rsx! { div {
            p { {move || format!(hello, world) + &count.get().to_string()} }
        } }
    }
}

// ============================================================
// 3. Compiled before: std's format string through a user's macro
// ============================================================

/// `$fmt:expr` reaches `format!` in an invisible group: still a literal.
macro_rules! labelled_component {
    ($name:ident, $fmt:expr) => {
        #[component]
        fn $name(label: String, count: Signal<u32>) -> NodeHandle {
            rsx! { div { p { {move || format!($fmt, label, count.get())} } } }
        }
    };
}

labelled_component!(a_format_string_through_an_expr_fragment, "{} {}");

#[component]
fn a_concat_format_string(label: String, count: Signal<u32>) -> NodeHandle {
    rsx! { div { p { {move || format!(concat!("{}", ": {}"), label, count.get())} } } }
}

/// The `use` imports the module, not a value: `label` is still the
/// parameter, which the effect's rebuilt closure takes on every fire.
#[component]
fn a_use_of_a_module_beside_a_variable(label: String, count: Signal<u32>) -> NodeHandle {
    rsx! { div {
        p { {label.clone()} }
        p { {move || {
            #[allow(unused_imports)]
            use self::label;
            format!("{}{}", label.clone(), count.get())
        }} }
    } }
}

#[test]
fn block_items_render() {
    let count = Signal::new(1);
    let mounted = mount(|scope| a_block_static_in_reactive_text(scope, count));
    assert_eq!(paragraphs(&mounted.root), ["7+1"]);
    count.set(2);
    assert_eq!(paragraphs(&mounted.root), ["7+2"]);

    let cards: Vec<Card> = chips()
        .into_iter()
        .map(|c| Card {
            id: c.id,
            name: c.name,
        })
        .collect();
    let mounted = mount(|scope| a_block_const_beside_the_item(scope, cards));
    assert_eq!(
        paragraphs(&mounted.root),
        [
            r#"1/Card { id: 1, name: "one" }"#,
            r#"2/Card { id: 2, name: "two" }"#
        ]
    );
}

#[test]
fn user_macros_render() {
    let count = Signal::new(3);
    let mounted = mount(|scope| a_local_macro_named_format(scope, count));
    assert_eq!(paragraphs(&mounted.root), ["w:word3"]);
    let mounted = mount(|scope| user_format::a_user_format_of_two_words(scope, count));
    assert_eq!(paragraphs(&mounted.root), ["hello-world3"]);
    count.set(4);
    assert_eq!(paragraphs(&mounted.root), ["hello-world4"]);
}

#[test]
fn std_format_strings_through_macros_follow_their_signal() {
    let count = Signal::new(5);
    let mounted = mount(|scope| a_format_string_through_an_expr_fragment(scope, "a".into(), count));
    assert_eq!(paragraphs(&mounted.root), ["a 5"]);
    let concat = mount(|scope| a_concat_format_string(scope, "b".into(), count));
    count.set(6);
    assert_eq!(paragraphs(&mounted.root), ["a 6"]);
    assert_eq!(paragraphs(&concat.root), ["b: 6"]);
    let module = mount(|scope| a_use_of_a_module_beside_a_variable(scope, "c".into(), count));
    assert_eq!(paragraphs(&module.root), ["c", "c6"]);
    count.set(7);
    assert_eq!(paragraphs(&module.root), ["c", "c7"]);
}
