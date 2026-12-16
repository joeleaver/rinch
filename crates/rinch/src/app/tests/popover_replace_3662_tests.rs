//! #3662: an open `Popover` is placed again when the window resizes and when
//! its content changes, as Floating UI's `autoUpdate` places it; `auto_size`
//! caps it to the room it has (Floating UI's `size`), and
//! `on_position_change` tells the app the side it settled on (Mantine's
//! `onPositionChange`). Nothing of it is watched while it is closed. #3675:
//! content that only gets wider, and a trigger that changes size, are
//! measured again.
//!
//! Driven through the real event path under the real theme and component
//! stylesheets, and read before any paint: every placement here is laid out
//! in the frame that caused it.

use super::perf_expect::*;
use super::*;
use rinch_components::{Popover, PopoverDropdown, PopoverTarget};
use rinch_core::{Component, Signal, ValueCallback};
use std::cell::RefCell;

/// A painted `(x, y, w, h)` box.
type Box4 = (f32, f32, f32, f32);

/// What a fixture changes.
#[derive(Clone, Copy)]
struct Opts {
    /// The wrapper's style: where the trigger sits.
    wrap: &'static str,
    position: &'static str,
    /// The `Popover`'s `width`.
    width: &'static str,
    auto_size: bool,
}

const OPTS: Opts = Opts {
    wrap: "padding-top: 340px; padding-left: 300px",
    position: "bottom-start",
    width: "",
    auto_size: false,
};

struct Page {
    app: RinchApp,
    open: Signal<bool>,
    /// The dropdown body's height, in px.
    body_h: Signal<u32>,
    /// The dropdown body's width, in px.
    body_w: Signal<u32>,
    /// The trigger's width, in px.
    trigger_w: Signal<u32>,
    /// What `on_position_change` was called with, in order.
    changes: Rc<RefCell<Vec<String>>>,
}

/// A 100x24 `#trigger` in a `Popover` placed as `o` says, its dropdown
/// holding one `#body` box sized by the page's signals (100x100 at first);
/// the trigger's width is a signal too.
fn page(o: Opts, opened: bool) -> Page {
    let open = Signal::new(opened);
    let body_h = Signal::new(100_u32);
    let body_w = Signal::new(100_u32);
    let trigger_w = Signal::new(100_u32);
    let changes = Rc::new(RefCell::new(Vec::new()));
    let seen = changes.clone();
    let mut app = new_app(move |s: &mut RenderScope| {
        let wrap = s.create_element("div");
        wrap.set_attribute("style", o.wrap);
        let trigger = s.create_element("button");
        trigger.set_attribute("id", "trigger");
        let t = trigger.clone();
        rinch_core::Effect::new(move || {
            t.set_attribute(
                "style",
                &format!("display: block; width: {}px; height: 24px", trigger_w.get()),
            );
        });
        let target = PopoverTarget.render(s, &[trigger]);
        let body = s.create_element("div");
        body.set_attribute("id", "body");
        let b = body.clone();
        rinch_core::Effect::new(move || {
            b.set_attribute(
                "style",
                &format!("width: {}px; height: {}px", body_w.get(), body_h.get()),
            );
        });
        let dropdown = PopoverDropdown.render(s, &[body]);
        let seen = seen.clone();
        let popover = Popover {
            opened_fn: Some(Rc::new(move || open.get())),
            position: o.position.into(),
            width: o.width.into(),
            auto_size: o.auto_size,
            on_position_change: Some(ValueCallback::new(move |p: String| {
                seen.borrow_mut().push(p)
            })),
            ..Default::default()
        }
        .render(s, &[target, dropdown]);
        wrap.append_child(&popover);
        wrap
    });
    app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.load_css(&rinch_theme::generate_theme_css(
            &rinch_theme::Theme::default(),
        ));
        d.load_css(&rinch_components::generate_component_css());
        d.recompute_all_styles_full();
    }
    settle(&mut app);
    settle(&mut app);
    Page {
        app,
        open,
        body_h,
        body_w,
        trigger_w,
        changes,
    }
}

fn painted(app: &RinchApp, selector: &str) -> Box4 {
    let d = app.doc.as_ref().unwrap().borrow();
    let id = rinch_dom::testing::query_selector(&d.tree, selector)[0];
    crate::app::hit_testing::painted_element_box(&d.tree, id as u64)
}

fn dropdown(app: &RinchApp) -> Box4 {
    painted(app, ".rinch-popover__dropdown")
}

/// Whether the dropdown is above the trigger.
fn above(app: &RinchApp) -> bool {
    dropdown(app).1 < painted(app, "#trigger").1
}

fn resize(app: &mut RinchApp, width: u32, height: u32) {
    app.handle_event(
        PlatformEvent::Resized { width, height },
        (width, height),
        1.0,
    );
}

/// A signal write's frame, as the loop runs it: the wake, then the paint's
/// layout (which places the dropdown before the paint).
fn frame(app: &mut RinchApp) {
    about_to_wait(app);
    if app.has_pending_layout() {
        app.resolve_and_repaint(SIZE.0 as f32, SIZE.1 as f32);
    }
}

/// **Fails before #3662:** the dropdown was placed once per open, so a window
/// made too short for it below its trigger left it running past the bottom
/// edge. It now flips up in the resize's own layout, and back down when the
/// window grows again, and the app hears each side it settles on.
#[test]
fn a_window_resize_places_the_open_dropdown_again() {
    let mut p = page(OPTS, true);
    assert!(!above(&p.app), "precondition: it fits below at 600px");
    assert!(
        p.changes.borrow().is_empty(),
        "the side asked for is no change"
    );

    resize(&mut p.app, 800, 450);
    let (_, y, _, h) = dropdown(&p.app);
    assert!(
        above(&p.app),
        "flipped up: below, it would end at {}",
        y + h
    );
    assert!(y >= 0.0, "inside the window: {y}");
    assert_eq!(*p.changes.borrow(), ["top-start"]);

    resize(&mut p.app, 800, 600);
    assert!(!above(&p.app), "back below once there is room again");
    assert_eq!(*p.changes.borrow(), ["top-start", "bottom-start"]);
}

/// A resize that moves nothing and leaves the room it needs places nothing:
/// no side change, the same box.
#[test]
fn a_resize_that_leaves_it_room_moves_nothing() {
    let mut p = page(OPTS, true);
    let before = dropdown(&p.app);
    resize(&mut p.app, 790, 590);
    assert_eq!(dropdown(&p.app), before);
    assert!(p.changes.borrow().is_empty());
}

/// **Fails before #3662:** content that grew while open was laid out where
/// the open placed it, past the window's bottom edge. It is placed again from
/// its new height, in the frame that grew it.
#[test]
fn content_that_grows_while_open_is_placed_again() {
    let mut p = page(OPTS, true);
    assert!(!above(&p.app), "precondition: 100px fits below");
    p.body_h.set(250);
    frame(&mut p.app);
    let (_, y, _, h) = dropdown(&p.app);
    assert!(h > 250.0, "precondition: it grew ({h})");
    assert!(
        above(&p.app),
        "flipped up: below, it would end at {}",
        y + h
    );
    assert_eq!(*p.changes.borrow(), ["top-start"]);

    p.body_h.set(100);
    frame(&mut p.app);
    assert!(!above(&p.app), "back below once it shrinks");
}

/// **Fails before #3662:** the width measured at open stayed pinned, so
/// content that got wider overflowed a box of the old width, centred where
/// the old width was centred. It is measured again: the new width, centred
/// on the trigger.
#[test]
fn content_that_widens_while_open_is_measured_again() {
    let mut p = page(
        Opts {
            position: "bottom",
            ..OPTS
        },
        true,
    );
    let (x0, _, w0, _) = dropdown(&p.app);
    p.body_w.set(300);
    p.body_h.set(120);
    frame(&mut p.app);
    let (x, _, w, _) = dropdown(&p.app);
    let (tx, _, tw, _) = painted(&p.app, "#trigger");
    assert!(w0 < 300.0 && w >= 300.0, "the new width: {w0} -> {w}");
    assert!(x < x0, "moved left to stay centred");
    assert!(
        ((x + w / 2.0) - (tx + tw / 2.0)).abs() < 0.5,
        "centred on the trigger: {} against {}",
        x + w / 2.0,
        tx + tw / 2.0
    );
}

/// **Fails before #3662** (no `auto_size`): a `right-start` dropdown 700px
/// wide beside a trigger at x 600 fits on neither side. Sized automatically
/// it takes the larger side, the left, capped to the room there and kept
/// `collision_padding` from the edge; without, it runs past the left edge.
#[test]
fn auto_size_caps_a_side_dropdown_to_the_room_beside_its_trigger() {
    let o = Opts {
        wrap: "padding-top: 100px; padding-left: 600px",
        position: "right-start",
        width: "700px",
        auto_size: true,
    };
    let p = page(o, true);
    let (x, _, w, _) = dropdown(&p.app);
    let (tx, ..) = painted(&p.app, "#trigger");
    assert!((x - 8.0).abs() < 0.5, "8px from the left edge: {x}");
    assert!(
        (x + w - (tx - 8.0)).abs() < 0.5,
        "ending the offset from the trigger: {} against {}",
        x + w,
        tx - 8.0
    );
    assert_eq!(*p.changes.borrow(), ["left-start"]);

    let p = page(
        Opts {
            auto_size: false,
            ..o
        },
        true,
    );
    let (x, _, w, _) = dropdown(&p.app);
    assert!(x < 0.0, "positive control: uncapped, it runs past the edge");
    assert!((w - 700.0).abs() < 0.5, "{w}");
}

/// The cost half of the issue: a closed popover watches nothing — no bounds
/// signal and no viewport signal — so a resize or a layout with only closed
/// popovers does no placement work. Opening watches; closing frees it all.
#[test]
fn a_closed_popover_watches_nothing() {
    let mut p = page(OPTS, false);
    let key = p.app.doc_key();
    let watched = |_: &RinchApp| {
        (
            rinch_core::reactive::registered_bounds_nodes(key).len(),
            rinch_core::reactive::registered_scroll_size_nodes(key).len(),
            rinch_core::reactive::has_viewport_signals(key),
        )
    };
    assert_eq!(watched(&p.app), (0, 0, false), "closed");
    p.open.set(true);
    frame(&mut p.app);
    assert_eq!(
        watched(&p.app),
        (2, 1, true),
        "open: the dropdown and its root, the dropdown's content"
    );
    p.open.set(false);
    frame(&mut p.app);
    assert_eq!(watched(&p.app), (0, 0, false), "closed again");
}

/// **Fails before #3675:** content that only got wider, at the same height,
/// overflowed the width pinned at open: nothing in the dropdown's box
/// changed, so nothing woke. Its scroll size did: it is measured again at
/// the new width and centred on the trigger, in the frame that widened it.
#[test]
fn content_that_only_widens_while_open_is_measured_again() {
    let mut p = page(
        Opts {
            position: "bottom",
            ..OPTS
        },
        true,
    );
    let (x0, _, w0, h0) = dropdown(&p.app);
    p.body_w.set(320);
    frame(&mut p.app);
    let (x, _, w, h) = dropdown(&p.app);
    let (tx, _, tw, _) = painted(&p.app, "#trigger");
    assert_eq!(h, h0, "premise: the height is the same");
    assert!(w0 < 320.0 && w >= 320.0, "the new width: {w0} -> {w}");
    assert!(x < x0, "moved left to stay centred");
    assert!(
        ((x + w / 2.0) - (tx + tw / 2.0)).abs() < 0.5,
        "centred on the trigger: {} against {}",
        x + w / 2.0,
        tx + tw / 2.0
    );
}

/// The trigger changing size while open measures the dropdown again: its
/// natural width can follow its trigger's. A `width: 100%` dropdown is as
/// wide as the root it hangs from (its containing block, as wide as the
/// trigger), so a trigger that grows from 200px to 400px widens it to 400px,
/// centred on it. Placed again from the old size instead, it would stay
/// 200px wide.
#[test]
fn a_trigger_that_resizes_while_open_measures_it_again() {
    let mut p = page(
        Opts {
            wrap: "padding-top: 100px; padding-left: 150px",
            position: "bottom",
            width: "100%",
            ..OPTS
        },
        false,
    );
    p.trigger_w.set(200);
    frame(&mut p.app);
    p.open.set(true);
    frame(&mut p.app);
    let (_, _, w0, _) = dropdown(&p.app);
    assert!(
        (w0 - 200.0).abs() < 0.5,
        "premise: as wide as the trigger ({w0})"
    );
    p.trigger_w.set(400);
    frame(&mut p.app);
    let (x, _, w, _) = dropdown(&p.app);
    let (tx, _, tw, _) = painted(&p.app, "#trigger");
    assert!((tw - 400.0).abs() < 0.5, "premise: the trigger grew ({tw})");
    assert!(
        (w - 400.0).abs() < 0.5,
        "measured again at the new width: {w}"
    );
    assert!(
        ((x + w / 2.0) - (tx + tw / 2.0)).abs() < 0.5,
        "centred on the trigger: {} against {}",
        x + w / 2.0,
        tx + tw / 2.0
    );
}

/// Open over a `body_w`-wide body, then narrow the body to 200px.
fn open_then_narrow(o: Opts, body_w: u32) -> (Page, Box4) {
    let mut p = page(o, false);
    p.body_w.set(body_w);
    frame(&mut p.app);
    p.open.set(true);
    frame(&mut p.app);
    let before = dropdown(&p.app);
    p.body_w.set(200);
    frame(&mut p.app);
    (p, before)
}

/// **Fails before #3690/#3696:** content that got narrower, at the same
/// height, kept the width pinned at open: neither its box nor its overflow
/// changed. Sized by its content, the dropdown narrows with it, as Floating
/// UI's unpinned element does, and is placed again: centred on the trigger,
/// in the frame that narrowed it.
#[test]
fn content_that_narrows_while_open_is_placed_again() {
    let o = Opts {
        position: "bottom",
        ..OPTS
    };
    let (p, (x0, _, w0, h0)) = open_then_narrow(o, 300);
    let (x, _, w, h) = dropdown(&p.app);
    let (tx, _, tw, _) = painted(&p.app, "#trigger");
    assert_eq!(h, h0, "premise: the height is the same");
    assert!(w0 > 300.0, "premise: opened wider than 300px ({w0})");
    assert!(
        (w0 - w - 100.0).abs() < 0.5,
        "narrowed with its content: {w0} -> {w}"
    );
    assert!(x > x0, "moved right to stay centred");
    assert!(
        ((x + w / 2.0) - (tx + tw / 2.0)).abs() < 0.5,
        "centred on the trigger: {} against {}",
        x + w / 2.0,
        tx + tw / 2.0
    );
}

/// The width a caller gives (`Popover { width }`) is not its content's: it
/// stays as the content narrows, and nothing moves.
#[test]
fn a_width_the_caller_gave_stays_as_its_content_narrows() {
    let o = Opts {
        position: "bottom",
        width: "340px",
        ..OPTS
    };
    let (p, before) = open_then_narrow(o, 300);
    assert!(
        (before.2 - 340.0).abs() < 0.5,
        "premise: the width given ({})",
        before.2
    );
    assert_eq!(dropdown(&p.app), before);
}

/// A closed `#inner` popover (a 100px trigger, a long line of words in its
/// dropdown) inside an open outer one's dropdown; `inner` opens it.
fn nested_page(inner: Signal<bool>) -> RinchApp {
    let mut app = new_app(move |s: &mut RenderScope| {
        let popover = |s: &mut RenderScope, id: &str, open: Signal<bool>, body: NodeHandle| {
            let trigger = s.create_element("button");
            trigger.set_attribute("style", "display: block; width: 100px; height: 24px");
            let target = PopoverTarget.render(s, &[trigger]);
            let dropdown = PopoverDropdown.render(s, &[body]);
            let p = Popover {
                opened_fn: Some(Rc::new(move || open.get())),
                position: "bottom-start".into(),
                ..Default::default()
            }
            .render(s, &[target, dropdown]);
            p.set_attribute("id", id);
            p
        };
        let words = s.create_element("p");
        words.append_child(&s.create_text(&"word ".repeat(40)));
        let inner = popover(s, "inner", inner, words);
        let outer = popover(s, "outer", Signal::new(true), inner);
        let wrap = s.create_element("div");
        wrap.set_attribute("style", "padding: 40px");
        wrap.append_child(&outer);
        wrap
    });
    app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.load_css(&rinch_theme::generate_theme_css(
            &rinch_theme::Theme::default(),
        ));
        d.load_css(&rinch_components::generate_component_css());
        d.recompute_all_styles_full();
    }
    settle(&mut app);
    settle(&mut app);
    app
}

/// The custom property an open dropdown is placed with is not handed down
/// to a popover nested inside it, closed or measured, which is sized as its
/// own rule says: `auto`, its words wrapped at its 150px `min-width` under a
/// 100px trigger, not one long line. Handed down, the closed inner dropdown
/// (laid out, hidden) took the outer one's `max-content`, which counts in
/// the outer one's overflow, and the outer one was measured again on every
/// layout.
#[test]
fn a_nested_dropdown_is_not_sized_by_the_outer_ones_content_width() {
    use rinch_dom::computed_style::DimensionValue;
    let inner = Signal::new(false);
    let mut app = nested_page(inner);
    let width = |app: &RinchApp| {
        let d = app.doc.as_ref().unwrap().borrow();
        let id = rinch_dom::testing::query_selector(&d.tree, "#inner .rinch-popover__dropdown")[0];
        d.tree.get(id).unwrap().computed_style.width
    };
    assert_eq!(
        width(&app),
        DimensionValue::Auto,
        "closed inside the open one"
    );
    inner.set(true);
    frame(&mut app);
    let (_, _, w, h) = painted(&app, "#inner .rinch-popover__dropdown");
    assert!((w - 150.0).abs() < 0.5, "its min-width, wrapped: {w} x {h}");
    assert!(h > 100.0, "premise: wrapped ({h})");
}

/// An open `bottom-start` popover in a `wrap`-styled box: a `trigger_w`
/// trigger, `width` its `width`, a long line of words in its dropdown, and
/// `css` loaded after the component stylesheets.
fn words_page(wrap: &'static str, trigger_w: u32, width: &'static str, css: &str) -> RinchApp {
    let mut app = new_app(move |s: &mut RenderScope| {
        let trigger = s.create_element("button");
        trigger.set_attribute(
            "style",
            &format!("display: block; width: {trigger_w}px; height: 24px"),
        );
        let target = PopoverTarget.render(s, &[trigger]);
        let words = s.create_element("p");
        words.append_child(&s.create_text(&"word ".repeat(80)));
        let dropdown = PopoverDropdown.render(s, &[words]);
        let popover = Popover {
            opened: true,
            position: "bottom-start".into(),
            width: width.into(),
            ..Default::default()
        }
        .render(s, &[target, dropdown]);
        let w = s.create_element("div");
        w.set_attribute("style", wrap);
        w.append_child(&popover);
        w
    });
    app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.load_css(&rinch_theme::generate_theme_css(
            &rinch_theme::Theme::default(),
        ));
        d.load_css(&rinch_components::generate_component_css());
        d.load_css(css);
        d.recompute_all_styles_full();
    }
    settle(&mut app);
    settle(&mut app);
    app
}

/// **Fails before the review of #3690's fix:** a caller's shrink-to-fit
/// `width: auto` makes the dropdown's width depend on where it is. Measured
/// at its trigger's start, its words wrap at the 300px trigger; shifted
/// right into the window from a trigger 120px past its left edge, it has
/// less room and wraps to another height, which measured it again, back
/// at the start, and placed it in the narrower room again: a measurement
/// on every layout.
/// That narrower width and the height it wraps to are its own now, and it
/// settles.
#[test]
fn a_caller_shrink_to_fit_width_settles_where_it_is_placed() {
    let mut app = words_page("padding: 40px 0; margin-left: -120px", 300, "auto", "");
    let (x, _, w, _) = dropdown(&app);
    assert!(x >= 0.0, "premise: shifted into the window ({x})");
    assert!(w < 299.5, "premise: narrower where it is placed ({w})");
    // A wake that writes nothing leaves no layout to do.
    let mut wrote = Vec::new();
    for _ in 0..4 {
        about_to_wait(&mut app);
        wrote.push(app.has_pending_layout());
        frame(&mut app);
    }
    assert_eq!(wrote, [false; 4], "settled where it was placed");
}

/// **Fails before the review of #3690's fix:** the `max-width` the placement
/// writes hid a caller's own `max-width` in viewport units, so a window made
/// narrower than the dropdown left it as wide as it was. A resize measures
/// it again under the caller's rules, as its `width` once let them clamp.
#[test]
fn a_callers_viewport_max_width_holds_through_a_resize() {
    let mut app = words_page(
        "padding: 40px 20px",
        100,
        "500px",
        ".rinch-popover__dropdown { max-width: calc(100vw - 40px); }",
    );
    let (_, _, w, _) = dropdown(&app);
    assert!((w - 500.0).abs() < 0.5, "premise: its width at 800px ({w})");
    resize(&mut app, 400, 600);
    frame(&mut app);
    let (_, _, w, _) = dropdown(&app);
    assert!(
        (w - 360.0).abs() < 0.5,
        "the caller's max-width at 400px: {w}"
    );
}
