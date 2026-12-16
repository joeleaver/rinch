use super::*;
use std::rc::Rc;
use std::thread::ThreadId;

/// Every row of the rule, both functions, each pacing.
#[test]
fn the_pacing_rule() {
    for (continuous, requested, draws) in [
        (None, false, true),
        (None, true, true),
        (Some(true), false, true),
        (Some(true), true, true),
        (Some(false), false, false),
        (Some(false), true, true),
    ] {
        assert_eq!(
            draws_this_frame(continuous, requested),
            draws,
            "draws? continuous={continuous:?} requested={requested}"
        );
    }
    for (continuous, requested_since, next) in [
        (None, false, false),
        (None, true, true),
        (Some(true), false, true),
        (Some(false), false, false),
        (Some(false), true, true),
    ] {
        assert_eq!(
            wants_next_frame(continuous, requested_since),
            next,
            "next frame? continuous={continuous:?} requested={requested_since}"
        );
    }
}

struct Probe {
    surface: RenderSurfaceHandle,
    calls: Rc<Cell<u32>>,
}

/// A mounted surface whose callback counts its runs; `ask_again` makes the
/// callback call `request_frame` on its first `n` runs.
fn probe(ask_again: u32) -> Probe {
    let surface = create_render_surface();
    let calls: Rc<Cell<u32>> = Rc::default();
    let (c, me) = (calls.clone(), surface.clone());
    surface.set_render_callback(move |_w, _x, _y| {
        c.set(c.get() + 1);
        if c.get() <= ask_again {
            me.request_frame();
        }
    });
    mount_render_surface(&surface);
    Probe { surface, calls }
}

fn frame(p: &Probe) -> u32 {
    let before = p.calls.get();
    invoke_render_callbacks_for(&[p.surface.id()]);
    p.calls.get() - before
}

/// Counts this thread's calls to the redraw callback.
fn redraws() -> (impl Fn() -> usize, std::sync::MutexGuard<'static, ()>) {
    let guard = REDRAW_CALLBACK_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let callers: Arc<Mutex<Vec<ThreadId>>> = Arc::default();
    let sink = callers.clone();
    set_redraw_callback(
        None,
        Arc::new(move || {
            sink.lock().unwrap().push(std::thread::current().id());
        }),
    );
    let me = std::thread::current().id();
    (
        move || callers.lock().unwrap().iter().filter(|t| **t == me).count(),
        guard,
    )
}

#[test]
fn an_on_demand_surface_draws_at_each_new_size_and_each_request() {
    let (asked, _g) = redraws();
    let p = probe(0);
    p.surface.set_continuous(false);
    assert_eq!(frame(&p), 0, "not measured yet: nothing to draw");
    update_layout_rect_by_id(p.surface.id(), 3.0, 5.0, 40, 30);
    assert_eq!(frame(&p), 1, "the first size draws once");
    assert_eq!(frame(&p), 0, "an unrelated paint draws nothing");
    assert_eq!(frame(&p), 0);
    update_layout_rect_by_id(p.surface.id(), 3.0, 5.0, 41, 30);
    assert_eq!(frame(&p), 1, "a new size draws once");
    update_layout_rect_by_id(p.surface.id(), 9.0, 7.0, 41, 30);
    assert_eq!(frame(&p), 0, "a move at the same size draws nothing");

    let before = asked();
    p.surface.request_frame();
    p.surface.request_frame();
    assert_eq!(asked(), before + 2, "a request asks the window for a paint");
    assert_eq!(frame(&p), 1, "two requests before a frame are one frame");
    assert_eq!(frame(&p), 0);
    assert_eq!(
        asked(),
        before + 2,
        "a drawn request asks for no further paint"
    );
    unregister_render_surface(p.surface.id());
    clear_redraw_callback(None);
}

#[test]
fn a_callback_that_requests_a_frame_gets_the_next_paint() {
    let (asked, _g) = redraws();
    let p = probe(2);
    p.surface.set_continuous(false);
    update_layout_rect_by_id(p.surface.id(), 0.0, 0.0, 8, 8);
    let before = asked();
    assert_eq!(frame(&p), 1);
    assert_eq!(
        asked(),
        before + 1,
        "asked inside the callback, asked once after it"
    );
    assert_eq!(frame(&p), 1, "the requested frame draws");
    assert_eq!(frame(&p), 1, "and the one it requested");
    assert_eq!(asked(), before + 2, "the third run asked for nothing");
    assert_eq!(frame(&p), 0, "so the fourth paint draws nothing");
    unregister_render_surface(p.surface.id());
    clear_redraw_callback(None);
}

#[test]
fn a_continuous_surface_draws_every_paint_and_asks_for_the_next() {
    let (asked, _g) = redraws();
    let p = probe(0);
    update_layout_rect_by_id(p.surface.id(), 0.0, 0.0, 8, 8);
    let before = asked();
    p.surface.set_continuous(true);
    assert_eq!(asked(), before + 1, "turning it on asks for a paint");
    for i in 0..3 {
        assert_eq!(frame(&p), 1, "paint {i} draws");
        assert_eq!(asked(), before + 2 + i, "and asks for the next");
    }
    p.surface.set_continuous(false);
    assert_eq!(frame(&p), 0, "on demand again: nothing requested");
    unregister_render_surface(p.surface.id());
    clear_redraw_callback(None);
}

/// Positive control for the two above: the original pacing draws at every
/// paint and asks for none of its own.
#[test]
fn the_original_pacing_draws_every_paint_and_asks_for_none() {
    let (asked, _g) = redraws();
    let p = probe(0);
    update_layout_rect_by_id(p.surface.id(), 0.0, 0.0, 8, 8);
    let before = asked();
    for _ in 0..3 {
        assert_eq!(frame(&p), 1);
    }
    assert_eq!(asked(), before, "no paint asked for");
    unregister_render_surface(p.surface.id());
    clear_redraw_callback(None);
}

#[test]
fn layout_rect_reports_the_position_it_was_given() {
    let p = probe(0);
    assert_eq!(p.surface.layout_rect(), (0.0, 0.0, 0, 0));
    update_layout_rect_by_id(p.surface.id(), 12.5, 7.0, 30, 20);
    assert_eq!(p.surface.layout_rect(), (12.5, 7.0, 30, 20));
    unregister_render_surface(p.surface.id());
}
