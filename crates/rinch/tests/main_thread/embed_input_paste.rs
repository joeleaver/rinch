//! A plain `<input>` paste through a real host (issue #328): an embedded
//! `RinchContext`, a registered main thread and its queue-only dispatcher, and
//! the clipboard worker (the in-memory test backend).
//!
//! The read runs on the worker; its completion is sent to the app's deferred
//! work inbox and wakes the host through `run_on_main_thread`, and the host
//! runs it at the top of its next `update`. This pins that last step — the one
//! `RinchContext::update` has to take — which the `--lib` fixtures cannot
//! (`app::tests::input_paste_async_tests` call `run_deferred_work` themselves, with no
//! main thread registered).
//!
//! In `tests/main_thread/` because registering a main thread is
//! process-wide: every body runs on its one long-lived UI thread
//! (`ui_thread::on_ui_thread`).
//!
//!     cargo test -p rinch --features embed,clipboard --test main_thread -- embed_input_paste::

use crate::ui_thread::on_ui_thread;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rinch::embed::{RinchContext, RinchContextConfig};
use rinch::platform::{KeyCode, KeyRepeat, Modifiers, MouseButton, PlatformEvent};
use rinch::prelude::*;

fn cfg() -> RinchContextConfig {
    RinchContextConfig {
        width: 800,
        height: 600,
        scale_factor: 1.0,
        theme: None,
        fonts: Vec::new(),
    }
}

fn key(key: KeyCode, modifiers: Modifiers) -> [PlatformEvent; 2] {
    [
        PlatformEvent::KeyDown {
            key,
            logical_key: None,
            text: None,
            modifiers,
            repeat: KeyRepeat::Unknown,
        },
        PlatformEvent::KeyUp {
            key,
            logical_key: None,
            modifiers,
        },
    ]
}

fn primary() -> Modifiers {
    Modifiers {
        ctrl: !cfg!(target_os = "macos"),
        meta: cfg!(target_os = "macos"),
        ..Default::default()
    }
}

#[test]
fn a_ctrl_v_in_an_embedded_input_lands_on_a_later_update() {
    let (before, after, updates) = on_ui_thread(|| {
        rinch_clipboard::copy_text("XYZ").unwrap();
        let log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let log_in = log.clone();
        let mut ctx = RinchContext::new(cfg(), move |__scope: &mut RenderScope| {
            let log = log_in.clone();
            rsx! {
                input {
                    style: "display: block; width: 300px; height: 30px; padding: 0; margin: 0; \
                            font-size: 16px; line-height: 20px",
                    value: "hello world",
                    oninput: move |v: String| log.borrow_mut().push(v),
                }
            }
        });
        let button = MouseButton::Left;
        ctx.update(&[
            PlatformEvent::MouseDown {
                x: 2.0,
                y: 15.0,
                button,
            },
            PlatformEvent::MouseUp {
                x: 2.0,
                y: 15.0,
                button,
            },
        ]);
        ctx.update(&key(KeyCode::End, Modifiers::default()));
        ctx.update(&key(KeyCode::KeyV, primary()));
        let before = log.borrow().clone();

        // The worker answers; each `update` drains the wake and runs the
        // deferred completion.
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut updates = 0;
        while log.borrow().is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
            ctx.update(&[]);
            updates += 1;
        }
        let after = log.borrow().clone();
        (before, after, updates)
    });
    assert!(
        before.is_empty(),
        "Ctrl+V returned before the read: {before:?}"
    );
    assert_eq!(
        after,
        vec!["hello worldXYZ".to_string()],
        "the paste landed through `update` ({updates} updates)"
    );
}

/// A host that calls `update` only when `needs_update()` says so
/// (the documented "skip unchanged frames" use) must still see a pending paste.
/// At base the paste landed inside the Ctrl+V `update`; with the async read the
/// completion sits in the inbox, so `needs_update` has to report it.
#[test]
fn needs_update_reports_a_pending_paste() {
    let (saw, landed) = on_ui_thread(|| {
        rinch_clipboard::copy_text("XYZ").unwrap();
        let log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let log_in = log.clone();
        let mut ctx = RinchContext::new(cfg(), move |__scope: &mut RenderScope| {
            let log = log_in.clone();
            rsx! {
                input {
                    style: "display: block; width: 300px; height: 30px; padding: 0; margin: 0; \
                            font-size: 16px; line-height: 20px",
                    value: "hello world",
                    oninput: move |v: String| log.borrow_mut().push(v),
                }
            }
        });
        let button = MouseButton::Left;
        ctx.update(&[
            PlatformEvent::MouseDown {
                x: 2.0,
                y: 15.0,
                button,
            },
            PlatformEvent::MouseUp {
                x: 2.0,
                y: 15.0,
                button,
            },
        ]);
        ctx.update(&key(KeyCode::End, Modifiers::default()));
        ctx.update(&key(KeyCode::KeyV, primary()));
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut saw = false;
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
            if ctx.needs_update() {
                saw = true;
                ctx.update(&[]);
                break;
            }
        }
        let landed = log.borrow().clone();
        (saw, landed)
    });
    assert!(saw, "needs_update() never reported the pending paste");
    assert_eq!(landed, vec!["hello worldXYZ".to_string()]);
}
