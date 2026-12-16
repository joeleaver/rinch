use super::*;
use rinch_core::dom::mock::MockDomDocument;
use rinch_core::dom::{DomDocument, RenderScope};
use rinch_core::events::{EventHandlerId, dispatch_event};
use rinch_core::reactive::Scope;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// An item whose action removes the very row the menu hangs off.
///
/// That is an ordinary thing to write — "Delete", "Close tab", anything that
/// rebuilds the list — and the menu goes with the row: the scope that owns
/// the close signal is disposed inside the callback, so the close write that
/// follows has nothing to write to.
///
/// This characterises the shape rather than catching a crash, and it is
/// worth being exact about which: `Signal::set` on a freed signal **drops
/// the write and warns**, it does not panic, so this test passes with or
/// without the `is_alive` guard. What the guard removes is that warning,
/// which names the menu's own line and reads like a defect in it. The
/// regression risk the guard introduces — that it stops closing menus that
/// are still there — is what the test below pins.
#[test]
fn an_item_whose_action_disposes_the_menus_scope_leaves_nothing_to_close() {
    let doc: Rc<RefCell<dyn DomDocument>> = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    // `RenderScope` holds only a `Weak`, so the strong handle has to outlive
    // it or every `create_element` panics with "Document dropped".
    let mut scope = RenderScope::new(doc.clone(), body);
    let _doc = doc;

    // The signal belongs to the menu's own scope, as it does in a real tree.
    let menu_scope = Scope::new();
    let opened = menu_scope.run(|| Signal::new(true));
    let close_id = register_menu_close_signal(opened);
    let menu_root = scope.create_element("div");
    menu_root.set_attribute(MENU_CLOSE_ID_ATTR, &close_id.to_string());

    let ran = Rc::new(Cell::new(false));
    let fired = ran.clone();
    // `Scope` is not `Clone`, and the callback must outlive this frame, so
    // the scope is shared rather than copied.
    let doomed = Rc::new(menu_scope);
    let doomed_in_callback = doomed.clone();
    let item = DropdownMenuItem {
        onclick: Some(rinch_core::Callback::new(move || {
            fired.set(true);
            // The action takes the row, and the menu with it.
            doomed_in_callback.dispose();
        })),
        ..Default::default()
    };
    let node = item.render(&mut scope, &[]);
    menu_root.append_child(&node);

    let rid: usize = node
        .get_attribute("data-rid")
        .expect("an item with an onclick carries a handler")
        .parse()
        .unwrap();

    dispatch_event(EventHandlerId(rid));

    assert!(ran.get(), "the item's own action runs to completion");
    assert!(
        !opened.is_alive(),
        "and the menu it belonged to is gone, so there is nothing to close"
    );
}

/// The ordinary case, and the one that actually bites: the guard must not
/// quietly stop closing menus that are still there.
#[test]
fn an_ordinary_item_still_closes_its_menu() {
    let doc: Rc<RefCell<dyn DomDocument>> = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    // `RenderScope` holds only a `Weak`, so the strong handle has to outlive
    // it or every `create_element` panics with "Document dropped".
    let mut scope = RenderScope::new(doc.clone(), body);
    let _doc = doc;

    let menu_scope = Scope::new();
    let opened = menu_scope.run(|| Signal::new(true));
    let close_id = register_menu_close_signal(opened);
    let menu_root = scope.create_element("div");
    menu_root.set_attribute(MENU_CLOSE_ID_ATTR, &close_id.to_string());

    let item = DropdownMenuItem {
        onclick: Some(rinch_core::Callback::new(|| {})),
        ..Default::default()
    };
    let node = item.render(&mut scope, &[]);
    menu_root.append_child(&node);

    let rid: usize = node.get_attribute("data-rid").unwrap().parse().unwrap();
    dispatch_event(EventHandlerId(rid));

    assert_eq!(opened.try_get(), Some(false), "the menu closed");
    menu_scope.dispose();
    unregister_menu_close_signal(close_id);
}

/// Issue #714: an item built *after* the menu's own render — not merely
/// appended, but rendered late, the way a `show_dom`/`if` branch nested in
/// the dropdown renders its content — must still close the menu it was
/// built inside of.
///
/// The old thread-local lookup resolved `get_menu_close_signal()` at
/// `DropdownMenuItem::render` time. The menu's own `render` (simulated
/// here by stamping `MENU_CLOSE_ID_ATTR` on `menu_root` and then, as the
/// old code did, leaving no thread-local set) has already "returned" by
/// the time this item renders, so the old lookup found `None` and the
/// click ran the item's `onclick` without ever touching `opened`. The new
/// lookup is resolved from inside the click handler against the live DOM,
/// so it does not matter that `item` was built after `menu_root`.
#[test]
fn an_item_rendered_after_the_menu_still_closes_it() {
    let doc: Rc<RefCell<dyn DomDocument>> = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let _doc = doc;

    // Stand in for the menu container's own render, complete and
    // returned, exactly as the old thread-local would have been cleared
    // by then.
    let opened = Signal::new(true);
    let close_id = register_menu_close_signal(opened);
    let menu_root = scope.create_element("div");
    menu_root.set_attribute(MENU_CLOSE_ID_ATTR, &close_id.to_string());
    scope.body_handle().append_child(&menu_root);

    // The item renders strictly afterwards — the `show_dom`/`if` shape —
    // and is only now appended under the already-rendered menu root.
    let item = DropdownMenuItem {
        onclick: Some(rinch_core::Callback::new(|| {})),
        ..Default::default()
    };
    let node = item.render(&mut scope, &[]);
    menu_root.append_child(&node);

    let rid: usize = node.get_attribute("data-rid").unwrap().parse().unwrap();
    dispatch_event(EventHandlerId(rid));

    assert_eq!(
        opened.try_get(),
        Some(false),
        "an item rendered after the menu must still be able to close it"
    );
    unregister_menu_close_signal(close_id);
}
