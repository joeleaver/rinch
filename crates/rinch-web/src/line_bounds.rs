//! A `<textarea>`'s line bounds in the browser (#3264,
//! [`rinch_core::dom::line_bounds`]): `data-rinch-min-lines` and
//! `data-rinch-max-lines`, which `Textarea`'s `min_rows` and `max_rows`
//! write.
//!
//! On desktop rinch-dom clamps the control's content height to them in its
//! measure. A browser's measure is out of reach, and CSS has no length for
//! "N lines plus this box's own padding and border" that holds under both
//! `box-sizing`s: `calc(N * 1lh)` is right for `content-box` alone, and
//! `field-sizing: content` ignores `rows`. So rinch-web writes the bounds as
//! an inline `min-height`/`max-height` worked out from the computed style:
//!
//! - **the lines** are `calc(N * 1lh)`, so the browser resolves them against
//!   the control's own line height, `normal` included, and follows a later
//!   `font-size`/`line-height` change by itself;
//! - **under `border-box`** the computed top and bottom padding and border
//!   are added (`calc(N * 1lh + Ppx)`);
//! - **the app's own values still apply**: each write first removes the one
//!   before, reads the app's `min-height`/`max-height` from the cascade, and
//!   writes `max(<app's min-height>, floor)` and `min(<app's max-height>,
//!   cap)` (just the floor or the cap where the app's is `auto`, `0px` or
//!   `none`). A percentage stays a percentage: CSS's `max()`/`min()` resolve
//!   it.
//!
//! Firefox and Safari, which have no `field-sizing`, size an autosize field
//! by `rows` (the component keeps it at the value's line count, clamped to
//! the bounds); the inline bounds agree with that and bind where `rows` does
//! not reach (a `max_rows` under `min_rows` without `autosize`).
//!
//! **When it is redone.** The baked parts (padding, border, `box-sizing`, the
//! app's values) can move with any restyle, so every bounded control is
//! redone in the next animation frame after a line-bound write and after
//! anything that can restyle it: an attribute change or a node inserted
//! anywhere in the document (a stylesheet among them, and the
//! control itself being attached), a window resize (media queries), focus
//! moving (`:focus` rules) and a transition or animation ending. The records
//! of rinch-web's own writes are taken from the observer and dropped, so a
//! write does not wake the next frame. While no control is bounded nothing is
//! observed.
//!
//! **Not seen:** a restyle by a `:hover` rule or one inside a shadow root (an
//! `isolate_styles` island) until something above happens; and an inline
//! `min-height`/`max-height` written on the control itself by other code is
//! replaced, as the control's own inline bounds are rinch-web's.

use std::cell::RefCell;
use std::collections::BTreeSet;

use rinch_core::dom::line_bounds::{MAX_LINES_ATTR, MIN_LINES_ATTR, parse_line_bound};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

/// The observer and listeners, alive while any control is bounded.
struct Installed {
    mutation: web_sys::MutationObserver,
    /// `(target, event, capture)` for each listener added with `wake`.
    listeners: Vec<(web_sys::EventTarget, &'static str, bool)>,
    wake: Closure<dyn FnMut()>,
}

#[derive(Default)]
struct State {
    /// The bounded controls, by node id (page-global, so a renewed element
    /// is found under its id again, and an id freed with its node is pruned).
    fields: BTreeSet<u64>,
    installed: Option<Installed>,
    frame_pending: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// A line-bound attribute of node `nid` was written or removed: start or stop
/// bounding it, and redo it in the next frame. Called by `WebDocument`'s
/// `set_attribute`/`remove_attribute` after the write, under the document
/// borrow: nothing here runs app code.
pub(crate) fn note(nid: u64, el: &web_sys::Element) {
    let bounded = el.has_attribute(MIN_LINES_ATTR) || el.has_attribute(MAX_LINES_ATTR);
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if bounded {
            s.fields.insert(nid);
            if s.installed.is_none() {
                s.installed = install();
            }
        } else if s.fields.remove(&nid) {
            clear(el);
        }
    });
    if bounded {
        schedule();
    }
}

/// Remove the inline bounds rinch-web wrote on `el`.
fn clear(el: &web_sys::Element) {
    if let Some(el) = el.dyn_ref::<web_sys::HtmlElement>() {
        let style = el.style();
        let _ = style.remove_property("min-height");
        let _ = style.remove_property("max-height");
    }
}

fn install() -> Option<Installed> {
    let window = web_sys::window()?;
    let document = window.document()?;
    let wake = Closure::<dyn FnMut()>::new(schedule);
    let mutation = web_sys::MutationObserver::new(wake.as_ref().unchecked_ref()).ok()?;
    let init = web_sys::MutationObserverInit::new();
    init.set_subtree(true);
    init.set_child_list(true);
    init.set_character_data(true);
    // Every attribute: any can be in a selector (`[disabled]`,
    // `[data-state]`). One frame's refresh covers however many records.
    init.set_attributes(true);
    let _ = mutation.observe_with_options(&document, &init);
    let listeners: Vec<(web_sys::EventTarget, &'static str, bool)> = vec![
        (window.into(), "resize", false),
        (document.clone().into(), "focusin", true),
        (document.clone().into(), "focusout", true),
        (document.clone().into(), "transitionend", true),
        (document.into(), "animationend", true),
    ];
    for (target, event, capture) in &listeners {
        let _ = target.add_event_listener_with_callback_and_bool(
            event,
            wake.as_ref().unchecked_ref(),
            *capture,
        );
    }
    Some(Installed {
        mutation,
        listeners,
        wake,
    })
}

fn uninstall(installed: Option<Installed>) {
    let Some(i) = installed else { return };
    i.mutation.disconnect();
    for (target, event, capture) in &i.listeners {
        let _ = target.remove_event_listener_with_callback_and_bool(
            event,
            i.wake.as_ref().unchecked_ref(),
            *capture,
        );
    }
}

/// Ask for one refresh at the next animation frame.
fn schedule() {
    let first = STATE.with(|s| !std::mem::replace(&mut s.borrow_mut().frame_pending, true));
    if !first {
        return;
    }
    let cb = Closure::once_into_js(refresh);
    let asked = web_sys::window()
        .map(|w| w.request_animation_frame(cb.unchecked_ref()).is_ok())
        .unwrap_or(false);
    if !asked {
        STATE.with(|s| s.borrow_mut().frame_pending = false);
    }
}

/// Redo every bounded control that is in the document, prune the ids whose
/// node is gone, and drop the mutation records the writes made.
fn refresh() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.frame_pending = false;
        let State {
            fields, installed, ..
        } = &mut *s;
        let Some(window) = web_sys::window() else {
            return;
        };
        fields.retain(|&nid| {
            let Some(el) = crate::web_document::registered_node(nid)
                .and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
            else {
                return false;
            };
            if el.is_connected() {
                apply(&window, &el);
            }
            true
        });
        if fields.is_empty() {
            uninstall(installed.take());
        } else if let Some(i) = installed {
            let _ = i.mutation.take_records();
        }
    });
}

/// A computed length in px (`"12.5px"` → 12.5; anything else 0).
fn px(cs: &web_sys::CssStyleDeclaration, property: &str) -> f64 {
    cs.get_property_value(property)
        .ok()
        .and_then(|v| v.trim().strip_suffix("px").and_then(|n| n.parse().ok()))
        .unwrap_or(0.0)
}

/// `n` lines of `el`'s own line height, as its border box measures them
/// when `extra` (its vertical padding and border) is not zero.
fn lines(n: u32, extra: f64) -> String {
    if extra == 0.0 {
        format!("calc({n} * 1lh)")
    } else {
        format!("calc({n} * 1lh + {extra}px)")
    }
}

/// Write `el`'s inline bounds from its attributes and its style without them.
fn apply(window: &web_sys::Window, el: &web_sys::HtmlElement) {
    let read = |name| el.get_attribute(name).as_deref().and_then(parse_line_bound);
    let (min, max) = (read(MIN_LINES_ATTR), read(MAX_LINES_ATTR));
    if min.is_none() && max.is_none() {
        clear(el);
        return;
    }
    let Some(cs) = window.get_computed_style(el).ok().flatten() else {
        return;
    };
    // The box is read while the bounds are still on the field: neither
    // `box-sizing`, padding nor border depends on them, and a padding read
    // can flush layout (Firefox always, Chrome for a percentage), which with
    // the bounds removed would lay the page out with the field shrunk and
    // could clamp a scroll position (review of #3286).
    let border_box = cs
        .get_property_value("box-sizing")
        .is_ok_and(|v| v.trim() == "border-box");
    let extra = if border_box {
        [
            "padding-top",
            "padding-bottom",
            "border-top-width",
            "border-bottom-width",
        ]
        .iter()
        .map(|p| px(&cs, p))
        .sum()
    } else {
        0.0
    };
    // Then the app's own `min-height`/`max-height`, with this module's
    // removed: a style read, no layout. `cs` is live.
    clear(el);
    let app = |property| cs.get_property_value(property).unwrap_or_default();
    let style = el.style();
    if let Some(n) = min {
        let app_min = app("min-height");
        let floor = lines(n, extra);
        let value = match app_min.trim() {
            "" | "auto" | "0px" => floor,
            app_min => format!("max({app_min}, {floor})"),
        };
        let _ = style.set_property("min-height", &value);
    }
    if let Some(n) = max {
        let app_max = app("max-height");
        let cap = lines(n, extra);
        let value = match app_max.trim() {
            "" | "none" => cap,
            app_max => format!("min({app_max}, {cap})"),
        };
        let _ = style.set_property("max-height", &value);
    }
}
