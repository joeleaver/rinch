//! #3303: a `#[component]` with a `Memo` prop compiles clean under
//! `clippy::redundant_closure`. The generated `Default` carries the field's
//! span, so clippy reads it as this crate's code; it used to default the prop
//! with `Memo::new(|| <T as DefaultProp>::default_prop())`, which the lint
//! flags with no way for the app to allow it (the `Default` impl is an item of
//! its own). CI's `cargo clippy --all-targets -- -D warnings` checks this file.

#![deny(clippy::redundant_closure)]
#![allow(dead_code)]

use rinch::prelude::*;

#[component]
pub fn Plot(ceiling: Memo<f64>, label: Memo<String>) -> NodeHandle {
    rsx! { div { {move || format!("{} {}", label.get(), ceiling.get())} } }
}

#[test]
fn a_memo_prop_defaults_to_its_type_default() {
    let plot = Plot::default();
    assert_eq!(plot.ceiling.get(), 0.0);
    assert_eq!(plot.label.get(), "");
}
