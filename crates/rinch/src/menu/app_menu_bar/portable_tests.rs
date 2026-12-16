use super::*;
use crate::menu::{Menu, MenuItem};
use rinch_core::dom::mock::MockDomDocument;
use rinch_core::dom::{DomDocument, NodeId};
use rinch_core::events::{KeyEventData, dispatch_keyboard_event};
use std::cell::{Cell, RefCell};

struct Harness {
    doc: Rc<RefCell<dyn DomDocument>>,
    scope: RenderScope,
}

fn harness() -> Harness {
    let doc: Rc<RefCell<dyn DomDocument>> = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow_mut().create_element("div");
    let scope = RenderScope::new(doc.clone(), body);
    Harness { doc, scope }
}

/// Every node carrying `class` exactly, in tree order.
fn nodes_with_class(h: &Harness, root: NodeId, class: &str) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        let doc = h.doc.borrow();
        if doc
            .get_attribute(id, "class")
            .is_some_and(|c| c.split_whitespace().any(|c| c == class))
        {
            out.push(id);
        }
        let mut kids = doc.get_children(id);
        kids.reverse();
        drop(doc);
        stack.extend(kids);
    }
    out
}

/// Run a node's own `data-rid` handler, as a click dispatcher would.
fn click(h: &Harness, id: NodeId) {
    let rid: usize = h
        .doc
        .borrow()
        .get_attribute(id, "data-rid")
        .unwrap_or_else(|| panic!("node {id:?} carries no data-rid"))
        .parse()
        .unwrap();
    rinch_core::events::dispatch_event(rinch_core::events::EventHandlerId(rid));
}

fn escape() -> bool {
    dispatch_keyboard_event(&KeyEventData::new("Escape", "Escape"))
}

fn demo_menu(fired: Rc<Cell<u32>>) -> Menu {
    Menu::new()
        .item(MenuItem::new("New").shortcut("Ctrl+N").on_click(move || {
            fired.set(fired.get() + 1);
        }))
        .separator()
        .item(MenuItem::new("Save").enabled(false))
}

/// The whole click path, with no desktop backend anywhere: open the menu,
/// run an entry, and watch the menu close behind it.
#[test]
fn a_click_opens_a_menu_and_an_entry_runs_its_callback() {
    let mut h = harness();
    let fired = Rc::new(Cell::new(0u32));
    let menu = demo_menu(fired.clone());
    let content = h.scope.create_element("div");
    let root = render_with_menu_bar(&mut h.scope, &[("File", &menu)], content, 0);

    let visible = |h: &Harness| {
        nodes_with_class(h, root.node_id(), "rinch-app-menu-item__dropdown--visible").len()
    };
    assert_eq!(visible(&h), 0, "no menu is open before anything is clicked");

    let label = nodes_with_class(&h, root.node_id(), "rinch-app-menu-item__label")[0];
    click(&h, label);
    assert_eq!(visible(&h), 1, "clicking the label opens its dropdown");

    let entry = nodes_with_class(&h, root.node_id(), "rinch-app-menu-entry")[0];
    click(&h, entry);
    assert_eq!(fired.get(), 1, "the entry ran its callback");
    assert_eq!(visible(&h), 0, "and the menu closed behind it");
}

/// A disabled entry carries no handler at all, so it cannot be clicked into
/// running — the greyed-out rendering is not the only thing stopping it.
#[test]
fn a_disabled_entry_carries_no_click_handler() {
    let mut h = harness();
    let menu = demo_menu(Rc::new(Cell::new(0)));
    let content = h.scope.create_element("div");
    let root = render_with_menu_bar(&mut h.scope, &[("File", &menu)], content, 0);

    let disabled = nodes_with_class(&h, root.node_id(), "rinch-app-menu-entry--disabled");
    assert_eq!(disabled.len(), 1);
    assert!(
        h.doc
            .borrow()
            .get_attribute(disabled[0], "data-rid")
            .is_none(),
        "a disabled entry must not be clickable"
    );
}

/// Escape closes the open menu, through the dismiss stack both backends
/// already feed — and, when no menu is open, falls through untouched rather
/// than being swallowed by a bar that is merely on screen.
#[test]
fn escape_closes_an_open_menu_and_otherwise_falls_through() {
    let mut h = harness();
    let menu = demo_menu(Rc::new(Cell::new(0)));
    let content = h.scope.create_element("div");
    let root = render_with_menu_bar(&mut h.scope, &[("File", &menu)], content, 0);

    assert!(
        !escape(),
        "with no menu open, Escape belongs to whatever is underneath"
    );

    let label = nodes_with_class(&h, root.node_id(), "rinch-app-menu-item__label")[0];
    click(&h, label);
    assert_eq!(
        nodes_with_class(&h, root.node_id(), "rinch-app-menu-item__dropdown--visible").len(),
        1
    );

    assert!(escape(), "an open menu consumes the key");
    assert_eq!(
        nodes_with_class(&h, root.node_id(), "rinch-app-menu-item__dropdown--visible").len(),
        0,
        "Escape closed the menu"
    );
    assert!(!escape(), "and the bar goes back to passing Escape through");
}

/// Issue #1520: a checkbox row draws a mark that follows its signal — on
/// an app write as well as on a click — and says so to assistive tech.
#[test]
fn a_checkbox_entry_mark_follows_its_signal() {
    let mut h = harness();
    let on = rinch_core::reactive::Signal::new(false);
    let model = rinch_core::reactive::Signal::new(2u8);
    let menu = Menu::new()
        .item(MenuItem::checkbox("Mute", on))
        .item(MenuItem::radio("One", model, 1))
        .item(MenuItem::radio("Two", model, 2));
    let content = h.scope.create_element("div");
    let root = render_with_menu_bar(&mut h.scope, &[("View", &menu)], content, 0);
    let root = root.node_id();

    let on_marks = |h: &Harness| nodes_with_class(h, root, "rinch-app-menu-entry__check--on").len();
    let rows = nodes_with_class(&h, root, "rinch-app-menu-entry");
    let attr = |h: &Harness, id, a: &str| h.doc.borrow().get_attribute(id, a);
    assert_eq!(
        nodes_with_class(&h, root, "rinch-app-menu-entry__check").len(),
        3
    );
    assert_eq!(on_marks(&h), 1, "only the selected radio option is marked");
    assert_eq!(
        attr(&h, rows[0], "role").as_deref(),
        Some("menuitemcheckbox")
    );
    assert_eq!(attr(&h, rows[1], "role").as_deref(), Some("menuitemradio"));
    assert_eq!(attr(&h, rows[0], "aria-checked").as_deref(), Some("false"));

    on.set(true);
    assert_eq!(on_marks(&h), 2, "an app write marks the checkbox");
    assert_eq!(attr(&h, rows[0], "aria-checked").as_deref(), Some("true"));

    click(&h, rows[0]);
    assert!(!on.get(), "a click unchecks it");
    click(&h, rows[1]);
    assert_eq!(model.get(), 1, "a click selects the radio option");
    assert_eq!(attr(&h, rows[1], "aria-checked").as_deref(), Some("true"));
    assert_eq!(attr(&h, rows[2], "aria-checked").as_deref(), Some("false"));
    assert_eq!(on_marks(&h), 1);
}
