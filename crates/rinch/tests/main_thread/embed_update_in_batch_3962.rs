//! `RinchContext::update()` does the same wherever it is called (#3962). rinch
//! runs each timer and each task poll as a `batch`, which used to hold back the
//! effects of everything the `update()` ran until the timer returned.
//!
//!     cargo test -p rinch --features embed --test main_thread -- embed_update_in_batch

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::ui_thread::on_ui_thread;
use rinch::embed::{RinchContext, RinchContextConfig};
use rinch::prelude::*;
use rinch_core::Effect;
use rinch_platform::{MouseButton, PlatformEvent};

struct Hud {
    ctx: RinchContext,
    n: Signal<u32>,
    /// Written by an effect of `n`: ten times it.
    tenfold: Signal<u32>,
    /// What each click found in `tenfold`, before it added one to `n`.
    clicks: Rc<RefCell<Vec<u32>>>,
}

fn hud() -> Hud {
    let n = Signal::new(0u32);
    let tenfold = Signal::new(0u32);
    let clicks = Rc::new(RefCell::new(Vec::new()));
    let seen = clicks.clone();
    let config = RinchContextConfig {
        width: 200,
        height: 100,
        scale_factor: 1.0,
        theme: None,
        fonts: Vec::new(),
    };
    let ctx = RinchContext::new(config, move |__scope: &mut RenderScope| {
        Effect::new(move || tenfold.set(n.get() * 10));
        rsx! {
            div {
                style: {move || format!(
                    "width: 100px; height: 50px; background: rgb({}, 0, 0)",
                    tenfold.get(),
                )},
                onclick: move || {
                    seen.borrow_mut().push(tenfold.get());
                    n.update(|n| *n += 1);
                },
            }
        }
    });
    Hud {
        ctx,
        n,
        tenfold,
        clicks,
    }
}

/// What a host sees in one tick, step by step.
#[derive(Debug, PartialEq)]
struct Tick {
    owed_after_write: bool,
    clicks: Vec<u32>,
    tenfold: u32,
    owed_after_update: bool,
    /// What the scene of the same tick draws.
    drawn: Vec<u32>,
    after_send: u32,
}

/// One tick of a host: a write of its own, two clicks in one update, a scene,
/// then an update that takes in a write another thread sent.
fn tick(hud: &mut Hud) -> Tick {
    hud.n.set(1);
    let owed_after_write = hud.ctx.needs_update();
    let button = MouseButton::Left;
    let (x, y) = (10.0, 10.0);
    hud.ctx.update(&[
        PlatformEvent::MouseMove { x, y },
        PlatformEvent::MouseDown { x, y, button },
        PlatformEvent::MouseUp { x, y, button },
        PlatformEvent::MouseDown { x, y, button },
        PlatformEvent::MouseUp { x, y, button },
    ]);
    let tenfold = hud.tenfold.get();
    let owed_after_update = hud.ctx.needs_update();
    let drawn = hud.ctx.scene().encoding().draw_data.clone();
    let n = hud.n;
    std::thread::spawn(move || n.send(7)).join().unwrap();
    hud.ctx.update(&[]);
    Tick {
        owed_after_write,
        clicks: hud.clicks.take(),
        tenfold,
        owed_after_update,
        drawn,
        after_send: hud.tenfold.get(),
    }
}

type Out = Rc<RefCell<Option<(Hud, Tick)>>>;

/// Run what is queued for this thread until `out` is filled.
fn wait_for(out: &Out) -> (Hud, Tick) {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        rinch_core::drain_main_callbacks();
        if let Some(done) = out.take() {
            return done;
        }
        assert!(Instant::now() < end, "the tick never ran");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn an_update_does_the_same_in_a_loop_a_timer_a_task_and_a_batch() {
    on_ui_thread(|| {
        let mut looped = hud();
        let in_loop = tick(&mut looped);
        assert_eq!(in_loop.clicks, [10, 20], "each click sees the one before");
        assert_eq!((in_loop.tenfold, in_loop.after_send), (30, 70));
        assert!(in_loop.owed_after_write && !in_loop.owed_after_update);

        let out = Out::default();
        let (mut timed, done) = (hud(), out.clone());
        set_timeout(1, move || {
            let seen = tick(&mut timed);
            done.replace(Some((timed, seen)));
        });
        let (timed, in_timer) = wait_for(&out);
        assert_eq!(in_timer, in_loop, "in a timer");
        assert!(!timed.ctx.needs_update(), "the timer's end owes no frame");

        let (mut tasked, done) = (hud(), out.clone());
        spawn_local(async move {
            sleep(Duration::from_millis(1)).await;
            let seen = tick(&mut tasked);
            done.replace(Some((tasked, seen)));
        });
        let (tasked, in_task) = wait_for(&out);
        assert_eq!(in_task, in_loop, "in a task");
        assert!(!tasked.ctx.needs_update(), "the task's end owes no frame");

        // A host's own batch: what it writes after the update waits again.
        let mut own = hud();
        batch(|| {
            assert_eq!(tick(&mut own), in_loop, "in a batch");
            own.n.set(2);
            own.n.set(3);
            assert_eq!(own.tenfold.get(), 70, "batched again");
            assert!(own.ctx.needs_update());
        });
        assert_eq!(own.tenfold.get(), 30);
        assert!(own.ctx.needs_update());
    });
}

/// A UI that widens its viewport's box after it has built it, and the signal
/// that says how wide.
fn widened() -> (RinchContext, Signal<u32>) {
    let width = Signal::new(10u32);
    let config = RinchContextConfig {
        width: 200,
        height: 100,
        scale_factor: 1.0,
        theme: None,
        fonts: Vec::new(),
    };
    let ctx = RinchContext::new(config, move |__scope: &mut RenderScope| {
        let root = rsx! {
            div {
                style: {move || format!("width: {}px; height: 50px", width.get())},
                GameViewport { name: "shown" }
            }
        };
        width.set(60);
        root
    });
    (ctx, width)
}

fn shown(ctx: &RinchContext) -> f32 {
    ctx.viewport_rect("shown").unwrap().width
}

/// `new` and `resize` lay out, so they too end the batch so far (#3987).
#[test]
fn a_context_made_or_resized_in_a_batch_lays_out_what_was_written() {
    on_ui_thread(|| {
        batch(|| {
            let (mut ctx, width) = widened();
            assert_eq!(shown(&ctx), 60.0, "written while mounting");
            width.set(80);
            ctx.resize(300, 100);
            assert_eq!(shown(&ctx), 80.0, "written before the resize");
        });
    });
}
