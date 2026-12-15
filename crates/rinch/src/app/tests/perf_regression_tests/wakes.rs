//! A wake whose work changed nothing asks for no frame (#2608).

use super::helpers::{ROW_CSS, click};
use crate::app::tests::perf_expect::*;
use crate::app::*;
use rinch_core::Signal;
use rinch_dom::perf::{Counter::*, FrameStats};

// ── A wake whose work changed nothing (#2608) ──────────────────────────────

/// What reads the signal [`mount_signal_reader`] mounts.
#[derive(Clone, Copy, Debug)]
enum SignalReader {
    /// Nothing subscribes to it.
    Nobody,
    /// An effect reads it and writes nothing.
    IdleEffect,
    /// A memo reads it and answers the same value for 0 and 1 (a tenth of it);
    /// an effect reads the memo.
    ConstantMemo,
    /// The positive control: a text node shows it.
    Text,
    /// The second: an effect selects the first two characters of the focused
    /// `.field` when it changes.
    Selection,
}

/// A page of fixed text and a `Signal<u32>` read as `reader` says.
fn mount_signal_reader(reader: SignalReader) -> (RinchApp, Signal<u32>) {
    let signal = Signal::new(0_u32);
    let app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute(
            "style",
            "font-family: sans-serif; font-size: 14px; line-height: 20px;",
        );
        let fixed = scope.create_text("a fixed text");
        root.append_child(&fixed);
        match reader {
            SignalReader::Nobody => {}
            SignalReader::IdleEffect => {
                rinch_core::Effect::new(move || {
                    let _ = signal.get();
                });
            }
            SignalReader::ConstantMemo => {
                let constant = rinch_core::Memo::new(move || signal.get() / 10);
                rinch_core::Effect::new(move || {
                    let _ = constant.get();
                });
            }
            SignalReader::Text => {
                let shown = scope.create_element("div");
                let text = scope.create_text("0");
                shown.append_child(&text);
                root.append_child(&shown);
                rinch_core::Effect::new(move || {
                    text.set_text(&signal.get().to_string());
                });
            }
            SignalReader::Selection => {
                let style = scope.create_element("style");
                let css = scope.create_text(ROW_CSS);
                style.append_child(&css);
                root.append_child(&style);
                let input = scope.create_element("input");
                input.set_attribute("class", "field");
                input.set_attribute("value", "typed");
                let on_input = rinch_core::events::register_input_handler(
                    rinch_core::events::InputCallback::new(|_| {}),
                );
                input.set_attribute("data-oninput", &on_input.0.to_string());
                root.append_child(&input);
                let field = input.clone();
                rinch_core::Effect::new(move || {
                    if signal.get() > 0 {
                        field.set_selection_range(
                            0,
                            2,
                            rinch_core::dom::SelectionDirection::Forward,
                        );
                    }
                });
            }
        }
        root
    });
    (app, signal)
}

/// One wake of the desktop loop that runs `work` as its queued main-thread
/// work, the way `RinchRuntime::proxy_wake_up` runs a cross-thread
/// `Signal::send` (a queued callback that writes the signal on this thread):
/// the drain, the `ReRender` it queued, the wake's redraw decision
/// ([`RinchApp::wake_wants_frame`]), then the loop's `AboutToWait`, and the
/// frame if anything asked for one. Answers whether a frame was asked for, and
/// the frame's counters (a turn's, when none was).
fn wake(app: &mut RinchApp, work: impl FnOnce()) -> (bool, FrameStats) {
    work();
    let mut asked = app
        .handle_event(PlatformEvent::UserEvent(UserEvent::ReRender), SIZE, 1.0)
        .contains(&AppAction::RequestRedraw);
    asked |= app.wake_wants_frame(false);
    asked |= about_to_wait(app);
    let stats = if asked {
        paint(app)
    } else {
        app.end_perf_frame().expect("mounted")
    };
    (asked, stats)
}

/// Issue #2608: a signal written by a wake's work (a `Signal::send` from
/// another thread) asked for a frame whether or not anything in the document
/// changed, and the frame presented the cached one again — about 9.3 M
/// instructions on the software renderer, a Vulkan present on the GPU one.
/// Nobody reading the signal, an effect that writes nothing and a memo whose
/// value did not change now cost the effect runs and no frame.
///
/// Positive controls: the same wake with a text node showing the signal asks
/// for the frame and repaints the text, and one whose effect moves a focused
/// field's selection asks for it too.
#[test]
fn a_signal_that_changes_nothing_on_screen_asks_for_no_frame() {
    for (reader, baseline) in [
        (SignalReader::Nobody, &[(SignalNotifies, 1)][..]),
        (
            SignalReader::IdleEffect,
            &[(SignalNotifies, 1), (EffectRuns, 1)][..],
        ),
        (SignalReader::ConstantMemo, &[(SignalNotifies, 1)][..]),
    ] {
        let (mut app, signal) = mount_signal_reader(reader);
        let (asked, frame) = wake(&mut app, || signal.set(1));
        expect_frame(&format!("{reader:?}"), &frame, baseline);
        assert!(
            !asked,
            "{reader:?}: a wake that changed nothing asked for a frame"
        );
    }

    let (mut app, signal) = mount_signal_reader(SignalReader::Text);
    let (asked, frame) = wake(&mut app, || signal.set(1));
    assert!(asked, "the text showing the signal asked for no frame");
    assert_eq!(frame.get(PaintFrames), 1, "{frame:?}");
    assert_eq!(frame.get(PaintCachedFrames), 0, "{frame:?}");

    // A selection, applied after the `ReRender`'s resolve.
    let (mut app, signal) = mount_signal_reader(SignalReader::Selection);
    interaction(&mut app, |app| click(app, 310.0, 310.0));
    assert!(
        matches!(app.focus_target, FocusTarget::Input(_)),
        "precondition: the input holds the keyboard"
    );
    settle(&mut app);
    let (asked, frame) = wake(&mut app, || signal.set(1));
    assert!(asked, "the selection the signal moved asked for no frame");
    assert_eq!(frame.get(PaintFrames), 1, "{frame:?}");
    assert_eq!(frame.get(PaintCachedFrames), 0, "{frame:?}");
}

/// A redraw the platform asks for — a Wayland configure (winit asks for one on
/// every configure, which KWin sends when it activates the window: #2608's
/// "startup" frame), an expose, a surface to draw again — is served whatever
/// the wake before it decided: the shell's `RedrawRequested` arm paints and
/// presents unconditionally, here from the cached frame.
#[test]
fn a_platform_redraw_after_a_wake_that_changed_nothing_presents_the_cached_frame() {
    let (mut app, signal) = mount_signal_reader(SignalReader::IdleEffect);
    let (asked, _) = wake(&mut app, || signal.set(1));
    assert!(!asked);
    // `RedrawRequested`: `ShellWindow::paint_software` with nothing pending.
    let frame = paint(&mut app);
    expect_frame("platform redraw", &frame, &[(PaintCachedFrames, 1)]);
}

/// The wake's decision itself, each half alone (#2608). In the scenarios above
/// the `ReRender`'s resolve and the `AboutToWait` after it ask for the frame
/// too, so neither half is seen alone there.
#[test]
fn a_wake_wants_a_frame_for_paint_or_layout_left_pending_and_not_for_a_signal() {
    let (mut app, signal) = mount_signal_reader(SignalReader::IdleEffect);
    signal.set(1);
    assert!(
        !app.wake_wants_frame(false),
        "a written signal with nothing on screen to show for it"
    );

    // Paint-only: the scene marked dirty, nothing to lay out.
    app.request_repaint();
    assert!(
        !app.has_pending_layout(),
        "precondition: nothing to lay out"
    );
    assert!(app.wake_wants_frame(false), "a scene marked dirty");
    paint(&mut app);

    // A DOM write not yet laid out, the scene not yet marked.
    let held = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot = held.clone();
    let mut app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        *slot.borrow_mut() = Some(root.clone());
        root
    });
    held.borrow()
        .as_ref()
        .unwrap()
        .set_attribute("class", "written");
    assert!(
        !app.scene_dirty,
        "precondition: the scene is not yet marked"
    );
    assert!(app.wake_wants_frame(false), "a DOM write to lay out");
    paint(&mut app);

    // Layout owed with no node dirty: what a system font rescan leaves.
    app.doc
        .as_ref()
        .unwrap()
        .borrow_mut()
        .tree
        .invalidation
        .layout_dirty = true;
    assert!(!app.has_dirty_nodes(), "precondition: no node is dirty");
    assert!(
        app.wake_wants_frame(false),
        "a layout owed with no node dirty"
    );
    app.doc
        .as_ref()
        .unwrap()
        .borrow_mut()
        .tree
        .invalidation
        .layout_dirty = false;

    // Work another thread sent the app (#328) asks on its own.
    assert!(!app.wake_wants_frame(false), "precondition: settled");
    assert!(app.wake_wants_frame(true), "deferred work ran");
}

/// #2608 review: a window other than the main one is sent no `ReRender`, so a
/// `set_selection_range` its effect queued is applied in that window's own
/// `AboutToWait`, after the wake decided (nothing was pending then: the request
/// was only queued). Applying it asks for the frame that draws it; before,
/// only the wake's "a signal changed" did.
#[test]
fn a_selection_applied_in_about_to_wait_asks_for_its_frame() {
    let (mut app, signal) = mount_signal_reader(SignalReader::Selection);
    interaction(&mut app, |app| click(app, 310.0, 310.0));
    assert!(
        matches!(app.focus_target, FocusTarget::Input(_)),
        "precondition: the input holds the keyboard"
    );
    settle(&mut app);
    signal.set(1);
    assert!(
        !app.wake_wants_frame(false),
        "precondition: the wake sees only a queued request"
    );
    assert!(
        about_to_wait(&mut app),
        "the selection AboutToWait applied asked for no frame"
    );
    let frame = paint(&mut app);
    assert_eq!(frame.get(PaintFrames), 1, "{frame:?}");
    assert_eq!(frame.get(PaintCachedFrames), 0, "{frame:?}");
}
