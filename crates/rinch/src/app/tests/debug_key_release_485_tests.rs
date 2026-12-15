//! Issue #485: the debug/MCP input channel could only inject
//! `PlatformEvent::KeyDown` — there was no way to send a release at all.
//!
//! The issue named two consequences. (1) a release-aware app (a
//! document-level interceptor or a registered node's `on_key`, issue
//! #337) had no way to be exercised over MCP at all, since no release
//! ever arrived — this is the live bug the fix addresses. (2)
//! `node_activation_held` — the Enter/Space latch a focused
//! `FocusTarget::Node` arms on the way down and clears only on a
//! matching `KeyUp` (issue #228) or a backend reporting
//! `KeyRepeat::Unknown` — was *also* said to be stranded forever by a
//! debug `key_press`. That no longer reproduces: #463 (PR #796, merged
//! after #485 was filed) made every debug-synthesized press report
//! `KeyRepeat::Fresh`, which `press_is_fresh` treats as unconditionally
//! fresh regardless of the latch — so a second bare `key_press` of the
//! same node already activated again before this fix. See the test
//! below for the probe that confirmed this against a pristine checkout
//! of the debug commands (now `app/debug_keyboard.rs`).
//!
//! The fix (`app/debug_keyboard.rs`): `key_press` now synthesizes a matching `KeyUp` right after its
//! `KeyDown` (one physical keystroke, like `Click` is press+release for
//! the mouse — harmless for the activation latch, as above, and what
//! makes a release-aware consumer finally observable over MCP), and
//! `key_down`/`key_up` are new primitives for holding a key across other
//! commands — mirroring `mouse_down`/`mouse_up`.

use super::*;
use crate::focus_registry::{FocusEntry, register_focus_target};
use rinch_core::events::KeyEventData;
use std::cell::{Cell, RefCell};

/// A focused, focusable `<div>` that counts how many times it is
/// activated (Enter/Space through `FocusTarget::Node`), plus the node's
/// id for the caller to focus it.
fn activation_counting_app() -> (RinchApp, Rc<Cell<usize>>, u64) {
    let clicks: Rc<Cell<usize>> = Rc::new(Cell::new(0));
    let clicks_in = clicks.clone();
    let id: Rc<Cell<u64>> = Rc::new(Cell::new(0));
    let id_in = id.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let div = scope.create_element("div");
        div.set_attribute("style", "width: 200px; height: 40px");
        div.set_attribute("tabindex", "0");
        let rid = scope.register_handler({
            let clicks = clicks_in.clone();
            move || clicks.set(clicks.get() + 1)
        });
        div.set_attribute("data-rid", &rid.0.to_string());
        id_in.set(div.node_id().0);
        root.append_child(&div);
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let node_id = id.get();
    app.set_focus_target(FocusTarget::Node(node_id));
    (app, clicks, node_id)
}

fn key_press(app: &mut RinchApp, key: &str) -> DebugResult {
    let mut actions = Vec::new();
    app.execute_debug_command(
        DebugCommandKind::KeyPress {
            key: key.to_string(),
            shift: false,
            ctrl: false,
            alt: false,
            modifiers: Vec::new(),
        },
        &mut actions,
        1.0,
        (800, 600),
    )
}

fn key_down(app: &mut RinchApp, key: &str) -> DebugResult {
    let mut actions = Vec::new();
    app.execute_debug_command(
        DebugCommandKind::KeyDown {
            key: key.to_string(),
            shift: false,
            ctrl: false,
            alt: false,
            modifiers: Vec::new(),
        },
        &mut actions,
        1.0,
        (800, 600),
    )
}

fn key_up(app: &mut RinchApp, key: &str) -> DebugResult {
    let mut actions = Vec::new();
    app.execute_debug_command(
        DebugCommandKind::KeyUp {
            key: key.to_string(),
            shift: false,
            ctrl: false,
            alt: false,
            modifiers: Vec::new(),
        },
        &mut actions,
        1.0,
        (800, 600),
    )
}

/// A focused, focusable `<div>` whose registered `on_key` records every
/// `KeyEventData` it is offered (consuming none), plus the sink to read
/// them back from.
fn key_recording_app() -> (RinchApp, Rc<RefCell<Vec<KeyEventData>>>) {
    let seen: Rc<RefCell<Vec<KeyEventData>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = seen.clone();
    let id: Rc<Cell<u64>> = Rc::new(Cell::new(0));
    let id_in = id.clone();

    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let div = scope.create_element("div");
        div.set_attribute("style", "width: 200px; height: 40px");
        div.set_attribute("tabindex", "0");
        let sink = sink.clone();
        register_focus_target(
            &div,
            FocusEntry::new().on_key(move |k| {
                sink.borrow_mut().push(k.clone());
                false
            }),
        );
        id_in.set(div.node_id().0);
        root.append_child(&div);
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    app.set_focus_target(FocusTarget::Node(id.get()));
    (app, seen)
}

/// Issue #485 point 2's claim — that `key_press` leaves
/// `node_activation_held` armed forever because MCP never sends a
/// `KeyUp` — no longer reproduces as filed: #463 (PR #796, merged after
/// #485 was filed) already made every debug-synthesized `KeyDown` report
/// `KeyRepeat::Fresh`, and `press_is_fresh` treats `Fresh` as
/// unconditionally fresh regardless of the latch
/// (`event_dispatch.rs::press_is_fresh`) — so a second bare `key_press`
/// of Enter already activated again before this fix. This is now a
/// regression guard, not the bug's reproduction: it protects the real
/// fix below (`key_press` sending a matching `KeyUp`) from accidentally
/// breaking repeated activation some other way.
///
/// Mutant this kills: `dispatch_debug_key_down` reporting
/// `KeyRepeat::Unknown` instead of `Fresh` while still never releasing —
/// `clicks` would stay at `1` after the second press.
#[test]
fn a_second_debug_key_press_activates_a_focused_node_again() {
    let (mut app, clicks, _id) = activation_counting_app();

    key_press(&mut app, "Enter");
    assert_eq!(clicks.get(), 1, "the first press must activate once");

    key_press(&mut app, "Enter");
    assert_eq!(
        clicks.get(),
        2,
        "the latch must have cleared, so the second press activates again"
    );
}

/// `key_down` alone (with no `key_up`) must not itself dispatch a
/// release — this is the fixed-point control for the pairing tests
/// below: it proves `key_down` is genuinely half of a pair and not
/// `key_press` under another name.
///
/// Mutant this kills: a `key_down` arm that (wrongly) also dispatches a
/// matching `KeyUp` the way `key_press` does — `seen.len()` after the
/// bare `key_down` would be `2`, not `1`.
#[test]
fn key_down_alone_sends_no_release() {
    let (mut app, seen) = key_recording_app();

    key_down(&mut app, "w");

    let seen = seen.borrow();
    assert_eq!(
        seen.len(),
        1,
        "key_down alone must send only a Down: {seen:?}"
    );
    assert!(seen[0].is_down());
}

/// Issue #485, point 1: a release-aware consumer — here, a registered
/// node's `on_key` (issue #337) — can now be exercised over the debug
/// channel at all. `key_press` must deliver exactly one `Down` and one
/// `Up`, pairing by the same `key` string (as a real press/release do).
///
/// Mutant this kills: the `KeyUp` the `KeyPress` arm sends spelling a
/// different `key` than the `KeyDown` did (e.g. forgetting the shared
/// `named_logical_key` resolution) — `seen[1].key` would not equal
/// `seen[0].key`, breaking exactly the pairing a "is this key still held"
/// consumer relies on.
#[test]
fn a_debug_key_press_delivers_a_down_and_a_matching_up_to_a_registered_on_key() {
    let (mut app, seen) = key_recording_app();

    key_press(&mut app, "w");

    let seen = seen.borrow();
    assert_eq!(
        seen.len(),
        2,
        "one press, one release must reach the registered node: {seen:?}"
    );
    assert!(seen[0].is_down(), "{:?}", seen[0]);
    assert!(seen[1].is_up(), "{:?}", seen[1]);
    assert_eq!(
        seen[0].key, seen[1].key,
        "a release must spell the same key string as its press"
    );
}

/// `key_down`/`key_up` as two independent commands, released well after
/// the press — the shape a held key (a game's "W" movement) needs and
/// `key_press` cannot provide.
#[test]
fn key_down_and_a_later_key_up_deliver_one_down_and_one_up() {
    let (mut app, seen) = key_recording_app();

    key_down(&mut app, "w");
    {
        let seen = seen.borrow();
        assert_eq!(seen.len(), 1, "key_down alone: {seen:?}");
        assert!(seen[0].is_down());
    }

    key_up(&mut app, "w");
    let seen = seen.borrow();
    assert_eq!(seen.len(), 2, "key_down then key_up: {seen:?}");
    assert!(seen[1].is_up(), "{:?}", seen[1]);
    assert_eq!(seen[0].key, seen[1].key);
}

/// `key_up` of an unknown key name fails loud, like `key_press`/`key_down`
/// already do (issue #151) — a silent no-op would be indistinguishable
/// from a dead key.
#[test]
fn key_up_of_an_unknown_key_name_errors() {
    let mut app = RinchApp::new(|scope| scope.create_element("div"));
    let result = key_up(&mut app, "NotAKey");
    match result {
        DebugResult::Error { message } => {
            assert!(message.contains("NotAKey"), "{message}");
        }
        other => panic!("expected an error, got {other:?}"),
    }
}
