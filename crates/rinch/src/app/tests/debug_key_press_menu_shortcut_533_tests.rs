//! Issue #533: the real winit `WindowEvent::KeyboardInput` arm in
//! `shell/rinch_runtime/window_events.rs` checks menu shortcuts *before* ever building a
//! `PlatformEvent::KeyDown`, but the debug `KeyPress` command used to build
//! one directly and hand it to `handle_event`, entering the pipeline
//! downstream of that check. A debug-injected `key_press` for a registered
//! menu chord therefore never ran the menu's callback, whether or not the
//! app's real shortcut worked (the issue's own repro:
//! `key_press(key: "d", ctrl: true)` for a "Ctrl+D" menu item did nothing
//! through MCP while the same item fired correctly when clicked).
//!
//! `crate::menu::register_menu_shortcuts` is the platform-independent entry
//! point rinch-web's own keydown listener drives through
//! `match_shortcut_code` — no muda/winit/window needed — so these fixtures
//! exercise `execute_debug_command` directly with no live app or mount.

use super::*;
use crate::menu::{Menu, MenuItem, register_menu_shortcuts};
use std::cell::Cell;

fn counting_menu(shortcut: &str) -> (Rc<Cell<u32>>, crate::menu::MenuBarChords) {
    let fired = Rc::new(Cell::new(0));
    let fired_cb = fired.clone();
    let menu = Menu::new().item(
        MenuItem::new("Probe")
            .shortcut(shortcut)
            .on_click(move || fired_cb.set(fired_cb.get() + 1)),
    );
    let chords = register_menu_shortcuts(&[("Test", &menu)]);
    (fired, chords)
}

fn key_press(app: &mut RinchApp, key: &str, shift: bool, ctrl: bool, alt: bool) -> DebugResult {
    let mut actions = Vec::new();
    app.execute_debug_command(
        DebugCommandKind::KeyPress {
            key: key.to_string(),
            shift,
            ctrl,
            alt,
            modifiers: Vec::new(),
        },
        &mut actions,
        1.0,
        (800, 600),
    )
}

/// The bug itself, at the `execute_debug_command` level: a debug
/// `key_press` for a letter chord must fire the menu callback, not just
/// synthesize a `PlatformEvent::KeyDown` nothing is listening for.
///
/// Kills reverting the `KeyPress` arm to its pre-#533 shape (straight to
/// `handle_event`, no `match_shortcut_code` call): `fired` stays `0`.
#[test]
fn a_debug_key_press_fires_a_registered_letter_chord() {
    let (fired, _chords) = counting_menu("Ctrl+D");
    let mut app = RinchApp::new(|scope| scope.create_element("div"));
    key_press(&mut app, "d", false, true, false);
    assert_eq!(fired.get(), 1, "Ctrl+D must fire the menu callback once");
}

/// The issue's second repro: a non-letter chord (`Alt+ArrowRight`) must
/// also route through the matcher — pinned separately from the letter case
/// because #1170's layout-character branch only applies to `"Key*"` codes,
/// so this exercises `keyname_to_w3c_code`'s named-key arm instead of its
/// single-character one.
#[test]
fn a_debug_key_press_fires_a_registered_named_key_chord() {
    let (fired, _chords) = counting_menu("Alt+ArrowRight");
    let mut app = RinchApp::new(|scope| scope.create_element("div"));
    key_press(&mut app, "ArrowRight", false, false, true);
    assert_eq!(
        fired.get(),
        1,
        "Alt+ArrowRight must fire the menu callback once"
    );
}

/// A debug `key_press` with no matching chord still falls through to a
/// plain keystroke dispatch (unchanged behaviour) — not a universal
/// "shortcuts always win" regression. Fixed-point guard: without this, a
/// mutant that made `match_shortcut_code` (or the new `KeyPress` wiring)
/// unconditionally consume every press would pass the two tests above but
/// break ordinary typing.
#[test]
fn a_debug_key_press_with_no_matching_chord_still_dispatches_a_keydown() {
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
    app.set_focus_target(FocusTarget::Node(id.get()));

    key_press(&mut app, "Enter", false, false, false);
    assert_eq!(
        clicks.get(),
        1,
        "an unclaimed Enter must still activate the focused node"
    );
}

/// Issue #1169: a modifier-less chord yields to a focused text field, on
/// the debug path exactly as it does on a real keystroke — a `key_press`
/// of a bare letter chord with a text input focused must type the letter,
/// not fire the menu.
#[test]
fn a_debug_key_press_yields_a_bare_chord_to_a_focused_text_input() {
    let (fired, _chords) = counting_menu("N");
    let id: Rc<Cell<u64>> = Rc::new(Cell::new(0));
    let id_in = id.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let input = scope.create_element("input");
        input.set_attribute("value", "");
        id_in.set(input.node_id().0);
        root.append_child(&input);
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    app.set_focus_target(FocusTarget::Input(id.get()));

    key_press(&mut app, "n", false, false, false);
    assert_eq!(
        fired.get(),
        0,
        "a bare N must be the focused input's to type, not the menu's"
    );
}
