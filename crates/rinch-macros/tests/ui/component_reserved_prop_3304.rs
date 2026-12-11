//! A `#[component]` prop named like a style shorthand, `style`, `class`, `ref` or `key` is
//! refused at the declaration (issue #3304): at a call site `rsx!` routes that
//! name to the root element, so the prop could never be set.

use rinch::prelude::*;

#[component]
pub fn Plot(top: f64, title: String) -> NodeHandle {
    let _ = (top, title);
    rsx! { div {} }
}

#[component]
pub fn Panel(style: String) -> NodeHandle {
    let _ = style;
    rsx! { div {} }
}

#[component]
pub fn Row(key: String) -> NodeHandle {
    let _ = key;
    rsx! { div {} }
}

#[component]
pub fn Chip(class: String) -> NodeHandle {
    let _ = class;
    rsx! { div {} }
}

// `ref` is a keyword, so the prop would be spelled `r#ref`.
#[component]
pub fn Handle(r#ref: String) -> NodeHandle {
    let _ = r#ref;
    rsx! { div {} }
}

fn main() {}
