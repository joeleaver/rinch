//! "Follow the newest line" through whole frames (#3928): an app that writes
//! `set_scroll_top(scroll_height())` after each change sees the end of its
//! list, whether the change moved it, only changed a text, or changed
//! nothing. The rules are `rinch_dom::scroll_range`'s; the edge cases are in
//! `rinch-dom/tests/it/scroll_and_transforms/scroll_range_3928_tests.rs`.

// `rsx!` writes absolute `rinch::` paths, and this *is* the rinch crate.
use super::*;
use crate as rinch;
use rinch_core::Signal;
use rinch_core::dom::ScrollBehavior;
use rinch_core::events::ScrollEvent;
use rinch_macros::rsx;
use std::cell::RefCell;

const SIZE: (u32, u32) = (400, 300);
const RED: [u8; 3] = [200, 0, 0];
const BLUE: [u8; 3] = [0, 0, 200];
const H: f64 = 100.0;
const ROW: f64 = 20.0;

struct Log {
    app: RinchApp,
    scroller: NodeHandle,
    rows: Signal<Vec<u32>>,
    tick: Signal<u32>,
    heard: Rc<RefCell<Vec<f64>>>,
}

/// A 200x100 log of `rows` 20px rows from a keyed `for` in a `contents`
/// wrapper, the last of them red, each showing `tick` at one width.
fn mount(rows: u32) -> Log {
    type Slot = Option<(NodeHandle, Signal<Vec<u32>>, Signal<u32>)>;
    let slot: Rc<RefCell<Slot>> = Rc::default();
    let heard: Rc<RefCell<Vec<f64>>> = Rc::default();
    let (out, hears) = (slot.clone(), heard.clone());
    let mut app = RinchApp::new(move |__scope: &mut RenderScope| {
        let rows = Signal::new((0..rows).collect::<Vec<u32>>());
        let tick = Signal::new(0u32);
        let scroller = rsx! {
            div {
                style: "width: 200px; height: 100px; overflow: auto; background: white; \
                        display: flex; flex-direction: column",
                onscroll: move |ev: ScrollEvent| hears.borrow_mut().push(ev.scroll_top),
                div { style: "display: contents",
                    for i in rows.get() {
                        div {
                            key: i,
                            style: {move || {
                                let last = rows.with(|r| r.last() == Some(&i));
                                let color = if last { "rgb(200, 0, 0)" } else { "rgb(0, 0, 200)" };
                                format!(
                                    "display: flex; flex-shrink: 0; height: 20px; \
                                     white-space: pre; color: {color}; background: {color}"
                                )
                            }},
                            {move || if tick.get().is_multiple_of(2) { "0 1" } else { "1 0" }}
                        }
                    }
                }
            }
        };
        *out.borrow_mut() = Some((scroller.clone(), rows, tick));
        scroller
    });
    app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
    app.resolve_and_repaint(SIZE.0 as f32, SIZE.1 as f32);
    let (scroller, rows, tick) = slot.borrow_mut().take().expect("built");
    let mut log = Log {
        app,
        scroller,
        rows,
        tick,
        heard,
    };
    let _ = log.pixels();
    log
}

impl Log {
    fn follow(&self) {
        self.scroller.set_scroll_top(self.scroller.scroll_height());
    }

    fn pixels(&mut self) -> Vec<u8> {
        let px = self.app.build_pixels(1.0, SIZE, false).0.to_vec();
        let _ = self.app.end_perf_frame();
        px
    }

    /// One frame, as the loop runs it: the partial picture is the full one,
    /// and shows the end of `rows` rows.
    fn frame_at_end(&mut self, rows: u32, what: &str) {
        self.app.resolve_and_repaint(SIZE.0 as f32, SIZE.1 as f32);
        assert_eq!(
            self.scroller.scroll_top(),
            f64::from(rows) * ROW - H,
            "{what}"
        );
        let partial = self.pixels();
        self.app.scene_dirty = true;
        self.app.has_previous_frame = false;
        let full = self.pixels();
        assert!(partial == full, "{what}: the partial frame differs");
        let at = |x: usize, y: usize| {
            let i = (y * SIZE.0 as usize + x) * 4;
            [partial[i], partial[i + 1], partial[i + 2]]
        };
        assert_eq!((at(150, 3), at(150, 97)), (BLUE, RED), "{what}");
    }
}

/// The log is static: the write alone made the frame.
#[test]
fn a_static_log_scrolled_to_its_height_shows_its_end() {
    let mut log = mount(20);
    log.follow();
    log.frame_at_end(20, "first");
    log.follow();
    log.frame_at_end(20, "again");
    assert_eq!(*log.heard.borrow(), [300.0]);
}

/// Every row's text changes every tick, none of them its size.
#[test]
fn a_log_whose_text_changes_every_tick_keeps_showing_its_end() {
    let mut log = mount(20);
    for tick in 1..40 {
        log.tick.set(tick);
        log.follow();
        log.frame_at_end(20, &format!("tick {tick}"));
    }
    assert_eq!(*log.heard.borrow(), [300.0]);
}

#[test]
fn a_log_that_grows_shows_its_new_end() {
    let mut log = mount(20);
    let mut rows = 20;
    for added in [1, 1, 15] {
        log.rows.update(|r| r.extend(rows..rows + added));
        log.follow();
        rows += added;
        log.frame_at_end(rows, &format!("{rows} rows"));
    }
    log.rows.update(|r| r.push(rows));
    log.scroller.scroll_to_bottom();
    log.frame_at_end(rows + 1, "scroll_to_bottom");
    // And back, from the end of a longer log.
    log.rows.update(|r| r.truncate(8));
    log.follow();
    log.frame_at_end(8, "shorter");
    assert_eq!(*log.heard.borrow(), [320.0, 340.0, 640.0, 660.0, 60.0]);
}

/// `scroll_to_bottom` of a log that fitted until this batch.
#[test]
fn scroll_to_bottom_reaches_the_end_of_a_log_that_just_overflowed() {
    let mut log = mount(3);
    log.rows.set((0..30).collect());
    log.scroller.scroll_to_bottom();
    log.frame_at_end(30, "overflowed");
}

/// A smooth scroll to the end waits for the layout that says where it is.
#[test]
fn a_smooth_scroll_glides_to_the_new_end() {
    let mut log = mount(20);
    let clock = |app: &RinchApp, ms: f64| {
        let doc = app.doc.as_ref().unwrap();
        doc.borrow_mut().set_animation_clock_ms(Some(ms));
    };
    clock(&log.app, 1000.0);
    log.rows.update(|r| r.extend(20..60));
    let height = log.scroller.scroll_height();
    log.scroller
        .scroll_to(None, Some(height), ScrollBehavior::Smooth);
    let mut ms = 1000.0;
    for _ in 0..200 {
        log.app.handle_event(PlatformEvent::AboutToWait, SIZE, 1.0);
        ms += 16.0;
        clock(&log.app, ms);
        if !log.app.wheel_scroll_animating() {
            break;
        }
    }
    assert!(!log.app.wheel_scroll_animating(), "it arrived");
    assert!(log.heard.borrow().len() > 5, "it glided");
    log.frame_at_end(60, "glided");
}

/// An animation of a laid-out property owes a layout at every turn of the
/// loop, and holds no smooth scroll back.
#[test]
fn a_smooth_scroll_runs_beside_an_animated_width() {
    let mut log = mount(20);
    let doc = log.app.doc.clone().unwrap();
    let clock = |ms: f64| doc.borrow_mut().set_animation_clock_ms(Some(ms));
    clock(1000.0);
    let animated = {
        let mut d = doc.borrow_mut();
        d.load_css("@keyframes w { from { width: 10px } to { width: 300px } }");
        let body = d.body();
        let bar = d.create_element("div");
        d.set_attribute(
            bar,
            "style",
            "position: absolute; left: 0; top: 200px; height: 5px; \
             animation: w 1s linear infinite alternate",
        );
        d.append_child(body, bar);
        bar
    };
    log.app.resolve_and_repaint(SIZE.0 as f32, SIZE.1 as f32);
    let width = || doc.borrow().tree.get(animated.0).unwrap().layout.width;
    let before = width();
    log.scroller
        .scroll_to(None, Some(200.0), ScrollBehavior::Smooth);
    for frame in 1..=60 {
        clock(1000.0 + 16.0 * f64::from(frame));
        log.app.handle_event(PlatformEvent::AboutToWait, SIZE, 1.0);
    }
    assert!(width() > before + 50.0, "the animation laid out as it ran");
    assert_eq!(log.scroller.scroll_top(), 200.0);
}

/// A layout that takes range away moves everything in the scroller, not only
/// the box that shrank: the squares are children whose own rects hold, and
/// the box that shrinks is a grandchild, so nothing but the clamp says the
/// scroller has to be painted again.
#[test]
fn a_clamp_by_a_layout_repaints_what_it_moved() {
    // The direction, the axis that shrinks from 600px, what it shrinks to, the
    // offset scrolled to and the one it is held to.
    for (dir, axis, short, from, to) in [
        ("ltr", "width", 230.0, 400.0, 30.0),
        ("rtl", "width", 230.0, -400.0, -30.0),
        ("ltr", "height", 130.0, 500.0, 30.0),
    ] {
        let what = format!("{dir} {axis}");
        let slot: Rc<RefCell<Option<(NodeHandle, NodeHandle)>>> = Rc::default();
        let out = slot.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute(
                "style",
                &format!(
                    "position: relative; width: 200px; height: 100px; \
                     overflow: auto; background: white; direction: {dir}"
                ),
            );
            let mut child = |parent: &NodeHandle, style: &str| {
                let el = scope.create_element("div");
                el.set_attribute("style", style);
                parent.append_child(&el);
                el
            };
            let side = if dir == "rtl" { "right" } else { "left" };
            for i in 0..8 {
                child(
                    &root,
                    &format!(
                        "position: absolute; {side}: {}px; top: {}px; width: 15px; \
                         height: 15px; background: rgb({}, 0, 200)",
                        i * 25,
                        i * 12,
                        i * 30
                    ),
                );
            }
            let holder = child(&root, "width: 10px; height: 10px");
            let long = child(&holder, "width: 10px; height: 10px");
            long.set_style(axis, "600px");
            *out.borrow_mut() = Some((root.clone(), long));
            root
        });
        app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
        let mut frame = |full: bool| {
            app.resolve_and_repaint(SIZE.0 as f32, SIZE.1 as f32);
            if full {
                app.scene_dirty = true;
                app.has_previous_frame = false;
            }
            let px = app.build_pixels(1.0, SIZE, false).0.to_vec();
            let _ = app.end_perf_frame();
            px
        };
        frame(true);
        let (scroller, long) = slot.borrow_mut().take().expect("built");
        let offset = || {
            if axis == "width" {
                scroller.scroll_left()
            } else {
                scroller.scroll_top()
            }
        };
        if axis == "width" {
            scroller.set_scroll_left(from);
        } else {
            scroller.set_scroll_top(from);
        }
        let before = frame(false);
        assert_eq!(offset(), from, "{what}");
        long.set_style(axis, &format!("{short}px"));
        let partial = frame(false);
        assert_eq!(offset(), to, "{what}");
        assert!(partial != before, "{what}: the squares came back");
        assert!(
            partial == frame(true),
            "{what}: the partial frame differs from the full one"
        );
    }
}

/// A field's live value moves its text's extent and dirties no style, and a
/// smooth scroll waits for that extent too.
#[test]
fn a_smooth_scroll_waits_for_the_extent_of_a_typed_value() {
    let slot: Rc<RefCell<Option<NodeHandle>>> = Rc::default();
    let out = slot.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let area = scope.create_element("textarea");
        area.set_attribute(
            "style",
            "display: block; width: 200px; height: 60px; padding: 0; border: 0; \
             font-size: 16px; line-height: 20px",
        );
        area.set_attribute("value", &["x"; 10].join("\n"));
        *out.borrow_mut() = Some(area.clone());
        area
    });
    app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
    app.resolve_and_repaint(SIZE.0 as f32, SIZE.1 as f32);
    let _ = app.build_pixels(1.0, SIZE, false);
    let area = slot.borrow_mut().take().expect("built");
    let doc = app.doc.clone().unwrap();
    let clock = |ms: f64| doc.borrow_mut().set_animation_clock_ms(Some(ms));
    clock(1000.0);
    {
        let mut d = doc.borrow_mut();
        let id = area.node_id().0;
        d.tree.nodes[id].write_live_value(&["x"; 30].join("\n"));
        d.note_field_value_changed(id);
    }
    let end = 30.0 * 20.0 - 60.0;
    area.scroll_to(None, Some(area.scroll_height()), ScrollBehavior::Smooth);
    for frame in 1..=100 {
        app.handle_event(PlatformEvent::AboutToWait, SIZE, 1.0);
        clock(1000.0 + 16.0 * f64::from(frame));
    }
    assert_eq!(area.scroll_top(), end);
}
