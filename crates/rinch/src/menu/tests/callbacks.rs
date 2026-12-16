//! Callback lifetime: owners, dispatch and the registration token.

use super::*;

/// The lifetime half.
///
/// This test used to be
/// `a_menu_callback_registered_in_a_scope_is_removed_when_the_scope_disposes`
/// and asserted that disposal *removed* the entry, through
/// `install_scoped_entry`. That mechanism is gone: it reclaimed by the
/// **building** scope, so a component assembling a menu out of other
/// components' items disabled all of them when it unmounted (see
/// [`a_builder_unmounting_does_not_kill_another_components_live_item`]), and
/// it appended a cleanup per item per rebuild. The pair that replaced it is
/// what this asserts: the dispatch check makes a dead callback inert
/// immediately, and the token reclaims the memory when it drops.
#[test]
fn a_dead_menu_callback_is_inert_at_dispatch_and_released_by_its_token() {
    let base = callback_count();
    let (fired, cb) = probe();

    // Registered from inside the scope, as the original did: here the
    // creating and building scopes coincide, which is the case the removed
    // mechanism handled and the one it was easiest to mistake for general.
    let mut registration = MenuRegistration::default();
    let scope = Scope::new();
    scope.run(|| {
        registration.register_callback(
            "scoped-dispatched",
            cb,
            current_owner(),
            CallbackFrame::current(),
        );
        registration.register_callback(
            "scoped-untouched",
            Rc::new(|| {}),
            current_owner(),
            CallbackFrame::current(),
        );
    });
    assert_eq!(callback_count(), base + 2);

    scope.dispose();
    assert_eq!(
        callback_count(),
        base + 2,
        "disposal alone reclaims nothing now — that is the token's job"
    );

    assert!(
        !dispatch_menu_event("scoped-dispatched"),
        "a disposed component's callback must not run"
    );
    assert_eq!(fired.get(), 0);

    drop(registration);
    assert_eq!(
        callback_count(),
        base,
        "dropping the token releases the build, dispatched or not"
    );
}

/// The contract every in-tree menu depends on: `App::menu` builds the
/// bar from `main`, before the event loop, with no ambient owner, and
/// `examples/ui-zoo-desktop` deliberately creates its signals there "so menu
/// callbacks can reference them". Requiring an owner would break it.
#[test]
fn a_menu_callback_registered_from_main_survives_and_still_dispatches() {
    let (fired, cb) = probe();
    register_callback("main-1", cb);

    Scope::new().dispose();

    dispatch_menu_event("main-1");
    assert_eq!(
        fired.get(),
        1,
        "an ownerless registration keeps app lifetime"
    );
}

/// The issue's second recorded asymmetry: menu callbacks bypass
/// `register_handler`, so they pushed no creation-time owner, and a
/// `Signal::new` inside one landed at app lifetime instead of belonging to
/// the menu's component.
#[test]
fn a_menu_callback_runs_with_its_registering_component_as_ambient_owner() {
    let scope = Scope::new();
    let before = scope.owned_counts().signals;

    scope.run(|| {
        register_callback(
            "owner-1",
            Rc::new(|| {
                let _ = Signal::new(7u32);
            }),
        )
    });
    dispatch_menu_event("owner-1");

    assert_eq!(
        scope.owned_counts().signals,
        before + 1,
        "a Signal created inside a menu callback belongs to the menu's component"
    );
    scope.dispose();
}

/// The mirror image: an app-lifetime callback must not inherit whatever
/// scope the dispatch happens to be nested inside. The owner stack is not an
/// ancestor chain, so that scope is unrelated — and disposing it would free
/// a signal the app-lifetime callback still holds.
#[test]
fn an_ownerless_menu_callback_does_not_allocate_into_the_dispatching_scope() {
    register_callback(
        "ownerless-1",
        Rc::new(|| {
            let _ = Signal::new(1u32);
        }),
    );

    let host = Scope::new();
    let before = host.owned_counts().signals;
    host.run(|| dispatch_menu_event("ownerless-1"));

    assert_eq!(
        host.owned_counts().signals,
        before,
        "an app-lifetime callback must not hand its state to whatever scope dispatched it"
    );
    host.dispose();
}

/// `dispatch_menu_event` used to hold the registry's `borrow()` across the
/// callback, so a callback that rebuilt a menu panicked with
/// `BorrowMutError`.
#[test]
fn a_menu_callback_may_rebuild_the_menu_from_inside_its_own_dispatch() {
    register_callback(
        "rebuild-1",
        Rc::new(|| {
            register_callback("rebuild-2", Rc::new(|| {}));
        }),
    );

    dispatch_menu_event("rebuild-1");

    assert!(
        MENU_CALLBACKS.with(|map| map.borrow().contains_key("rebuild-2")),
        "a callback must be able to rebuild the menu it was dispatched from"
    );
}

/// The same defect one level up: `match_shortcut` held the shortcut list's
/// `borrow()` across `dispatch_menu_event`.
#[test]
fn a_shortcut_callback_may_register_a_shortcut_from_inside_its_own_dispatch() {
    register_callback(
        "chord-1",
        Rc::new(|| {
            register_shortcut("Ctrl+Shift+K", "chord-2");
        }),
    );
    register_shortcut("Ctrl+Shift+J", "chord-1");

    assert!(match_shortcut_code(true, false, false, true, "KeyJ", None));
}

/// `MENU_SHORTCUTS` leaks identically to `MENU_CALLBACKS` — the issue names
/// only the latter. A chord left behind keeps matching, and `match_shortcut`
/// returning `true` swallows the key into a callback that is no longer
/// there; the list also has to shrink, or matching goes linear in menus ever
/// built.
///
/// This was
/// `a_shortcut_registered_in_a_scope_stops_matching_when_the_scope_disposes`
/// and asserted the list shrank on the registering scope's disposal, through
/// the same scope-tied removal as its callback twin, and is rewritten for
/// the same reason — see
/// [`a_dead_menu_callback_is_inert_at_dispatch_and_released_by_its_token`].
/// Two mechanisms carry the contract instead: a chord whose item is dead
/// falls through and the prune takes that item's chords with it, and the
/// token releases whatever chords its build still holds.
#[test]
fn a_dead_chord_falls_through_and_the_token_releases_the_builds_chords() {
    let callbacks = callback_count();
    let shortcuts = shortcut_count();

    let mut registration = MenuRegistration::default();
    let scope = Scope::new();
    let owner = scope.run(current_owner);
    registration.register_callback("sc-1", Rc::new(|| {}), owner, CallbackFrame::current());
    registration.register_shortcut("Ctrl+Alt+Y", "sc-1");
    registration.register_shortcut("Ctrl+Alt+P", "sc-no-callback");
    assert_eq!(shortcut_count(), shortcuts + 2);

    scope.dispose();
    assert!(
        !match_shortcut_code(true, false, true, false, "KeyY", None),
        "a disposed component's chord must fall through"
    );
    assert_eq!(
        shortcut_count(),
        shortcuts + 1,
        "and the prune takes the dead item's chords out with it"
    );

    drop(registration);
    assert_eq!(
        shortcut_count(),
        shortcuts,
        "the token releases the rest, so matching does not go O(menus ever built)"
    );
    assert_eq!(callback_count(), callbacks);
}

/// `match_shortcut`'s answer is what makes the runtime swallow the key, so
/// it must mean "a callback ran". A chord whose id has no callback — an item
/// given a `shortcut` but no `on_click` — used to eat that key combination
/// for the life of the app.
#[test]
fn a_chord_that_fires_nothing_falls_through_instead_of_swallowing_the_key() {
    register_shortcut("Ctrl+Alt+U", "no-callback-here");

    assert!(
        !match_shortcut_code(true, false, true, false, "KeyU", None),
        "nothing ran, so the keystroke belongs to the app"
    );
}

/// Only the *first* matching chord used to be tried, and it consumed the key
/// whatever happened. A dead duplicate registered earlier would therefore
/// shadow a live one — silently, and for one keystroke every time the dead
/// entry was re-created.
#[test]
fn a_dead_chord_does_not_shadow_a_live_duplicate_registered_after_it() {
    let (fired, cb) = probe();

    let dead = Scope::new();
    let owner = dead.run(current_owner);
    register_callback_owned(
        "shadow-dead",
        Rc::new(|| {}),
        owner,
        CallbackFrame::current(),
    );
    register_shortcut("Ctrl+Alt+I", "shadow-dead");

    register_callback("shadow-live", cb);
    register_shortcut("Ctrl+Alt+I", "shadow-live");

    dead.dispose();

    assert!(match_shortcut_code(true, false, true, false, "KeyI", None));
    assert_eq!(
        fired.get(),
        1,
        "the live chord must fire on the first press, not the second"
    );
}

/// Menu ids come from two sources and nothing guarantees they are distinct,
/// so removal is by `Rc` identity: an earlier unmount must not reclaim an id
/// a later component has since taken over.
#[test]
fn a_later_registration_at_the_same_id_survives_the_earlier_scopes_disposal() {
    let (first_fired, first_cb) = probe();
    let (second_fired, second_cb) = probe();

    let first = Scope::new();
    first.run(|| register_callback("dup-1", first_cb));
    let second = Scope::new();
    second.run(|| register_callback("dup-1", second_cb));

    first.dispose();
    dispatch_menu_event("dup-1");

    assert_eq!(first_fired.get(), 0);
    assert_eq!(
        second_fired.get(),
        1,
        "an earlier unmount must not clobber a later registration at the same id"
    );
    second.dispose();
}

/// Ownership is per **item**, not per build. A component contributes an item
/// to a menu somebody else assembles; when that component unmounts its
/// signals are freed, and the item must stop firing even though the builder
/// is still very much alive. Recording the owner at build time would miss
/// exactly this, which is the shape that reintroduced the panic in PR2.
#[test]
fn the_owner_is_the_scope_that_created_the_callback_not_the_one_that_built_the_menu() {
    let base = callback_count();
    let (fired, cb) = probe();

    let creator = Scope::new();
    let owner = creator.run(current_owner);
    let builder = Scope::new();
    builder.run(|| {
        register_callback_owned("granular-1", cb, owner, CallbackFrame::current());
    });

    creator.dispose();
    dispatch_menu_event("granular-1");

    assert_eq!(
        fired.get(),
        0,
        "the component that created this callback is gone"
    );
    assert_eq!(
        callback_count(),
        base,
        "and the dead entry is pruned rather than re-checked forever"
    );
    builder.dispose();
}

/// The mirror image, and why *removal* must not be tied to the building
/// scope either.
///
/// Component X assembles a menu — or a tray — out of items contributed by
/// live components Y and Z, and hands the build's token to something that
/// outlives it: `main`, the [`MENU_BAR_REGISTRATION`] slot, a `TrayIcon`.
/// When X unmounts, the menu is still on screen and the token is still
/// alive, so Y's and Z's items must still fire. Reclaiming on X's disposal
/// instead disables every id X installed — including the ones it did not
/// create — permanently, and silently.
#[test]
fn a_builder_unmounting_does_not_kill_another_components_live_item() {
    let (y_fired, y_cb) = probe();
    let (z_fired, z_cb) = probe();

    let y = Scope::new();
    let y_owner = y.run(current_owner);
    let z = Scope::new();
    let z_owner = z.run(current_owner);

    // X builds; the token outlives X, as every real holder of one does.
    let mut registration = MenuRegistration::default();
    let builder = Scope::new();
    builder.run(|| {
        registration.register_callback("contrib-y", y_cb, y_owner, CallbackFrame::current());
        registration.register_callback("contrib-z", z_cb, z_owner, CallbackFrame::current());
    });

    builder.dispose();

    assert!(
        dispatch_menu_event("contrib-y"),
        "Y is still mounted and the build is still held"
    );
    assert!(dispatch_menu_event("contrib-z"));
    assert_eq!(y_fired.get(), 1);
    assert_eq!(
        z_fired.get(),
        1,
        "the builder unmounting must not silence a contributor that is still live"
    );

    y.dispose();
    z.dispose();
}

/// `MenuItem::on_click` is where the closure captures its signals, so that is
/// where the owner has to come from — not from wherever the `Menu` is later
/// assembled.
#[test]
fn on_click_records_the_scope_that_was_rendering_when_the_closure_was_made() {
    let scope = Scope::new();
    let item = scope.run(|| MenuItem::new("Save").on_click(|| {}));
    assert!(
        item.callback_owner
            .as_ref()
            .is_some_and(|owner| owner.is_alive())
    );

    scope.dispose();
    assert!(
        item.callback_owner.as_ref().is_some_and(|o| !o.is_alive()),
        "the item's owner dies with the component that created it"
    );

    let from_main = MenuItem::new("Quit").on_click(|| {});
    assert!(
        from_main.callback_owner.is_none(),
        "an item built from main has app lifetime"
    );
}

/// The leak half. `on_cleanup` cannot close it on its own: the in-tree menus
/// are built from `main`, with no scope to hang a cleanup on, so nothing
/// shrinks. The RAII token is what actually reclaims a build.
#[test]
fn dropping_a_builds_registration_returns_the_registry_to_its_baseline() {
    let callbacks = callback_count();
    let shortcuts = shortcut_count();

    {
        let mut registration = MenuRegistration::default();
        registration.register_callback("tok-1", Rc::new(|| {}), None, CallbackFrame::current());
        registration.register_callback("tok-2", Rc::new(|| {}), None, CallbackFrame::current());
        registration.register_shortcut("Ctrl+Alt+Q", "tok-1");
        assert_eq!(callback_count(), callbacks + 2);
        assert_eq!(shortcut_count(), shortcuts + 1);
    }

    assert_eq!(
        callback_count(),
        callbacks,
        "dropping the token releases it"
    );
    assert_eq!(shortcut_count(), shortcuts);
}

/// The ksni shape, which is the worst case: the tray mints a fresh
/// `ksni-{N}` id from a monotonic counter for every item on every build, so
/// a rebuilt tray never reuses a key and cannot overwrite its own previous
/// entries. Only releasing the previous build's token bounds it.
#[test]
fn rebuilding_a_menu_with_fresh_ids_does_not_grow_the_registry() {
    let base = callback_count();
    let mut live = None;

    for build in 0..5u32 {
        let mut registration = MenuRegistration::default();
        for item in 0..4u32 {
            registration.register_callback(
                &format!("ksni-{}", build * 4 + item),
                Rc::new(|| {}),
                None,
                CallbackFrame::current(),
            );
        }
        // Assigning drops the previous build's token, exactly as replacing a
        // `TrayIcon` does.
        live = Some(registration);
        assert_eq!(
            callback_count(),
            base + 4,
            "rebuild {build} must not accumulate"
        );
    }

    drop(live);
    assert_eq!(callback_count(), base);
}

/// A token must reclaim only what is still its own, for the same reason the
/// scope cleanup must: a later build may have taken the id over.
#[test]
fn dropping_a_token_leaves_an_id_a_later_build_has_taken_over() {
    let (first_fired, first_cb) = probe();
    let (second_fired, second_cb) = probe();

    let mut first = MenuRegistration::default();
    first.register_callback("shared-1", first_cb, None, CallbackFrame::current());
    let mut second = MenuRegistration::default();
    second.register_callback("shared-1", second_cb, None, CallbackFrame::current());

    drop(first);
    dispatch_menu_event("shared-1");

    assert_eq!(first_fired.get(), 0);
    assert_eq!(
        second_fired.get(),
        1,
        "the later build still owns the id it registered"
    );
}
