use super::*;
use rinch_core::reactive::{Scope, Signal};
use std::cell::Cell;

fn activate(item: &MenuItem) {
    let cb = item.activation().expect("a toggle item always activates");
    invoke_menu_callback(&cb, item.callback_owner.as_ref(), item.callback_frame);
}

/// Activating a checkbox flips its signal, and does so *before* the
/// item's own `on_click` runs, which therefore reads the new state.
/// Sampled from `true` as well as `false`, so a mutant that only sets
/// (`set(true)`) instead of flipping fails the second half.
#[test]
fn a_checkbox_flips_its_signal_before_on_click_runs() {
    let on = Signal::new(false);
    let seen = Rc::new(Cell::new(None));
    let s = seen.clone();
    let item = MenuItem::checkbox("Mute", on).on_click(move || s.set(Some(on.get())));
    assert_eq!(item.checked(), Some(false));
    activate(&item);
    assert!(on.get());
    assert_eq!(seen.get(), Some(true), "on_click saw the new state");
    assert_eq!(item.checked(), Some(true));
    activate(&item);
    assert!(!on.get(), "a second activation unchecks it");
    assert_eq!(seen.get(), Some(false));
}

/// A radio option writes its value; the option already selected stays
/// selected when activated again (a flip would deselect it).
#[test]
fn a_radio_option_selects_its_value_and_stays_selected() {
    let model = Signal::new("small".to_string());
    let small = MenuItem::radio("Small", model, "small".to_string());
    let large = MenuItem::radio("Large", model, "large".to_string());
    assert_eq!(
        (small.checked(), large.checked()),
        (Some(true), Some(false))
    );
    activate(&large);
    assert_eq!(model.get(), "large");
    assert_eq!(
        (small.checked(), large.checked()),
        (Some(false), Some(true))
    );
    activate(&large);
    assert_eq!(model.get(), "large", "re-selecting keeps the selection");
    // An app write moves the mark.
    model.set("small".into());
    assert_eq!(
        (small.checked(), large.checked()),
        (Some(true), Some(false))
    );
    assert_eq!(MenuItem::new("plain").checked(), None);
}

/// The #183 rule reaches a toggle: a checkbox built in a component whose
/// scope has gone (and freed its signal) neither runs nor panics, and its
/// reader answers "unknown" instead of reading a freed signal.
#[test]
fn a_checkbox_whose_component_unmounted_does_nothing() {
    let scope = Scope::new();
    let item = scope.run(|| MenuItem::checkbox("Mute", Signal::new(false)));
    scope.dispose();
    let cb = item.activation().unwrap();
    assert!(
        !invoke_menu_callback(&cb, item.callback_owner.as_ref(), item.callback_frame),
        "a dead owner's item does not run"
    );
    let toggle = item.toggle.as_ref().unwrap();
    assert_eq!(
        (toggle.is_on)(),
        None,
        "the reader does not read a freed signal"
    );
    // Even invoked directly, the toggle checks before it writes.
    (toggle.activate)();
}

/// A registration's watcher runs on every write of what it reads, and
/// stops the moment the registration drops — so a replaced menu stops
/// pushing marks into widgets that are gone.
#[test]
fn a_watcher_lives_exactly_as_long_as_its_registration() {
    let on = Signal::new(false);
    let runs = Rc::new(Cell::new(0));
    let mut registration = MenuRegistration::default();
    let r = runs.clone();
    registration.watch(move || {
        on.get();
        r.set(r.get() + 1);
    });
    assert_eq!(registration.watch_count(), 1);
    assert_eq!(runs.get(), 1, "a watcher runs once on creation");
    on.set(true);
    assert_eq!(runs.get(), 2, "and again on a write");
    drop(registration);
    on.set(false);
    assert_eq!(runs.get(), 2, "not after its registration dropped");
}

/// A registration with watchers dropped from a `thread_local!` at thread
/// exit, after the reactive runtime's own locals are gone, must not panic
/// in the TLS destructor (which aborts the whole process). Found live: the
/// tray-only example keeps its `TrayIcon` in a `thread_local!`, the
/// documented place for one. The holder's key is created first, so it is
/// destroyed last; the dispose context is created after it, by a dispose.
#[test]
fn a_registration_dropped_at_thread_exit_does_not_abort() {
    std::thread::spawn(|| {
        thread_local! {
            static HOLD: RefCell<Option<MenuRegistration>> = const { RefCell::new(None) };
        }
        HOLD.with(|_| ());
        let on = Signal::new(false);
        let mut registration = MenuRegistration::default();
        registration.watch(move || {
            on.get();
        });
        // First dispose on this thread: its context is created now, after
        // `HOLD`, and so destroyed before it.
        Scope::new().dispose();
        HOLD.with(|h| *h.borrow_mut() = Some(registration));
    })
    .join()
    .expect("the thread ends cleanly");
}

/// A chord on a checkbox toggles it, like a click (the DOM bar's chords go
/// through `register_menu_shortcuts`).
#[test]
fn a_checkbox_chord_toggles_it() {
    let on = Signal::new(false);
    let menu = Menu::new().item(MenuItem::checkbox("Mute", on).shortcut("Ctrl+M"));
    let _chords = register_menu_shortcuts(&[("Edit", &menu)]);
    assert!(match_shortcut_code(true, false, false, false, "KeyM", None));
    assert!(on.get());
}

/// muda: a checkbox is a `CheckMenuItem` whose mark follows the signal on
/// an app write, and goes back to the signal's state when muda's own click
/// handling flipped it (an already-selected radio option clicked again).
#[cfg(feature = "native-menus")]
#[test]
fn a_muda_item_runs_under_the_document_and_root_it_was_made_in() {
    // Issue #1032 (review of #1663, F2): `build_muda_item` registers the
    // item's own frame, not the builder's. Made in root 9 / document 7,
    // built in root 3 / document 5, clicked from root 4 / document 2.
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
    let (muda_menu, _registration) = {
        let _root = push_context_root(3);
        let _doc = push_dispatching_doc(5);
        build_muda_menu(menu)
    };
    let ids: Vec<String> = muda_menu
        .items()
        .into_iter()
        .filter_map(|k| match k {
            muda::MenuItemKind::MenuItem(m) => Some(m.id().0.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(ids.len(), 1, "control: one plain item");
    {
        let _root = push_context_root(4);
        let _doc = push_dispatching_doc(2);
        assert!(dispatch_menu_event(&ids[0]));
    }
    assert_eq!(*seen.borrow(), [(9, Some(7))]);
}

#[cfg(feature = "native-menus")]
#[test]
fn a_muda_check_item_follows_its_signal() {
    let on = Signal::new(true);
    let model = Signal::new(1u8);
    let menu = Menu::new()
        .item(MenuItem::checkbox("Mute", on))
        .item(MenuItem::radio("One", model, 1))
        .item(MenuItem::radio("Two", model, 2));
    let (muda_menu, registration) = build_muda_menu(menu);
    let checks: Vec<muda::CheckMenuItem> = muda_menu
        .items()
        .into_iter()
        .filter_map(|k| match k {
            muda::MenuItemKind::Check(c) => Some(c),
            _ => None,
        })
        .collect();
    assert_eq!(checks.len(), 3, "every toggle item is a check item");
    let marks = || checks.iter().map(|c| c.is_checked()).collect::<Vec<_>>();
    assert_eq!(
        marks(),
        [true, true, false],
        "built with the signals' state"
    );

    on.set(false);
    model.set(2);
    assert_eq!(
        marks(),
        [false, false, true],
        "an app write moves the marks"
    );

    // muda unchecks a selected check item when it is clicked; the
    // dispatch that follows writes the same value back, which re-asserts.
    checks[2].set_checked(false);
    assert!(dispatch_menu_event(&checks[2].id().0));
    assert_eq!(model.get(), 2);
    assert!(checks[2].is_checked(), "the selected option stays marked");

    drop(registration);
    on.set(true);
    assert!(
        !checks[0].is_checked(),
        "a released menu is no longer synced"
    );
}
