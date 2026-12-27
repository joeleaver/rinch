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
