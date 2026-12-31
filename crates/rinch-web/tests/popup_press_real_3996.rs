//! **Real** clicks on the plain parts of an open popup (#3996), in Chrome: a
//! synthetic press runs no default action, so it never blurs. Chrome fires no
//! `mousedown` for a disabled button, but blurs for it; nor for an element whose
//! click handler prevented the `pointerdown`.
//!
//! The clicks are sent by `support/real_keys.mjs`, so it runs only through
//! `support/run_real_keys.sh` (see `editor_node_view_real_tab.rs`); an ordinary
//! run reports it **ignored**.
//!
//! **A program of its own**, built with `RINCH_REAL_KEYS`, as the other
//! trusted-input tests are.
#![cfg(target_arch = "wasm32")]

use rinch::prelude::*;
use rinch_core::element::ThemeProviderProps;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen_test::*;

#[path = "support/real_input.rs"]
mod real_input;

wasm_bindgen_test_configure!(run_in_browser);

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn focused_id() -> String {
    document().active_element().unwrap().id()
}

async fn real_click_at(x: f64, y: f64) {
    thread_local!(static N: Cell<u32> = const { Cell::new(0) });
    let n = N.with(|n| n.replace(n.get() + 1));
    real_input::ask_helper(
        &format!("RINCH-REAL-CLICK:{n}:{x},{y}"),
        &format!("RINCH-REAL-CLICK-SENT:{n}"),
        "a click",
    )
    .await;
}

async fn real_click(selector: &str) {
    let r = document()
        .query_selector(selector)
        .unwrap()
        .unwrap_or_else(|| panic!("no {selector}"))
        .get_bounding_client_rect();
    real_click_at(r.x() + r.width() / 2.0, r.y() + r.height() / 2.0).await;
}

/// The click at the top edge of `id`, in its padding.
async fn real_click_edge(id: &str) {
    let r = document()
        .get_element_by_id(id)
        .unwrap()
        .get_bounding_client_rect();
    real_click_at(r.x() + r.width() / 2.0, r.y() + 2.0).await;
}

fn key(key: &str) {
    let init = web_sys::KeyboardEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_key(key);
    init.set_code(key);
    let ev = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init).unwrap();
    let at = document().active_element().unwrap();
    at.dispatch_event(&ev).unwrap();
}

#[wasm_bindgen_test]
#[ignore = "needs real clicks: run tests/support/run_real_keys.sh"]
async fn real_clicks_on_a_popups_plain_parts_do_not_leave_it() {
    let host = document().create_element("div").unwrap();
    host.set_attribute("style", "position: fixed; inset: 0; background: white")
        .unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let menu = Rc::new(Cell::new(None::<Signal<bool>>));
    let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let (menu_out, l) = (menu.clone(), log.clone());
    let _root = rinch_web::mount_into(
        &host,
        ThemeProviderProps::default(),
        move |__scope: &mut RenderScope| {
            let open = Signal::new(false);
            menu_out.set(Some(open));
            let turn = Signal::new(0);
            let popup = rsx! {
                div { id: "popup", style: "padding: 20px; width: 200px",
                    input { id: "field" }
                    button { id: "popup-off", disabled: true, "off" }
                    for n in vec![turn.get()] {
                        div { key: n, id: "day", onclick: move || turn.set(n + 1), "day" }
                    }
                }
            };
            let (key, left) = (l.clone(), l.clone());
            let entry = push_key_handler(
                &popup,
                move |k| {
                    let mine = k.key == "ArrowDown";
                    if mine {
                        key.borrow_mut().push("key");
                    }
                    mine
                },
                move || left.borrow_mut().push("left"),
            );
            let entry = RefCell::new(Some(entry));
            __scope.on_cleanup(move || drop(entry.take()));
            rsx! {
                div {
                    {popup}
                    div { id: "blank", style: "width: 200px; height: 40px" }
                    button { id: "off", disabled: true, "off" }
                    div { id: "plain", style: "width: 200px", onclick: || {}, "plain" }
                    DropdownMenu {
                        opened_fn: move || open.get(),
                        on_close: move || open.set(false),
                        close_on_click_outside: false,
                        DropdownMenuTarget {
                            button { id: "trigger", onclick: move || open.set(true), "menu" }
                        }
                        DropdownMenuDropdown { class: "panel",
                            DropdownMenuLabel { class: "label", "Label" }
                            DropdownMenuItem { class: "alpha", "Alpha" }
                            DropdownMenuDivider { class: "divider" }
                            DropdownMenuItem { class: "off", disabled: true, "Off" }
                        }
                    }
                }
            }
        },
    );
    let open = menu.get().unwrap();
    for part in [".label", ".divider", ".off"] {
        real_click("#trigger").await;
        assert!(open.get(), "{part}: opened");
        real_click(part).await;
        assert!(open.get(), "{part}: still open");
        key("ArrowDown");
        let at = document().active_element().unwrap();
        assert_eq!(at.text_content().unwrap().trim(), "Alpha", "{part}");
        real_click(".label").await;
        key("Escape");
        assert!(!open.get(), "{part}: Escape");
        assert_eq!(focused_id(), "trigger", "{part}: the focus goes back");
    }
    real_click("#trigger").await;
    real_click(".label").await;
    real_click("#blank").await;
    assert!(!open.get(), "a click outside closes it");

    let take = || std::mem::take(&mut *log.borrow_mut());
    for off in [false, true] {
        real_click("#field").await;
        assert_eq!(focused_id(), "field");
        take();
        if off {
            real_click("#popup-off").await;
        } else {
            real_click_edge("popup").await;
        }
        assert_ne!(focused_id(), "field", "precondition: it blurred");
        key("ArrowDown");
        assert_eq!(take(), ["key"], "disabled button: {off}");
        real_click("#blank").await;
        key("ArrowDown");
        assert_eq!(take(), ["left"], "outside, disabled button: {off}");
    }
    // Presses with no `mousedown`, nothing being focused by then, and a press
    // whose click redraws what was pressed.
    for outside in ["#off", "#plain", "#blank"] {
        real_click("#field").await;
        real_click_edge("popup").await;
        real_click("#day").await;
        take();
        key("ArrowDown");
        assert_eq!(take(), ["key"], "a redrawn day");
        real_click(outside).await;
        key("ArrowDown");
        assert_eq!(take(), ["left"], "{outside}");
    }
    host.remove();
}
