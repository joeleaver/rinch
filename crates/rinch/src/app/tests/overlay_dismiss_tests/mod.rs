//! Escape, outside clicks and auto-close, driven through the real event path
//! (issue #474).
//!
//! `close_on_escape`, `Popover::close_on_click_outside` and
//! `Notification::auto_close` were declared, documented and read by nothing.
//! These are what say the wiring is *right*; `rinch-components`'
//! `no_dead_props` only says a field is read somewhere.
//!
//! **Why here and not in `rinch-components`.** That crate's own harness mounts
//! into `MockDomDocument`, which has no CSS engine and no keyboard dispatch, so
//! it can see that an element exists and nothing about what a key does to it.
//! `RinchApp::doc` is `pub(crate)`, so a fixture that delivers a real
//! `PlatformEvent` and then reads the tree has to live inside this crate.
//!
//! **Escape goes in as a `KeyDown` *and* a `KeyUp`**, the way a keyboard
//! delivers it. Both reach `dispatch_keyboard_event`, and only the press may
//! dismiss — a release that also dismissed would close two nested overlays per
//! keystroke, and every count here would read `2`.
//!
//! **"Unmounted" means the component's `RenderScope` was disposed**, which is
//! what `show_dom` does to an `if` branch that stops matching. The nesting
//! fixtures therefore build the inner overlay in a child scope they hold, so
//! they can dispose exactly it.

use super::*;
use std::cell::Cell;

use rinch_components::{Modal, Notification, Popover, PopoverDropdown, PopoverTarget};
use rinch_core::events::dismiss_handler_count;
use rinch_core::{Callback, Component, Signal};

const VIEWPORT: (f32, f32) = (800.0, 600.0);

/// Mount `build`'s tree under the real theme **and** component stylesheets, so
/// a backdrop's `position`, `z-index` and `display` are the ones the shipped
/// sheet gives it.
fn mount(build: impl FnOnce(&mut RenderScope) -> NodeHandle + 'static) -> RinchApp {
    let mut app = RinchApp::new(build);
    app.mount_component(VIEWPORT.0, VIEWPORT.1);
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.load_css(&rinch_theme::generate_theme_css(
            &rinch_theme::Theme::default(),
        ));
        d.load_css(&rinch_components::generate_component_css());
        d.recompute_all_styles_full();
    }
    app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
    // An overlay open at mount parks its focus move, which these fixtures
    // never applied; since #2731 the first key would (before it is routed), so
    // it is dropped to keep the focus where each fixture puts it
    // (`trap_focus_tests::settle`).
    let _ = rinch_core::take_pending_focus_steps(app.doc_key(), true);
    app
}

/// A counter a component's `onclose` bumps.
fn recorder() -> (Rc<Cell<usize>>, Callback) {
    let hits: Rc<Cell<usize>> = Rc::new(Cell::new(0));
    let h = hits.clone();
    (hits, Callback::new(move || h.set(h.get() + 1)))
}

fn reactive(sig: Signal<bool>) -> Rc<dyn Fn() -> bool> {
    Rc::new(move || sig.get())
}

/// One Escape keystroke: press and release, as a keyboard delivers it.
fn escape(app: &mut RinchApp) {
    app.handle_event(
        PlatformEvent::KeyDown {
            key: KeyCode::Escape,
            logical_key: None,
            text: None,
            modifiers: Modifiers::default(),
            repeat: KeyRepeat::Unknown,
        },
        (800, 600),
        1.0,
    );
    app.handle_event(
        PlatformEvent::KeyUp {
            key: KeyCode::Escape,
            logical_key: None,
            modifiers: Modifiers::default(),
        },
        (800, 600),
        1.0,
    );
}

fn tap(app: &mut RinchApp, x: f32, y: f32) {
    app.handle_event(
        PlatformEvent::MouseDown {
            x,
            y,
            button: MouseButton::Left,
        },
        (800, 600),
        1.0,
    );
    app.handle_event(
        PlatformEvent::MouseUp {
            x,
            y,
            button: MouseButton::Left,
        },
        (800, 600),
        1.0,
    );
}

/// The one node carrying `class`, by name rather than by append order.
fn find_by_class(app: &RinchApp, class: &str) -> u64 {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    d.tree
        .nodes
        .iter()
        .find(|(_, n)| {
            n.attributes()
                .get("class")
                .is_some_and(|c| c.split_whitespace().any(|one| one == class))
        })
        .map(|(id, _)| id)
        .unwrap_or_else(|| panic!("no node carries the class {class}"))
}

fn centre(app: &RinchApp, node_id: u64) -> (f32, f32) {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    let n = d.tree.get(node_id).expect("node still in the tree");
    assert!(
        n.layout.width > 0.0 && n.layout.height > 0.0,
        "node {node_id} has no box to aim at: {:?}",
        n.layout
    );
    let (x, y, w, h) = painted_element_box(&d.tree, node_id);
    (x + w / 2.0, y + h / 2.0)
}

// ── 1. Escape, the ordinary case ─────────────────────────────────────────────

/// The whole of `close_on_escape`, and its off switch beside it.
///
/// The off half is not decoration: without it the test passes against a fix
/// that ignores the prop and dismisses unconditionally, which is a different
/// bug with the same headline.
#[test]
fn escape_closes_an_open_modal_and_close_on_escape_false_leaves_the_key_alone() {
    for (close_on_escape, expected) in [(true, 1), (false, 0)] {
        let open = Signal::new(true);
        let (closes, onclose) = recorder();
        let mut app = mount(move |scope: &mut RenderScope| {
            Modal {
                opened_fn: Some(reactive(open)),
                close_on_escape,
                onclose: Some(onclose),
                ..Default::default()
            }
            .render(scope, &[])
        });

        escape(&mut app);
        assert_eq!(
            closes.get(),
            expected,
            "close_on_escape: {close_on_escape} should have closed {expected} time(s)"
        );
    }
}

/// A press dismisses; the release that follows it must not dismiss again.
///
/// `KeyUp` reaches `dispatch_keyboard_event` too. Drop the `is_down` gate and
/// one keystroke closes two nested overlays.
#[test]
fn a_release_does_not_dismiss() {
    let open = Signal::new(true);
    let (closes, onclose) = recorder();
    let mut app = mount(move |scope: &mut RenderScope| {
        Modal {
            opened_fn: Some(reactive(open)),
            onclose: Some(onclose),
            ..Default::default()
        }
        .render(scope, &[])
    });

    app.handle_event(
        PlatformEvent::KeyUp {
            key: KeyCode::Escape,
            logical_key: None,
            modifiers: Modifiers::default(),
        },
        (800, 600),
        1.0,
    );
    assert_eq!(closes.get(), 0, "a bare release must dismiss nothing");

    escape(&mut app);
    assert_eq!(closes.get(), 1, "a whole keystroke dismisses exactly once");
}

/// **The open check is at dispatch, not at registration.**
///
/// `Modal::render` runs once and `opened_fn` only toggles a class, so a closed
/// modal stays mounted. A handler armed "because it was open at mount" would
/// swallow Escape for the rest of the session; one armed only when open at
/// mount would never fire for a modal that starts closed — which is every
/// modal. Both mutants die here, because the fixture starts **closed**.
#[test]
fn a_closed_but_mounted_modal_leaves_escape_to_the_app_and_answers_it_once_opened() {
    let open = Signal::new(false);
    let (closes, onclose) = recorder();
    let mut app = mount(move |scope: &mut RenderScope| {
        Modal {
            opened_fn: Some(reactive(open)),
            onclose: Some(onclose),
            ..Default::default()
        }
        .render(scope, &[])
    });

    escape(&mut app);
    assert_eq!(closes.get(), 0, "a closed modal must not swallow Escape");

    open.set(true);
    escape(&mut app);
    assert_eq!(closes.get(), 1, "and answers it once it is open");

    open.set(false);
    escape(&mut app);
    assert_eq!(closes.get(), 1, "and stops again when it closes");
}

/// Escape must reach the modal while an `<input>` *inside* it holds the
/// keyboard — the ordinary shape of a dialog with a form in it.
///
/// This is why the dismiss stack is dispatched from inside
/// `dispatch_keyboard_event`, which the desktop runtime calls in step 1, ahead
/// of the focus arbiter. Move it after the arbiter and the input's claim wins
/// and nothing closes.
#[test]
fn escape_closes_the_modal_while_an_input_inside_it_holds_focus() {
    let open = Signal::new(true);
    let (closes, onclose) = recorder();
    let field: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let field_in = field.clone();

    let mut app = mount(move |scope: &mut RenderScope| {
        let input = scope.create_element("input");
        input.set_attribute("type", "text");
        input.set_attribute("style", "width: 200px; height: 30px");
        // A live `data-oninput`, as every real text field has: it is what makes
        // the text engine claim the press, so the precondition below is a
        // focused *editor* rather than a bare tab stop.
        let oninput = scope.register_input_handler(|_: String| {});
        input.set_attribute("data-oninput", &oninput.0.to_string());
        field_in.set(Some(input.node_id().0));
        Modal {
            opened_fn: Some(reactive(open)),
            // Off, so the click that focuses the field cannot be answered by
            // the overlay instead and leave the assertion ambiguous.
            close_on_click_outside: false,
            onclose: Some(onclose),
            ..Default::default()
        }
        .render(scope, &[input])
    });

    let id = field.get().expect("the input's node id");
    let (x, y) = centre(&app, id);
    tap(&mut app, x, y);
    assert_eq!(
        app.focus_target,
        FocusTarget::Input(id),
        "precondition: the field owns the keyboard"
    );

    escape(&mut app);
    assert_eq!(closes.get(), 1, "Escape reached the modal, not the field");
}

/// `Drawer` and `Popover` carry the same prop and must answer the same key.
///
/// They share `arm_close_on_escape` with `Modal`, and a test that only covered
/// `Modal` is exactly how a shared helper comes to be called from two of three
/// call sites. Each is checked with the prop on and off.
#[test]
fn drawer_and_popover_answer_escape_too_and_honour_their_own_off_switch() {
    for close_on_escape in [true, false] {
        let expected = usize::from(close_on_escape);

        let open = Signal::new(true);
        let (closes, onclose) = recorder();
        let mut drawer = mount(move |scope: &mut RenderScope| {
            rinch_components::Drawer {
                opened_fn: Some(reactive(open)),
                close_on_escape,
                onclose: Some(onclose),
                ..Default::default()
            }
            .render(scope, &[])
        });
        escape(&mut drawer);
        assert_eq!(
            closes.get(),
            expected,
            "Drawer with close_on_escape: {close_on_escape}"
        );
        drop(drawer);

        let open = Signal::new(true);
        let (closes, onclose) = recorder();
        let mut popover = mount(move |scope: &mut RenderScope| {
            Popover {
                opened_fn: Some(reactive(open)),
                close_on_escape,
                onclose: Some(onclose),
                ..Default::default()
            }
            .render(scope, &[])
        });
        escape(&mut popover);
        assert_eq!(
            closes.get(),
            expected,
            "Popover with close_on_escape: {close_on_escape}"
        );
    }
}

/// An overlay with no `onclose` has nowhere to send the request, so it must
/// leave Escape alone rather than register a handler that swallows it and does
/// nothing. `Popover` is the one that makes this concrete: it had no close
/// callback at all until #474.
#[test]
fn an_overlay_with_no_onclose_does_not_swallow_escape() {
    let open = Signal::new(true);
    let mut app = mount(move |scope: &mut RenderScope| {
        Popover {
            opened_fn: Some(reactive(open)),
            ..Default::default()
        }
        .render(scope, &[])
    });
    escape(&mut app);
    assert_eq!(
        dismiss_handler_count(),
        0,
        "nothing to invoke, so nothing is registered"
    );
}

// ── 2. Nesting ───────────────────────────────────────────────────────────────

/// Two modals, the inner one in a child scope the test can dispose.
struct Nested {
    app: RinchApp,
    outer_closes: Rc<Cell<usize>>,
    inner_closes: Rc<Cell<usize>>,
    inner_scope: Rc<RefCell<Option<RenderScope>>>,
    inner_root: Rc<Cell<Option<u64>>>,
}

impl Nested {
    fn mount(outer_open: Signal<bool>, inner_open: Signal<bool>) -> Self {
        let (outer_closes, outer_cb) = recorder();
        let (inner_closes, inner_cb) = recorder();
        let inner_scope: Rc<RefCell<Option<RenderScope>>> = Rc::new(RefCell::new(None));
        let inner_root: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
        let scope_in = inner_scope.clone();
        let root_in = inner_root.clone();

        let app = mount(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");

            let outer = Modal {
                opened_fn: Some(reactive(outer_open)),
                onclose: Some(outer_cb),
                ..Default::default()
            }
            .render(scope, &[]);
            root.append_child(&outer);

            // The inner modal in a scope of its own — what `show_dom` gives an
            // `if` branch, and the only way to unmount one overlay and not the
            // other.
            let doc = scope.doc_weak().upgrade().expect("document alive");
            let mut child = RenderScope::new(doc, root.node_id());
            let inner = {
                let _owner = child.push_owner();
                Modal {
                    opened_fn: Some(reactive(inner_open)),
                    onclose: Some(inner_cb),
                    ..Default::default()
                }
                .render(&mut child, &[])
            };
            root_in.set(Some(inner.node_id().0));
            root.append_child(&inner);
            *scope_in.borrow_mut() = Some(child);

            root
        });

        Self {
            app,
            outer_closes,
            inner_closes,
            inner_scope,
            inner_root,
        }
    }

    /// Unmount the inner modal: dispose its scope and take its subtree out of
    /// the document, which is what `show_dom` does to a branch that stops
    /// matching.
    fn unmount_inner(&mut self) {
        let id = self.inner_root.get().expect("the inner modal's root");
        {
            let doc = self.app.doc.as_ref().unwrap();
            doc.borrow_mut().remove_node(rinch_core::dom::NodeId(id));
        }
        let scope = self.inner_scope.borrow_mut().take().expect("mounted once");
        scope.dispose();
        self.app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
    }
}

/// The innermost open overlay takes Escape, and the one beneath it does not
/// also close. LIFO, not broadcast.
#[test]
fn nested_modals_close_innermost_first() {
    let outer_open = Signal::new(true);
    let inner_open = Signal::new(true);
    let mut n = Nested::mount(outer_open, inner_open);

    escape(&mut n.app);
    assert_eq!(n.inner_closes.get(), 1, "the inner modal took the key");
    assert_eq!(
        n.outer_closes.get(),
        0,
        "and the outer one must not close with it"
    );

    // The app answers by closing the inner modal. The next Escape falls through
    // it — it is still mounted — to the outer one.
    inner_open.set(false);
    escape(&mut n.app);
    assert_eq!(n.inner_closes.get(), 1);
    assert_eq!(n.outer_closes.get(), 1, "the key falls through when closed");
}

/// **The fixture the single-slot interceptor fails.**
///
/// `set_keyboard_interceptor` is one slot per document: the inner modal's
/// registration replaces the outer's, and its cleanup *removes* the slot rather
/// than restoring what it displaced — so once an inner modal has been shown and
/// unmounted, the outer one's Escape is dead for the rest of the session.
///
/// The inner modal is still **open** when it unmounts, which is the stronger
/// spelling: a stack that only skipped *closed* handlers would still be
/// blocked by this one.
#[test]
fn after_the_inner_modal_unmounts_the_outer_still_answers_escape() {
    let outer_open = Signal::new(true);
    let inner_open = Signal::new(true);
    let mut n = Nested::mount(outer_open, inner_open);

    let before = dismiss_handler_count();
    assert_eq!(before, 2, "precondition: both modals are on the stack");

    n.unmount_inner();
    assert_eq!(
        dismiss_handler_count(),
        1,
        "unmounting releases the inner modal's handler eagerly — without this \
         the stack keeps a dead entry the scan has to walk past"
    );

    escape(&mut n.app);
    assert_eq!(
        n.outer_closes.get(),
        1,
        "the outer modal's Escape must survive the inner one's whole lifetime"
    );
    assert_eq!(
        n.inner_closes.get(),
        0,
        "and the unmounted modal's callback must never run"
    );
}

/// **Issue #803.** An overlay *written inside* another takes Escape first.
///
/// `Modal { Popover { … } }` renders the popover before the modal (a component
/// renders after its children), so the popover's entry sits **below** the
/// modal's on the stack and plain LIFO closed the whole dialog when the user
/// pressed Escape at the popover. Both are open, so the assertions name which
/// one closed — "an overlay closed" passes against the bug. Then the popover
/// closes and the same key reaches the modal (the positive control), and
/// `Drawer` is checked the same way as the outer overlay.
#[test]
fn a_popover_written_inside_a_modal_or_drawer_takes_escape_before_it_803() {
    for outer_is_drawer in [false, true] {
        let outer_open = Signal::new(true);
        let pop_open = Signal::new(true);
        let (outer_closes, outer_cb) = recorder();
        let (pop_closes, pop_cb) = recorder();
        let mut app = mount(move |scope: &mut RenderScope| {
            let pop = Popover {
                opened_fn: Some(reactive(pop_open)),
                onclose: Some(pop_cb),
                ..Default::default()
            }
            .render(scope, &[]);
            if outer_is_drawer {
                rinch_components::Drawer {
                    opened_fn: Some(reactive(outer_open)),
                    onclose: Some(outer_cb),
                    ..Default::default()
                }
                .render(scope, &[pop])
            } else {
                Modal {
                    opened_fn: Some(reactive(outer_open)),
                    onclose: Some(outer_cb),
                    ..Default::default()
                }
                .render(scope, &[pop])
            }
        });
        let what = if outer_is_drawer { "Drawer" } else { "Modal" };

        escape(&mut app);
        assert_eq!(
            pop_closes.get(),
            1,
            "{what}: the popover inside took Escape"
        );
        assert_eq!(
            outer_closes.get(),
            0,
            "{what}: and the overlay around it stayed"
        );

        pop_open.set(false);
        escape(&mut app);
        assert_eq!(pop_closes.get(), 1);
        assert_eq!(outer_closes.get(), 1, "{what}: the next Escape closes it");
    }
}

// ── 3. Two documents on one thread ───────────────────────────────────────────

/// #134/#139: two `RinchApp`s on one thread share every thread-local here.
/// One document's Escape must not close the other's modal.
#[test]
fn one_documents_escape_does_not_close_another_documents_modal() {
    let a_open = Signal::new(true);
    let b_open = Signal::new(true);
    let (a_closes, a_cb) = recorder();
    let (b_closes, b_cb) = recorder();

    let mut app_a = mount(move |scope: &mut RenderScope| {
        Modal {
            opened_fn: Some(reactive(a_open)),
            onclose: Some(a_cb),
            ..Default::default()
        }
        .render(scope, &[])
    });
    let mut app_b = mount(move |scope: &mut RenderScope| {
        Modal {
            opened_fn: Some(reactive(b_open)),
            onclose: Some(b_cb),
            ..Default::default()
        }
        .render(scope, &[])
    });
    assert_eq!(dismiss_handler_count(), 2, "one entry per document");

    escape(&mut app_b);
    assert_eq!(b_closes.get(), 1, "B's Escape closes B's modal");
    assert_eq!(
        a_closes.get(),
        0,
        "B's Escape must not reach A's modal — B was mounted last, so a stack \
         with no document check would close A's on the way past"
    );

    escape(&mut app_a);
    assert_eq!(a_closes.get(), 1, "A's own Escape still works");
}

// ── 4. Precedence that already existed ───────────────────────────────────────

/// A drag in progress eats Escape before anything else sees it, and that is
/// correct — cancelling the drag is what the user means. Pinned so nobody
/// "fixes" the dismiss stack into taking it.
#[test]
fn a_drag_in_progress_still_takes_escape_before_the_dismiss_stack() {
    let open = Signal::new(true);
    let (closes, onclose) = recorder();
    let row: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let row_in = row.clone();

    // The handle lives *inside* the modal. An open modal's root is a
    // full-viewport `position: fixed` box at z-index 200, so a draggable
    // sibling of it is not somewhere a press can land.
    let mut app = mount(move |scope: &mut RenderScope| {
        let handle = scope.create_element("div");
        handle.set_attribute("style", "width: 200px; height: 40px");
        handle.set_attribute("draggable", "true");
        row_in.set(Some(handle.node_id().0));

        Modal {
            opened_fn: Some(reactive(open)),
            close_on_click_outside: false,
            onclose: Some(onclose),
            ..Default::default()
        }
        .render(scope, &[handle])
    });

    let (x, y) = centre(&app, row.get().expect("the drag handle"));
    app.handle_event(
        PlatformEvent::MouseDown {
            x,
            y,
            button: MouseButton::Left,
        },
        (800, 600),
        1.0,
    );

    escape(&mut app);
    assert_eq!(
        closes.get(),
        0,
        "the pending drag consumed Escape, as it did before the dismiss stack"
    );

    // And with nothing dragging, the very same keystroke closes the modal —
    // the positive control that says the fixture is not simply inert.
    escape(&mut app);
    assert_eq!(closes.get(), 1);
}

// ── 4b. A native <select> inside an overlay: `select_in_overlay.rs`
mod select_in_overlay;
// ── 5. Popover: outside presses: `popover_outside_press.rs`
mod popover_outside_press;
// ── 6. Notification auto-close: `auto_close.rs`
mod auto_close;
