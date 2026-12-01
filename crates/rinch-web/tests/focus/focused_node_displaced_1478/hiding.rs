//! A captured panel that holds the focused owner, hidden.

use super::*;

/// The realistic shape (the #654 one): `if show { {panel} }` with a captured
/// panel holding the focused owner of a key entry the *outer* scope registered.
/// The hide only removes the panel, so the entry is still live when it goes.
#[page_test]
fn hiding_a_captured_panel_that_holds_the_focused_owner() {
    let host = host();
    let show = Signal::new(true);
    let left = Rc::new(Cell::new(0u32));
    let keep: Rc<RefCell<Vec<rinch_core::DismissHandle>>> = Default::default();
    let (l, k) = (left.clone(), keep.clone());
    let root = rinch_web::mount_into(
        &host,
        ThemeProviderProps::default(),
        move |__scope: &mut RenderScope| {
            let panel = __scope.create_element("div");
            let t = __scope.create_element("button");
            t.set_attribute("id", "trigger-panel");
            panel.append_child(&t);
            let l = l.clone();
            k.borrow_mut().push(rinch_core::push_key_handler(
                &t,
                |_| false,
                move || l.set(l.get() + 1),
            ));
            rsx! { div { if show.get() { {panel.clone()} } } }
        },
    );
    by_id("trigger-panel").focus().unwrap();
    assert_eq!(active_id(), "trigger-panel", "positive control");
    show.set(false);
    assert!(gone("trigger-panel"), "hidden");
    assert_eq!(left.get(), 1, "the entry heard focus leave");
    show.set(true);
    assert!(!gone("trigger-panel"), "shown again");
    root.unmount();
    host.remove();
}

/// The same hide with a real `Select` whose list is open: the list closes.
#[page_test]
fn hiding_a_captured_panel_closes_the_open_select_inside_it() {
    use rinch::components::{Select, SelectOption};
    let host = host();
    let show = Signal::new(true);
    let root = rinch_web::mount_into(
        &host,
        ThemeProviderProps::default(),
        move |__scope: &mut RenderScope| {
            let panel = __scope.create_element("div");
            let sel = Select {
                value: "a".into(),
                data: vec![SelectOption::new("a", "A"), SelectOption::new("b", "B")],
                ..Default::default()
            }
            .render(__scope, &[]);
            panel.append_child(&sel);
            rsx! { div { if show.get() { {panel.clone()} } } }
        },
    );
    let trigger: web_sys::HtmlElement = document()
        .query_selector(".rinch-select__input")
        .unwrap()
        .unwrap()
        .dyn_into()
        .unwrap();
    trigger.focus().unwrap();
    let init = web_sys::KeyboardEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_key("Enter");
    let ev = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init).unwrap();
    trigger.dispatch_event(&ev).unwrap();
    assert_eq!(
        trigger.get_attribute("aria-expanded").as_deref(),
        Some("true"),
        "positive control: the key reached rinch and opened the list"
    );
    show.set(false);
    assert!(!trigger.is_connected(), "hidden");
    assert_eq!(
        trigger.get_attribute("aria-expanded").as_deref(),
        Some("false"),
        "focus left the trigger, so the list closed"
    );
    show.set(true);
    assert!(trigger.is_connected(), "shown again");
    root.unmount();
    host.remove();
}
