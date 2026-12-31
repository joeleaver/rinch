//! Hearing of a panic in the browser, and running the reset once its stack is empty.

use std::cell::{Cell, RefCell};
use std::sync::Once;

use wasm_bindgen::prelude::*;

use super::reset;

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Idle,
    /// The microtask is queued. `flush`: it runs the effects left queued, too.
    Queued {
        flush: bool,
    },
    /// Resetting, which runs no app code.
    Resetting,
    /// Reset, and running app code: what was taken out is dropped, and the
    /// queued effects run.
    Settling,
}

thread_local! {
    static STAGE: Cell<Stage> = const { Cell::new(Stage::Idle) };
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    /// The last panic's place and message.
    static LAST: RefCell<String> = const { RefCell::new(String::new()) };
    static ON_FAILURE: Closure<dyn FnMut(JsValue)> = Closure::new(|event| {
        if may_have_cut(&event) {
            queue();
        }
    });
    static ON_EMPTY_STACK: Closure<dyn FnMut()> = Closure::new(run);
}

#[wasm_bindgen]
extern "C" {
    /// The global scope's own, a page's or a worker's.
    #[wasm_bindgen(catch, js_name = addEventListener)]
    fn listen(event: &str, listener: &JsValue) -> Result<(), JsValue>;
    /// Not a promise's `then`: a panic in that is reported again, as an
    /// `unhandledrejection`, once the reset it queued is over.
    #[wasm_bindgen(catch, js_name = queueMicrotask)]
    fn queue_microtask(task: &JsValue) -> Result<(), JsValue>;
}

pub(super) fn install() {
    if INSTALLED.replace(true) {
        return;
    }
    // The hook also hears a panic the page's own JavaScript catches.
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        // `take_hook` panics during a panic, which on the web never ends.
        if std::thread::panicking() {
            return;
        }
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            queue();
            LAST.with(|last| {
                if let Ok(mut last) = last.try_borrow_mut() {
                    *last = info.to_string();
                }
            });
            before(info);
        }));
    });
    // These hear a JavaScript exception thrown through wasm, and a panic once
    // the app has set a hook of its own.
    ON_FAILURE.with(|f| {
        for event in ["error", "unhandledrejection"] {
            let _ = listen(event, f.as_ref());
        }
    });
}

/// The last panic, for the message of what it left unusable. Kept for the page's life:
/// asked for once per value that a panic marked.
pub(super) fn last_panic() -> &'static str {
    thread_local! {
        static KEPT: Cell<&'static str> = const { Cell::new("") };
    }
    LAST.with(|last| {
        let last = last
            .try_borrow()
            .map(|last| last.clone())
            .unwrap_or_default();
        let last = if last.is_empty() {
            "a JavaScript exception, or a panic rinch did not hear of".into()
        } else {
            last
        };
        // One string for everything one panic marked.
        if KEPT.get() != last {
            KEPT.set(String::leak(last));
        }
        KEPT.get()
    })
}

/// Whether an `error` or `unhandledrejection` event can be of an exception that went
/// through wasm. `false` only where the event shows it did not: the browser's
/// "ResizeObserver loop" report, which can come on every frame, and an exception whose
/// whole stack has no wasm frame.
fn may_have_cut(event: &JsValue) -> bool {
    let get = |of: &JsValue, name: &str| {
        js_sys::Reflect::get(of, &name.into()).unwrap_or(JsValue::UNDEFINED)
    };
    let mut error = get(event, "error");
    if error.is_null() || error.is_undefined() {
        error = get(event, "reason");
    }
    if !error.is_object() {
        let message = get(event, "message").as_string().unwrap_or_default();
        return !message.starts_with("ResizeObserver");
    }
    let Some(stack) = get(&error, "stack").as_string().filter(|s| !s.is_empty()) else {
        return true;
    };
    // Chrome keeps ten frames unless the page says otherwise, so a stack that long
    // may have been cut before its wasm ones.
    let limit = get(&get(&js_sys::global(), "Error"), "stackTraceLimit").as_f64();
    stack.contains("wasm") || stack.lines().count() as f64 >= limit.unwrap_or(f64::MAX)
}

fn queue() {
    let flush = match STAGE.get() {
        Stage::Idle => true,
        // One of the queued effects failed. The rest wait for the next event, as
        // on the desktop; trying again here could go on for ever. Or a step of the
        // reset failed: it goes on with the next one, so this ends.
        Stage::Settling | Stage::Resetting => false,
        Stage::Queued { .. } => return,
    };
    STAGE.set(Stage::Queued { flush });
    ON_EMPTY_STACK.with(|f| {
        let _ = queue_microtask(f.as_ref());
    });
}

fn run() {
    let flush = STAGE.replace(Stage::Resetting) == Stage::Queued { flush: true };
    // SAFETY: a microtask starts with an empty stack, so every rinch frame that
    // held something has returned or was cut.
    let taken_out = unsafe { reset() };
    STAGE.set(Stage::Settling);
    drop(taken_out);
    if flush {
        crate::reactive::batch(|| {});
    }
    STAGE.set(Stage::Idle);
}
