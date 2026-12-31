//! A press on a popup's own plain content (#3996): a label, a divider, a
//! disabled control and the padding focus nothing in themselves, and an open
//! popup must take none of them for the user leaving.

use rinch::prelude::*;
use rinch::testing::TestApp;
use std::cell::RefCell;
use std::rc::Rc;

fn focused_id(t: &TestApp) -> Option<String> {
    t.focused().and_then(|n| n.get_attribute("id"))
}

/// A menu row has no id to be known by.
fn focused_text(t: &TestApp) -> Option<String> {
    t.focused().map(|n| t.text(&n))
}

/// The top edge of `selector`, inside its padding.
fn click_edge(t: &mut TestApp, selector: &str) {
    let b = t.bounds(selector);
    t.click(b.x + b.width / 2.0, b.y + 2.0);
}

/// `DropdownMenu`: a press on its plain parts keeps it open and its keys
/// walking the panel pressed, a flyout's own included; Escape gives the focus
/// back to the trigger; a press on blank space closes it.
#[test]
fn an_open_dropdown_menu_keeps_open_when_its_plain_parts_are_pressed() {
    let open = Rc::new(RefCell::new(None::<Signal<bool>>));
    let out = open.clone();
    let mut t = TestApp::mount(move |__scope: &mut RenderScope| {
        let open = Signal::new(false);
        *out.borrow_mut() = Some(open);
        rsx! {
            div { style: "height: 500px",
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
                        DropdownMenuSub { class: "sub", label: "More",
                            DropdownMenuLabel { class: "sub-label", "Inner label" }
                            DropdownMenuItem { class: "inner", "Inner" }
                        }
                    }
                }
                div { id: "blank", style: "position: absolute; top: 400px; width: 50px; height: 50px" }
            }
        }
    });
    let open = open.borrow().unwrap();
    for part in [".label", ".divider", ".off", ".panel"] {
        t.click_on("#trigger");
        assert!(open.get(), "{part}: opened");
        if part == ".panel" {
            click_edge(&mut t, part);
        } else {
            t.click_on(part);
        }
        assert!(open.get(), "{part}: still open");
        t.press_key("ArrowDown");
        assert_eq!(
            focused_text(&t).as_deref(),
            Some("Alpha"),
            "{part}: its keys"
        );
        t.click_on(".label");
        t.press_key("Escape");
        assert!(!open.get(), "{part}: Escape closes it");
        assert_eq!(focused_id(&t).as_deref(), Some("trigger"), "{part}");
    }

    t.click_on("#trigger");
    t.click_on(".sub .rinch-dropdown-menu__sub-trigger");
    t.click_on(".sub-label");
    assert!(open.get(), "a flyout's label");
    t.press_key("ArrowDown");
    assert_eq!(
        focused_text(&t).as_deref(),
        Some("Inner"),
        "the flyout's keys"
    );

    t.click_on(".label");
    t.click_on("#blank");
    assert!(!open.get(), "a press outside closes it");
}

/// `ContextMenu` (and its `ContextMenuDropdown`): the focus goes back to the
/// opener after a press on the label and Escape.
#[test]
fn a_context_menu_gives_the_focus_back_after_a_press_on_its_label() {
    let mut t = TestApp::mount(|__scope: &mut RenderScope| {
        rsx! {
            ContextMenu {
                ContextMenuTarget { button { id: "opener", "opener" } }
                ContextMenuDropdown {
                    DropdownMenuLabel { class: "label", "Label" }
                    DropdownMenuItem { class: "alpha", "Alpha" }
                }
            }
        }
    });
    t.focus("#opener");
    let (x, y) = t.center("#opener");
    t.right_click(x, y);
    t.click_on(".label");
    t.press_key("ArrowDown");
    assert_eq!(focused_text(&t).as_deref(), Some("Alpha"), "still open");
    t.click_on(".label");
    t.press_key("Escape");
    assert_eq!(focused_id(&t).as_deref(), Some("opener"));
}

/// An app's popup on `push_key_handler` needs no attribute: a press on its
/// padding or a disabled button of it is no leave and keeps its keys, one
/// outside is a leave, also when nothing had the focus by then. For a widget's
/// entry the press on its padding is a leave. A press whose click redraws what
/// was pressed (a day of a date picker) counts as inside all the same.
#[test]
fn an_apps_popup_is_not_left_by_a_press_on_its_padding() {
    let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let l = log.clone();
    let held = Rc::new(RefCell::new(Vec::new()));
    let mut t = TestApp::mount(move |__scope: &mut RenderScope| {
        let turn = Signal::new(0);
        let root = rsx! {
            div {
                div { id: "popup", style: "padding: 20px",
                    input { id: "field" }
                    button { id: "off", disabled: true, "off" }
                    for n in vec![turn.get()] {
                        div { key: n, id: "day", onclick: move || turn.set(n + 1), "day" }
                    }
                }
                div { id: "blank", style: "height: 50px" }
            }
        };
        let popup = root.children()[0].clone();
        let note = |what| {
            let l = l.clone();
            move || l.borrow_mut().push(what)
        };
        let key = note("key");
        held.borrow_mut().push(push_key_handler(
            &popup,
            move |k| {
                let mine = k.key == "ArrowDown";
                if mine {
                    key();
                }
                mine
            },
            note("popup left"),
        ));
        held.borrow_mut().push(push_widget_key_handler(
            &popup,
            |_| false,
            note("widget left"),
        ));
        let kept = held.clone();
        __scope.on_cleanup(move || kept.borrow_mut().clear());
        root
    });
    let take = || std::mem::take(&mut *log.borrow_mut());
    t.focus("#field");
    click_edge(&mut t, "#popup");
    assert_eq!(focused_id(&t), None, "precondition: it focuses nothing");
    assert_eq!(take(), ["widget left"], "the padding");
    t.press_key("ArrowDown");
    assert_eq!(take(), ["key"]);
    t.click_on("#off");
    assert!(!take().contains(&"popup left"), "a disabled button");
    t.click_on("#blank");
    assert!(take().contains(&"popup left"), "outside");
    t.press_key("ArrowDown");
    assert!(take().is_empty(), "it has the keys no more");

    t.focus("#field");
    let day = t.handle("#day").node_id();
    t.click_on("#day");
    assert_ne!(t.handle("#day").node_id(), day, "precondition: redrawn");
    assert!(!take().contains(&"popup left"), "a day");
    t.press_key("ArrowDown");
    assert_eq!(take(), ["key"], "after a redraw");
    t.click_on("#blank");
    assert!(take().contains(&"popup left"), "outside, after a redraw");
}

/// `ColorInput`: a press on the input group beside its field, which toggles the
/// dropdown, closes the open one (a focus leave there closed it first, and the
/// click opened it again).
#[test]
fn a_press_on_the_color_inputs_own_group_closes_its_dropdown() {
    let mut t = TestApp::mount(|__scope: &mut RenderScope| {
        rsx! { ColorInput { label: "Colour" } }
    });
    let shown = |t: &TestApp| t.query(".rinch-color-input--opened").is_some();
    t.click_on(".rinch-color-input input");
    assert!(shown(&t), "open");
    let group = t.handle(".rinch-color-input input").parent_node().unwrap();
    let b = group.bounding_rect().unwrap();
    // Right of the field (there is no stylesheet here): the group itself.
    t.mouse_down(b.x + b.width - 2.0, b.y + b.height - 2.0, MouseButton::Left);
    assert!(
        t.query("input:focus").is_none(),
        "it blurred, and the dropdown did not open again and focus the field"
    );
    t.mouse_up(b.x + b.width - 2.0, b.y + b.height - 2.0, MouseButton::Left);
    assert!(!shown(&t), "closed");
}
