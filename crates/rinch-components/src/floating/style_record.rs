//! The inline styles a placement writes on a dropdown, recorded so that
//! only those are taken back and the caller's own inline values come back
//! with them (review of #1812).

use std::cell::RefCell;

use rinch_core::dom::NodeHandle;

/// One inline property a placement wrote over the dropdown's own.
pub(super) struct Written {
    prop: &'static str,
    /// The inline value the dropdown had before (the caller's), if any.
    caller: Option<String>,
    /// What the placement wrote.
    ours: String,
}

/// The properties placements wrote, so that only those are taken back and
/// the caller's own inline values come back with them (review of #1812: a
/// `max-height` or `width` the caller set inline on the dropdown was wiped
/// by the first open).
pub(super) type Record = RefCell<Vec<Written>>;

/// `v` as a CSS length, rounded to a hundredth of a pixel.
pub(super) fn px(v: f32) -> String {
    format!("{}px", (v * 100.0).round() / 100.0)
}

/// `node`'s inline value for `prop`.
fn inline_value(node: &NodeHandle, prop: &str) -> Option<String> {
    let style = node.get_attribute("style")?;
    rinch_core::dom::split_declarations(&style)
        .into_iter()
        .find(|(k, _)| k == prop)
        .map(|(_, v)| v)
}

/// Write `props` inline on `dd`, recording what each one replaced.
pub(super) fn write(dd: &NodeHandle, written: &Record, props: &[(&'static str, &str)]) {
    {
        let mut w = written.borrow_mut();
        for &(prop, value) in props {
            match w.iter_mut().find(|e| e.prop == prop) {
                Some(e) => e.ours = value.to_string(),
                None => w.push(Written {
                    prop,
                    caller: inline_value(dd, prop),
                    ours: value.to_string(),
                }),
            }
        }
    }
    dd.set_styles(props);
}

/// Take back what placements wrote (`only` those properties, or all): each
/// property still holding the placement's value gets the caller's value
/// back, or goes. One the caller has written since is left as it is.
pub(super) fn restore(dd: &NodeHandle, written: &Record, only: Option<&[&str]>) {
    let taken: Vec<Written> = {
        let mut w = written.borrow_mut();
        let (take, keep): (Vec<_>, Vec<_>) = w
            .drain(..)
            .partition(|e| only.is_none_or(|o| o.contains(&e.prop)));
        *w = keep;
        take
    };
    let mut gone = Vec::new();
    for e in taken {
        if inline_value(dd, e.prop).as_deref() != Some(e.ours.as_str()) {
            continue;
        }
        match e.caller {
            Some(v) => dd.set_style(e.prop, &v),
            None => gone.push(e.prop),
        }
    }
    if !gone.is_empty() {
        remove_styles(dd, &gone);
    }
}

/// Remove `props` from `node`'s inline style, leaving the rest as written.
fn remove_styles(node: &NodeHandle, props: &[&str]) {
    let Some(style) = node.get_attribute("style") else {
        return;
    };
    let decls = rinch_core::dom::split_declarations(&style);
    let kept: Vec<(String, String)> = decls
        .iter()
        .filter(|(k, _)| !props.contains(&k.as_str()))
        .cloned()
        .collect();
    if kept.len() != decls.len() {
        node.set_attribute("style", &rinch_core::dom::serialize_declarations(&kept));
    }
}
