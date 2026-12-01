use super::*;

/// Issue #377 (3): ksni never activates a disabled item, so an id minted and
/// a callback registered for one can never be dispatched — a permanent
/// registry entry holding the closure's captures alive for the life of the
/// tray. The muda side returns early for a disabled item
/// (`build_muda_item`); the ksni side must too, at every depth.
///
/// Three enabled and three disabled items, one of each in a submenu, so a
/// fix that skips only top-level disabled items still fails.
#[test]
fn a_disabled_ksni_item_registers_no_callback() {
    let before = crate::menu::callback_count();
    let menu = Menu::new()
        .item(MenuItem::new("on-a").on_click(|| {}))
        .item(MenuItem::new("off-a").enabled(false).on_click(|| {}))
        .item(MenuItem::new("off-b").enabled(false).on_click(|| {}))
        .separator()
        .item(MenuItem::new("on-b").on_click(|| {}))
        .submenu(
            "sub",
            Menu::new()
                .item(MenuItem::new("on-c").on_click(|| {}))
                .item(MenuItem::new("off-c").enabled(false).on_click(|| {})),
        );

    let (entries, registration, _) = convert_menu_to_ksni_entries(menu);

    let mut ids = Vec::new();
    registered_ids(&entries, &mut ids);
    assert_eq!(
        ids.len(),
        3,
        "only the three enabled items get an id: {ids:?}"
    );
    assert_eq!(
        crate::menu::callback_count() - before,
        3,
        "only the three enabled items register a callback"
    );

    // The disabled entries are still rendered, greyed out.
    fn disabled_labels(entries: &[KsniMenuEntry], out: &mut Vec<String>) {
        for entry in entries {
            match entry {
                KsniMenuEntry::Item {
                    label,
                    enabled: false,
                    menu_id,
                    ..
                } => {
                    assert!(menu_id.is_none(), "disabled `{label}` carries an id");
                    out.push(label.clone());
                }
                KsniMenuEntry::Submenu { entries, .. } => disabled_labels(entries, out),
                _ => {}
            }
        }
    }
    let mut off = Vec::new();
    disabled_labels(&entries, &mut off);
    assert_eq!(off, ["off-a", "off-b", "off-c"]);

    drop(registration);
    assert_eq!(crate::menu::callback_count(), before);
}

/// Issue #1520: adjacent radio options of one group are one ksni
/// `RadioGroup` with the selected index; a checkbox is a `Checkmark`; an
/// option of another group starts a group of its own.
#[test]
fn ksni_draws_checkboxes_and_radio_groups() {
    use rinch_core::reactive::Signal;
    let size = Signal::new(2u8);
    let other = Signal::new(true);
    let (entries, _registration, _) = convert_menu_to_ksni_entries(
        Menu::new()
            .item(MenuItem::checkbox("Mute", Signal::new(true)))
            .item(MenuItem::radio("S", size, 1))
            .item(MenuItem::radio("M", size, 2))
            .item(MenuItem::radio("L", size, 3))
            .item(MenuItem::radio("Yes", other, true)),
    );
    let items = build_ksni_menu(&entries);
    assert_eq!(
        items.len(),
        3,
        "checkbox, one group of three, one group of one"
    );
    match &items[0] {
        ksni::MenuItem::Checkmark(c) => assert!(c.checked),
        _ => panic!("the checkbox is a Checkmark"),
    }
    match &items[1] {
        ksni::MenuItem::RadioGroup(g) => {
            assert_eq!(g.options.len(), 3);
            assert_eq!(g.selected, 1, "M is selected");
        }
        _ => panic!("the run is a RadioGroup"),
    }
    match &items[2] {
        ksni::MenuItem::RadioGroup(g) => assert_eq!((g.options.len(), g.selected), (1, 0)),
        _ => panic!("another group's option is a RadioGroup of its own"),
    }
}

/// Issue #1032 (review of #1663, F2): the ksni conversion registers each
/// item with the frame it was made in, not the one current where the tray
/// is built. Made in root 9 / document 7, built in root 3 / document 5,
/// clicked from root 4 / document 2.
#[test]
fn a_ksni_item_runs_under_the_document_and_root_it_was_made_in() {
    use rinch_core::{
        current_context_root, current_dispatching_doc, push_context_root, push_dispatching_doc,
    };
    type Seen = Rc<RefCell<Vec<(u64, Option<u64>)>>>;
    let seen: Seen = Rc::default();
    let s = seen.clone();
    let menu = {
        let _root = push_context_root(9);
        let _doc = push_dispatching_doc(7);
        Menu::new().item(MenuItem::new("Item").on_click(move || {
            s.borrow_mut()
                .push((current_context_root(), current_dispatching_doc()))
        }))
    };
    let (entries, _registration, _toggles) = {
        let _root = push_context_root(3);
        let _doc = push_dispatching_doc(5);
        convert_menu_to_ksni_entries(menu)
    };
    let mut ids = Vec::new();
    registered_ids(&entries, &mut ids);
    assert_eq!(ids.len(), 1, "control: the item was registered");
    {
        let _root = push_context_root(4);
        let _doc = push_dispatching_doc(2);
        assert!(crate::menu::dispatch_menu_event(&ids[0]));
    }
    assert_eq!(*seen.borrow(), [(9, Some(7))]);
}

// ── review-1527 fixtures ────────────────────────────────────────────
fn first_toggle(entries: &[KsniMenuEntry]) -> (Option<String>, KsniToggle) {
    for e in entries {
        if let KsniMenuEntry::Item {
            menu_id,
            toggle: Some(t),
            ..
        } = e
        {
            return (menu_id.clone(), t.clone());
        }
    }
    panic!("no toggle in {entries:?}");
}

/// A checkbox whose own on_click replaces the menu (with the same item):
/// no borrow panic, the new menu is built with the flipped state, the old
/// callbacks are released and nothing more is queued.
#[test]
fn review_1527_set_menu_from_its_own_checkbox_callback() {
    use rinch_core::reactive::Signal;
    let before = crate::menu::callback_count();
    let (tray, rx) = tray_with_probe();
    let tray = Rc::new(tray);
    let on = Signal::new(false);
    fn menu(on: rinch_core::reactive::Signal<bool>, tray: std::rc::Weak<TrayIcon>) -> Menu {
        Menu::new().item(MenuItem::checkbox("Mute", on).on_click(move || {
            if let Some(t) = tray.upgrade() {
                t.set_menu(Some(menu(on, Rc::downgrade(&t))));
            }
        }))
    }
    tray.set_menu(Some(menu(on, Rc::downgrade(&tray))));
    let (id, t0) = first_toggle(&next(&rx).menu.unwrap());
    assert!(!t0.checked);
    assert_eq!(crate::menu::callback_count(), before + 1);
    assert!(crate::menu::dispatch_menu_event(&id.unwrap()));
    assert!(on.get());
    let p = next(&rx);
    let (id2, t1) = first_toggle(p.menu.as_ref().expect("the replacement menu"));
    assert!(t1.checked, "rebuilt with the flipped state");
    assert!(p.checks.is_empty(), "{:?}", p.checks);
    assert_eq!(
        crate::menu::callback_count(),
        before + 1,
        "old callback released"
    );
    assert!(
        rx.recv_timeout(std::time::Duration::from_millis(200))
            .is_err()
    );
    // A second round trip through the new menu.
    assert!(crate::menu::dispatch_menu_event(&id2.unwrap()));
    assert!(!on.get());
    let (_, t2) = first_toggle(&next(&rx).menu.unwrap());
    assert!(!t2.checked);
    drop(tray);
    assert_eq!(crate::menu::callback_count(), before);
}

/// Radio groups are keyed by the signal's slot id **and generation**: a
/// freed group's options next to a live group that reused its slot stay a
/// group of their own (they merged when the key was the slot id alone).
#[test]
fn review_1527_radio_group_key_survives_slot_reuse() {
    use rinch_core::reactive::{Scope, Signal};
    let scope = Scope::new();
    let stale = scope.run(|| {
        let a = Signal::new(1u8);
        (MenuItem::radio("A1", a, 1), MenuItem::radio("A2", a, 2))
    });
    scope.dispose();
    let b = Signal::new(1u8);
    let (entries, _r, _) = convert_menu_to_ksni_entries(
        Menu::new()
            .item(stale.0)
            .item(stale.1)
            .item(MenuItem::radio("B1", b, 1))
            .item(MenuItem::radio("B2", b, 2)),
    );
    let items = build_ksni_menu(&entries);
    assert_eq!(items.len(), 2, "two groups, not one");
}
