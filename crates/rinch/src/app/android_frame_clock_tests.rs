//! A bottom sheet opens on Android.
//!
//! The sheet idiom is three always-mounted boxes: a full-screen root whose
//! `pointer-events` flips, a scrim whose opacity fades in, and a panel
//! parked below the fold that slides up. Opening one is a style change and
//! nothing else — which means two of the three properties are transitioned,
//! and a transitioned property moves only when something turns the frame
//! clock.
//!
//! [`PlatformEvent::AboutToWait`] is that clock, and the Android shell did
//! not send it. So the tap flipped `pointer-events` — not animatable, so it
//! applied at once — while the scrim stayed at opacity 0 and the panel
//! stayed 700px below the window, for ever. The sheet was open, invisible,
//! and covering the screen: the tap that opened it did nothing visible, and
//! the next tap anywhere landed on its scrim and closed it again.
//!
//! The tap is spelled the way Android spells it — a `MouseDown` and a
//! `MouseUp` in one batch with nothing in between — because that is the
//! shape the fault was found in, on a phone, tapping a sort chip.

// `rsx!` writes absolute `rinch::` paths, and this *is* the rinch crate.
use super::*;
use crate as rinch;
use crate::shell::android_frame;
use rinch_core::Signal;
use rinch_macros::rsx;
use std::time::{Duration, Instant};

/// A portrait phone at 1x, so physical and layout pixels agree and the
/// numbers below are the ones a reader can check against the styles.
const PHYSICAL: (u32, u32) = (393, 852);
const SCALE: f64 = 1.0;
const VIEWPORT: (f32, f32) = (393.0, 852.0);

/// Far enough below the window that the tallest sheet is clear of it. In
/// pixels, not `100%`: the transition engine drops percentage translations
/// when it interpolates a transform, and a percentage slide snaps.
const PARKED_PX: f64 = 700.0;
const EASE: &str = "220ms cubic-bezier(0, 0, 0.2, 1)";
/// Long enough for the 220ms slide to finish, with room for a slow runner.
const SETTLE: Duration = Duration::from_millis(1500);

fn root_style(open: bool) -> String {
    let taps = if open { "auto" } else { "none" };
    format!(
        "position: absolute; left: 0; top: 0; right: 0; bottom: 0; \
             z-index: 40; pointer-events: {taps};"
    )
}

fn scrim_style(open: bool) -> String {
    let opacity = if open { "1" } else { "0" };
    format!(
        "position: absolute; left: 0; top: 0; right: 0; bottom: 0; \
             background: rgba(28, 25, 23, 0.38); opacity: {opacity}; \
             transition: opacity {EASE};"
    )
}

fn panel_style(open: bool) -> String {
    let y = if open { 0.0 } else { PARKED_PX };
    format!(
        "position: absolute; left: 0; right: 0; bottom: 0; height: 68%; \
             transform: translateY({y}px); transition: transform {EASE};"
    )
}

struct Sheet {
    app: RinchApp,
    trigger: u64,
    scrim: u64,
    panel: u64,
}

/// Mount the chip and the sheet it opens, inside the `overflow: hidden`
/// root a fixed-height app shell is built from.
fn mount() -> Sheet {
    let open = Signal::new(false);
    let mut app = RinchApp::new(move |__scope: &mut RenderScope| {
        rsx! {
            div {
                style: "position: relative; overflow: hidden; \
                        width: 393px; height: 852px;",

                div {
                    class: "trigger",
                    onclick: move || open.set(true),
                    style: "width: 120px; height: 32px;",
                }

                div {
                    style: {move || root_style(open.get())},
                    div {
                        class: "scrim",
                        style: {move || scrim_style(open.get())},
                    }
                    div {
                        class: "panel",
                        style: {move || panel_style(open.get())},
                    }
                }
            }
        }
    });
    app.mount_component(VIEWPORT.0, VIEWPORT.1);
    app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);

    let trigger = by_class(&app, "trigger");
    let scrim = by_class(&app, "scrim");
    let panel = by_class(&app, "panel");
    Sheet {
        app,
        trigger,
        scrim,
        panel,
    }
}

fn by_class(app: &RinchApp, class: &str) -> u64 {
    let doc = app.doc.as_ref().expect("document");
    let d = doc.borrow();
    d.tree
        .nodes
        .iter()
        .map(|(id, _)| id)
        .find(|&id| {
            d.tree
                .get(id)
                .and_then(|n| n.attributes().get("class"))
                .is_some_and(|c| c.split_whitespace().any(|c| c == class))
        })
        .unwrap_or_else(|| panic!("no node with class {class:?}"))
}

/// The panel's translateY, in pixels: `matrix[5]` is the `f` of the
/// `[a, b, c, d, e, f]` affine, which is the vertical translation.
fn panel_y(app: &RinchApp, panel: u64) -> f64 {
    let doc = app.doc.as_ref().expect("document");
    let d = doc.borrow();
    d.tree
        .get(panel)
        .expect("panel")
        .computed_style
        .transform
        .matrix[5]
}

/// The resolved `opacity` of a node, which for a transitioned or animated
/// one is the value the last tick sampled.
fn opacity_of(app: &RinchApp, node_id: u64) -> f32 {
    let doc = app.doc.as_ref().expect("document");
    let d = doc.borrow();
    d.tree.get(node_id).expect("node").computed_style.opacity
}

fn scrim_opacity(app: &RinchApp, scrim: u64) -> f32 {
    opacity_of(app, scrim)
}

fn centre(app: &RinchApp, node_id: u64) -> (f32, f32) {
    let doc = app.doc.as_ref().expect("document");
    let d = doc.borrow();
    let n = d.tree.get(node_id).expect("node still in the tree");
    let (x, y, x_w, y_h) = painted_element_box(&d.tree, node_id);
    assert!(
        n.layout.width > 0.0 && n.layout.height > 0.0,
        "node {node_id} has no box to aim at: {:?}",
        n.layout
    );
    (x + x_w / 2.0, y + y_h / 2.0)
}

/// One tap, spelled the way `TouchGesture` spells a still finger's lift:
/// a `MouseDown` and a `MouseUp` pushed into the *same* event batch.
fn tap(app: &mut RinchApp, x: f32, y: f32) {
    for event in [
        PlatformEvent::MouseDown {
            x,
            y,
            button: MouseButton::Left,
        },
        PlatformEvent::MouseUp {
            x,
            y,
            button: MouseButton::Left,
        },
    ] {
        app.handle_event(event, PHYSICAL, SCALE);
    }
}

/// What the Android loop does between polls, run until `done` or `SETTLE`
/// elapses. `resolve_and_repaint` is the half the loop always had; the
/// frame pump is the half it was missing.
///
/// Returns how many frames the shell would have presented. Presenting is
/// what clears `scene_dirty`, so the count is only meaningful if the test
/// clears it exactly where a present would — which is what the
/// `scene_dirty = false` below stands in for.
fn run_frames(app: &mut RinchApp, pump: bool, done: impl Fn(&RinchApp) -> bool) -> usize {
    let deadline = Instant::now() + SETTLE;
    let mut presented = 0;
    while Instant::now() < deadline {
        let (pending, paint) = if pump {
            let frame = android_frame::pump_frame(app, PHYSICAL, SCALE);
            (frame.pending_layout, frame.needs_paint)
        } else {
            (app.has_pending_layout(), false)
        };
        if pending {
            app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
        }
        if pending || paint {
            app.scene_dirty = false;
            presented += 1;
        }
        if done(app) {
            return presented;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    presented
}

/// The fault this module exists for: a tap on the chip opens the sheet, and
/// the sheet arrives on screen.
#[test]
fn a_tap_opens_the_sheet_and_the_frame_clock_slides_it_into_place() {
    let mut sheet = mount();
    assert_eq!(
        panel_y(&sheet.app, sheet.panel),
        PARKED_PX,
        "the sheet starts parked below the fold"
    );

    let (x, y) = centre(&sheet.app, sheet.trigger);
    tap(&mut sheet.app, x, y);

    // The tap alone does not move it: the style change *starts* the
    // transition, and a transition's first sample is its old value.
    assert_eq!(
        panel_y(&sheet.app, sheet.panel),
        PARKED_PX,
        "the tap starts the slide; it does not finish it"
    );

    let panel = sheet.panel;
    run_frames(&mut sheet.app, true, move |app| panel_y(app, panel) == 0.0);

    assert_eq!(
        panel_y(&sheet.app, sheet.panel),
        0.0,
        "the sheet must reach its open position — a sheet that never leaves \
             the fold is an invisible, pointer-active screen cover"
    );
    assert!(
        (scrim_opacity(&sheet.app, sheet.scrim) - 1.0).abs() < 0.01,
        "and the scrim must reach full opacity, got {}",
        scrim_opacity(&sheet.app, sheet.scrim)
    );
}

/// Why the loop turns the frame clock, kept as an executable statement
/// rather than a comment: take the pump away and the sheet never moves,
/// however many frames are painted and however long is waited.
#[test]
fn without_the_frame_clock_the_sheet_stays_parked_for_ever() {
    let mut sheet = mount();
    let (x, y) = centre(&sheet.app, sheet.trigger);
    tap(&mut sheet.app, x, y);

    run_frames(&mut sheet.app, false, |_| false);

    assert_eq!(
        panel_y(&sheet.app, sheet.panel),
        PARKED_PX,
        "with no clock the transition is sampled once, at its old value, \
             and stays there"
    );
    assert_eq!(
        scrim_opacity(&sheet.app, sheet.scrim),
        0.0,
        "and so does the scrim's opacity"
    );
}

/// The tick that *finishes* the slide has to be presented too — and on a
/// phone it is usually the only tick there is.
///
/// The first paint after the tap is not free: on the handset this was found
/// on it takes around 300ms, against a 220ms slide. So by the time the loop
/// comes back round, one tick completes the whole transition — and
/// `tick_transitions` answers "is anything *still* running", which on that
/// tick is no. Gate the repaint on that answer and the one frame that ever
/// had the sheet in it is the one frame that is dropped: the surface keeps
/// showing the parked sheet until something unrelated forces a present.
#[test]
fn the_tick_that_finishes_the_slide_asks_to_be_presented() {
    let mut sheet = mount();
    let (x, y) = centre(&sheet.app, sheet.trigger);
    tap(&mut sheet.app, x, y);

    // The frame the tap dirtied, presented — and the present is slow.
    let frame = android_frame::pump_frame(&mut sheet.app, PHYSICAL, SCALE);
    if frame.pending_layout {
        sheet.app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
    }
    sheet.app.scene_dirty = false;
    std::thread::sleep(Duration::from_millis(320));

    // One tick, and it is the one that completes the slide.
    let frame = android_frame::pump_frame(&mut sheet.app, PHYSICAL, SCALE);
    assert_eq!(
        panel_y(&sheet.app, sheet.panel),
        0.0,
        "the tick applied the transition's end value"
    );
    assert!(
        frame.needs_paint,
        "and the frame it applied it in has to reach the glass — this is \
             the only frame the sheet was ever in"
    );
}

/// **The redraw that latches**, and the proof it is reachable rather than
/// theoretical.
///
/// `run_loop` dispatches a pending `WindowFocus` from the block
/// *immediately above* its `surface.is_none()` bail — deliberately, so a
/// blur is not deferred past the regain that follows it — and
/// `MainEvent::LostFocus` arrives in the same `poll_events` as the
/// `TerminateWindow` that drops the surface. So whatever this dispatch
/// returns is applied on the very iteration that then bails, and
/// `AppAction::RequestRedraw` sets a `REDRAW_PENDING` whose only clear is
/// the `swap(false)` *below* that bail.
///
/// That is the whole reachability argument for the surfaceless spin, and
/// this is the one link in it that a host test can hold: does losing
/// window focus actually ask for a redraw? It does, and it must keep
/// doing so — the blurred widget has a caret to hide. So the flag is not
/// the thing to fix; the loop pacing itself on a flag it cannot clear is.
/// See `android_frame::poll_timeout`'s `has_surface` gate.
#[test]
fn losing_window_focus_asks_for_a_redraw() {
    let mut sheet = mount();
    // Focused is the starting state, so this is a real change.
    let actions = sheet
        .app
        .handle_event(PlatformEvent::WindowFocus(false), PHYSICAL, SCALE);
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, AppAction::RequestRedraw)),
        "a blur repaints — and on Android it does so from above the \
             no-surface bail, on the iteration the surface goes away, which \
             is how the redraw flag latches with nothing able to clear it"
    );
}

/// **Which state decides how long the loop sleeps**, tested in both
/// directions on one slide.
///
/// Card K37 replaced the loop's flat `poll_events(Some(16ms))` with a
/// question — is this iteration presenting a frame? — and the answer picks
/// between "come back at the display's next deadline" and "sleep until
/// something happens". Both wrong answers are bugs with a history in this
/// module. Answer "no" while a transition is running and the loop sleeps
/// through the rest of the slide: that is K23's fault, an invisible
/// pointer-active sheet, arrived at from the other end. Answer "yes" once
/// nothing is running and the loop spins, which is the same phone with a
/// hot back and a flat battery.
///
/// So this drives the sheet the way the shell does and checks the pacing
/// decision at every step: paced for every frame the sheet moves in,
/// *including the one that finishes it*, and idle on the first frame after
/// it has settled and not before.
#[test]
fn the_loop_is_paced_while_the_sheet_slides_and_idles_the_moment_it_stops() {
    /// One frame at 60Hz. The real loop reads this from the display; the
    /// value only has to be some frame interval for the assertions below.
    const FRAME: Duration = Duration::from_nanos(16_666_667);

    let mut sheet = mount();
    let (x, y) = centre(&sheet.app, sheet.trigger);
    tap(&mut sheet.app, x, y);

    let mut paced = 0usize;
    let mut went_idle = false;
    let deadline = Instant::now() + SETTLE;
    while Instant::now() < deadline {
        let frame = android_frame::pump_frame(&mut sheet.app, PHYSICAL, SCALE);
        // What the shell's `presented` is: the paint happened, so the
        // surface blocked and the frame reached the glass.
        let presented = frame.pending_layout || frame.needs_paint;
        if frame.pending_layout {
            sheet.app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
        }
        sheet.app.scene_dirty = false;

        // `spent` is zero and `wake_pending` false so that the assertion
        // is about the *decision*, not about arithmetic already covered by
        // `android_frame::pacing_tests`.
        let wait = android_frame::poll_timeout(true, presented, false, Duration::ZERO, FRAME, None);

        if presented {
            assert!(
                wait.is_some(),
                "a frame the sheet moved in must be followed by another at \
                     the display's next deadline — an animating loop that waits \
                     for an event waits for the tap that was meant to happen \
                     *after* the sheet arrived"
            );
            paced += 1;
            std::thread::sleep(Duration::from_millis(8));
            continue;
        }

        // Nothing left to present. This is the first such frame, so the
        // slide must already be over — a loop that idles mid-transition is
        // the K23 fault with a new cause.
        assert_eq!(
            panel_y(&sheet.app, sheet.panel),
            0.0,
            "the loop went idle while the sheet was still at \
                 {}px — it would have stayed there",
            panel_y(&sheet.app, sheet.panel)
        );
        assert_eq!(
            wait, None,
            "and with the slide finished the loop must sleep on the \
                 looper, not on a timer: every wake on a still screen is \
                 battery spent asking a question whose answer is no"
        );
        went_idle = true;
        break;
    }

    assert!(
        went_idle,
        "the loop never stopped asking for frames — after {SETTLE:?} of a \
             220ms slide it is not animating, it is spinning"
    );
    assert!(
        paced > 1,
        "a 220ms slide is many frames and every one of them has to be \
             paced; only {paced} were"
    );
}

/// The other half of turning the clock: the frames it moves the sheet in
/// have to reach the screen.
///
/// A transition on a paint-only property marks its node `PAINT`-dirty and
/// nothing else, so the loop's three standing reasons to present — pending
/// layout, a requested redraw, scroll momentum — are all false while a
/// sheet slides. The sheet then moves in the tree and not on the glass:
/// the surface keeps the frame from before the tap until something
/// unrelated forces a present, which is the *next* tap, by which time it is
/// landing on a sheet that is logically already open.
#[test]
fn every_frame_the_sheet_moves_in_asks_to_be_presented() {
    let mut sheet = mount();
    let (x, y) = centre(&sheet.app, sheet.trigger);
    tap(&mut sheet.app, x, y);

    let panel = sheet.panel;
    let presented = run_frames(&mut sheet.app, true, move |app| panel_y(app, panel) == 0.0);

    assert_eq!(panel_y(&sheet.app, sheet.panel), 0.0, "the slide finished");
    assert!(
        presented > 1,
        "a 220ms slide is many frames and every one of them has to be \
             presented; only {presented} asked to be"
    );
}

// ── The animation half of the same guard ─────────────────────────────────

/// A `@keyframes` animation, started by the tap the way the sheet is.
///
/// `fill-mode` is left at its default `none` on purpose. That is what makes
/// the last tick a *completing* tick: `Animation::is_filling` is false, so
/// the animation stops counting as running — it moves to
/// `finished_animations` as a settled marker (#783) — and
/// `tick_animations` reports `any_active = false` for the very tick that
/// ended it.
const RISE_CSS: &str = r#"
        @keyframes k24-rise {
            from { opacity: 0.1; }
            to   { opacity: 0.9; }
        }
        .rising {
            animation: k24-rise 220ms linear;
        }
    "#;

struct Riser {
    app: RinchApp,
    trigger: u64,
}

/// A chip that, when tapped, hands a box the class that animates it.
fn mount_riser() -> Riser {
    let running = Signal::new(false);
    let mut app = RinchApp::new(move |__scope: &mut RenderScope| {
        rsx! {
            div {
                style: "position: relative; overflow: hidden; \
                        width: 393px; height: 852px;",

                style { {RISE_CSS} }

                div {
                    class: "trigger",
                    onclick: move || running.set(true),
                    style: "width: 120px; height: 32px;",
                }

                div {
                    class: {move || if running.get() { "riser rising" } else { "riser" }},
                    style: "width: 120px; height: 120px; background: #444;",
                }
            }
        }
    });
    app.mount_component(VIEWPORT.0, VIEWPORT.1);
    app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);

    let trigger = by_class(&app, "trigger");
    Riser { app, trigger }
}

/// Animations a tick can still move. Not the map's length: a finished
/// one is kept there as a settled marker (#783), and a paused one too.
fn running_animations(app: &RinchApp) -> usize {
    let doc = app.doc.as_ref().expect("document");
    let d = doc.borrow();
    d.tree
        .animations
        .active_animations
        .values()
        .flatten()
        .filter(|a| !a.is_paused() && !a.settled)
        .count()
}

/// The same fault as `the_tick_that_finishes_the_slide_asks_to_be_presented`,
/// on the other half of the clock.
///
/// `tick_animations` answers exactly the question `tick_transitions` did —
/// "is anything *still* running" — and answers it `false` on the tick that
/// ends an animation, after that tick has already changed what the element
/// looks like. K23's `had_running` guard was written to cover both, because
/// it asks "was there anything to tick" instead, but only the transition
/// half had a test. This is the animation half.
///
/// It matters more than it looks on Android, and card K24 is why: the first
/// paint after a tap on the moto g stylus 5G took about 320ms against this
/// 220ms animation, so the tick that ends it was the only tick it ever got.
/// Even now that the same frame is nearer 60ms, an animation shorter than
/// two frames still lands entirely on its completing tick, and dropping
/// that frame means it never appears at all.
#[test]
fn the_tick_that_finishes_an_animation_asks_to_be_presented() {
    let mut riser = mount_riser();
    let (x, y) = centre(&riser.app, riser.trigger);
    tap(&mut riser.app, x, y);

    // The frame the tap dirtied, presented — and the present is slow.
    let frame = android_frame::pump_frame(&mut riser.app, PHYSICAL, SCALE);
    if frame.pending_layout {
        riser.app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
    }
    assert_eq!(
        running_animations(&riser.app),
        1,
        "the tap has to have started the animation, or the rest of this \
             test proves nothing about it"
    );
    riser.app.scene_dirty = false;
    std::thread::sleep(Duration::from_millis(320));

    // One tick, and it is the one that ends the animation.
    let frame = android_frame::pump_frame(&mut riser.app, PHYSICAL, SCALE);
    assert_eq!(
        running_animations(&riser.app),
        0,
        "this tick has to be the one that finished it — that is the whole \
             shape being tested"
    );
    assert!(
        frame.needs_paint,
        "and the frame that finished it has to reach the glass: the \
             element looks different now than in the frame before, and no \
             later tick will ever say so"
    );
}

/// The animation, driven through the pump the way the loop drives it, ends
/// where the keyframes say — and asks to be presented more than once when
/// the frames are fast enough for there to be more than one.
#[test]
fn the_frame_clock_runs_an_animation_to_its_end() {
    let mut riser = mount_riser();
    let (x, y) = centre(&riser.app, riser.trigger);
    tap(&mut riser.app, x, y);

    // "Nothing is running" is also the state *before* the tap's style
    // change has been resolved, so it cannot be the stop condition on its
    // own — the loop would return on its first pass having watched
    // nothing. Latch the start first; the transition half gets this for
    // free because its stop value (`panel_y == 0`) is not its start value.
    let seen = std::cell::Cell::new((false, false));
    let presented = run_frames(&mut riser.app, true, |app| {
        let (mut started, mut moved) = seen.get();
        if running_animations(app) > 0 {
            started = true;
            // The animation runs `opacity` from 0.1 to 0.9, so any sample
            // of it is below the 1.0 the class alone would give.
            moved |= opacity_of(app, by_class(app, "riser")) < 1.0;
        }
        seen.set((started, moved));
        started && running_animations(app) == 0
    });
    let (started, moved) = seen.get();

    assert!(started, "the tap has to have started the animation");
    assert!(
        moved,
        "and the animation has to have been sampled onto the element — an \
             animation that registers and expires without ever changing what \
             the element looks like is the fault this test exists for"
    );
    assert_eq!(
        running_animations(&riser.app),
        0,
        "the animation has to have finished inside {SETTLE:?}"
    );
    assert!(
        presented > 1,
        "a 220ms animation is many frames and every one of them has to be \
             presented; only {presented} asked to be"
    );
}

/// And the reason the loop turns the clock at all, stated for animations
/// the way it already is for transitions: take the pump away and the
/// animation never runs, however many frames are painted.
#[test]
fn without_the_frame_clock_an_animation_never_runs() {
    let mut riser = mount_riser();
    let (x, y) = centre(&riser.app, riser.trigger);
    tap(&mut riser.app, x, y);

    run_frames(&mut riser.app, false, |_| false);

    assert_eq!(
        running_animations(&riser.app),
        1,
        "with no clock the animation is registered and never advanced, so \
             it is still sitting there after {SETTLE:?}"
    );
}
