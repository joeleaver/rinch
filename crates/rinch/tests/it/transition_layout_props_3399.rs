//! `min-*`/`max-*`, the insets, the gaps and `flex-basis` transition
//! (#3399), as in Chrome: between two lengths, two percentages, or a length
//! and a percentage (as a `calc()`). A keyword against a length — `auto`,
//! `none`, a gap's `normal` — does not interpolate, and the new value
//! applies at once. Every one of these used to apply at once.
//!
//! Each case runs a `linear` 200ms transition and reads it 100ms in, so the
//! expected value is the exact midpoint. Chrome gives the same numbers for
//! the same documents.

use rinch::prelude::*;
use rinch::testing::TestApp;
use std::time::Duration;

fn assert_near(what: &str, got: f32, want: f32) {
    assert!((got - want).abs() < 0.5, "{what}: {got}, want {want}");
}

/// Mounts `#e` inside a 200×200 `#cb`, styled `common` plus `from`, then
/// switches it to `to` and returns the app 100ms into the transition.
/// `#e` holds two 10×10 children, `.c`, for the gap cases.
fn halfway(common: &'static str, from: &'static str, to: &'static str) -> TestApp {
    let on = Signal::new(false);
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
        rsx! {
            div { id: "cb", style: "position:relative;width:200px;height:200px",
                div { id: "e",
                      style: {move || format!("{common}; {}", if on.get() { to } else { from })},
                    div { class: "c", style: "width:10px;height:10px;flex:none" }
                    div { class: "c", style: "width:10px;height:10px;flex:none" }
                }
            }
        }
    });
    app.settle();
    on.set(true);
    app.settle();
    app.advance_time(Duration::from_millis(100));
    app
}

const MIN_W: &str = "width:0;height:10px;transition:min-width 200ms linear";

#[test]
fn min_width_eases() {
    let app = halfway(MIN_W, "min-width:50px", "min-width:150px");
    assert_near("50px → 150px", app.bounds("#e").width, 100.0);
    // 20% → 60% of 200px: 40%, 80px.
    let app = halfway(MIN_W, "min-width:20%", "min-width:60%");
    assert_near("20% → 60%", app.bounds("#e").width, 80.0);
    // 40px → 50%: calc(20px + 25%), 70px.
    let app = halfway(MIN_W, "min-width:40px", "min-width:50%");
    assert_near("40px → 50%", app.bounds("#e").width, 70.0);
    // `auto` against a length does not interpolate.
    let app = halfway(MIN_W, "min-width:auto", "min-width:120px");
    assert_near("auto → 120px, at once", app.bounds("#e").width, 120.0);
}

#[test]
fn min_height_eases() {
    let common = "height:0;transition:min-height 200ms linear";
    let app = halfway(common, "min-height:10%", "min-height:50%");
    assert_near("10% → 50%", app.bounds("#e").height, 60.0);
}

const MAX_W: &str = "width:300px;height:10px;transition:max-width 200ms linear";

#[test]
fn max_width_eases() {
    let app = halfway(MAX_W, "max-width:200px", "max-width:100px");
    assert_near("200px → 100px", app.bounds("#e").width, 150.0);
    // 100% → 50% of 200px: 75%, 150px.
    let app = halfway(MAX_W, "max-width:100%", "max-width:50%");
    assert_near("100% → 50%", app.bounds("#e").width, 150.0);
    // `none` against a length does not interpolate.
    let app = halfway(MAX_W, "max-width:none", "max-width:100px");
    assert_near("none → 100px, at once", app.bounds("#e").width, 100.0);
}

#[test]
fn max_height_eases() {
    let common = "height:300px;transition:max-height 200ms linear";
    let app = halfway(common, "max-height:20px", "max-height:50%");
    // calc(10px + 25%) of 200px: 60px.
    assert_near("20px → 50%", app.bounds("#e").height, 60.0);
}

const ABS: &str = "position:absolute;width:10px;height:10px;transition:inset 200ms linear";

/// The `inset` shorthand in `transition-property` covers all four sides.
#[test]
fn the_insets_ease() {
    let app = halfway(ABS, "left:0;top:0", "left:100px;top:40px");
    let cb = app.bounds("#cb");
    let e = app.bounds("#e");
    assert_near("left 0 → 100px", e.x - cb.x, 50.0);
    assert_near("top 0 → 40px", e.y - cb.y, 20.0);
    // 10% → 50% of 200px: 30%, 60px.
    let app = halfway(ABS, "top:10%;left:0", "top:50%;left:0");
    assert_near(
        "top 10% → 50%",
        app.bounds("#e").y - app.bounds("#cb").y,
        60.0,
    );
    // `right` and `bottom` place the box from the far edges.
    let app = halfway(ABS, "right:0;bottom:0", "right:20%;bottom:40px");
    let cb = app.bounds("#cb");
    let e = app.bounds("#e");
    assert_near("right 0 → 20%", cb.x + cb.width - (e.x + e.width), 20.0);
    assert_near("bottom 0 → 40px", cb.y + cb.height - (e.y + e.height), 20.0);
    // `auto` against a length does not interpolate.
    let app = halfway(ABS, "left:auto;top:0", "left:80px;top:0");
    assert_near(
        "left auto → 80px, at once",
        app.bounds("#e").x - app.bounds("#cb").x,
        80.0,
    );
}

/// A `relative` box moves by its insets too.
#[test]
fn a_relative_inset_eases() {
    let common = "position:relative;width:10px;height:10px;transition:left 200ms linear";
    let app = halfway(common, "left:0", "left:-60px");
    assert_near(
        "left 0 → -60px",
        app.bounds("#e").x - app.bounds("#cb").x,
        -30.0,
    );
}

/// A relative `display: inline` span is moved on its lines, not by Taffy
/// (#2412), and each frame of its inset transition and animation moves it.
#[test]
fn a_relative_inline_inset_eases() {
    let on = Signal::new(false);
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
        rsx! {
            div { style { "@keyframes nudge{from{top:0}to{top:40px}}" }
                div { id: "cb", style: "width:200px",
                    span { id: "t",
                           style: {move || format!(
                               "position:relative;transition:left 200ms linear;left:{}",
                               if on.get() { "60px" } else { "0" }
                           )},
                        "moving" }
                    " "
                    span { id: "k", style: "position:relative;animation:nudge 200ms linear",
                        "nudged" }
                }
            }
        }
    });
    app.settle();
    let x0 = app.bounds("#t").x;
    let y0 = app.bounds("#k").y;
    on.set(true);
    app.settle();
    app.advance_time(Duration::from_millis(100));
    assert_near("span left 0 → 60px", app.bounds("#t").x - x0, 30.0);
    assert_near(
        "span top 0 → 40px (keyframes)",
        app.bounds("#k").y - y0,
        20.0,
    );
    app.advance_time(Duration::from_millis(200));
    assert_near("span left at the end", app.bounds("#t").x - x0, 60.0);
}

/// A relative `display: inline` span holding a block is split around it
/// (#513), and its inset also moves the block inside it (#2408), which the
/// layout read-back places. Each tick of its inset transition has to ask for
/// that compute (`move_relative_inline`'s split arm, #3416): moving only its
/// lines left the block where the restyle had put it.
#[test]
fn a_split_relative_inline_inset_eases() {
    let on = Signal::new(false);
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
        rsx! {
            div { id: "cb", style: "width:200px",
                span { id: "t",
                       style: {move || format!(
                           "position:relative;transition:left 200ms linear;left:{}",
                           if on.get() { "60px" } else { "0" }
                       )},
                    "before"
                    div { id: "blk", style: "width:20px;height:10px", }
                    "after" }
            }
        }
    });
    app.settle();
    let x0 = app.bounds("#blk").x;
    on.set(true);
    app.settle();
    app.advance_time(Duration::from_millis(50));
    assert_near("block at a quarter", app.bounds("#blk").x - x0, 15.0);
    app.advance_time(Duration::from_millis(50));
    assert_near("block halfway", app.bounds("#blk").x - x0, 30.0);
    app.advance_time(Duration::from_millis(200));
    assert_near("block at the end", app.bounds("#blk").x - x0, 60.0);
}

/// The second child's offset from the first is 10px plus the gap.
fn gap_of(app: &TestApp, axis_x: bool) -> f32 {
    let c = app.query_all(".c");
    let (a, b) = (app.bounds(&c[0]), app.bounds(&c[1]));
    if axis_x {
        b.x - a.x - 10.0
    } else {
        b.y - a.y - 10.0
    }
}

const ROW_FLEX: &str = "display:flex;width:200px;height:20px;transition:gap 200ms linear";

/// The `gap` shorthand in `transition-property` covers both gaps.
#[test]
fn the_gaps_ease() {
    let app = halfway(ROW_FLEX, "column-gap:0px", "column-gap:40px");
    assert_near("column-gap 0px → 40px", gap_of(&app, true), 20.0);
    // 0% → 20% of 200px: 10%, 20px.
    let app = halfway(ROW_FLEX, "column-gap:0%", "column-gap:20%");
    assert_near("column-gap 0% → 20%", gap_of(&app, true), 20.0);
    let column = "display:flex;flex-direction:column;width:20px;height:200px;\
                  transition:gap 200ms linear";
    let app = halfway(column, "row-gap:10px", "row-gap:30px");
    assert_near("row-gap 10px → 30px", gap_of(&app, false), 20.0);
    // `normal` (laid out as 0) against a length does not interpolate.
    let app = halfway(ROW_FLEX, "column-gap:normal", "column-gap:40px");
    assert_near(
        "column-gap normal → 40px, at once",
        gap_of(&app, true),
        40.0,
    );
}

#[test]
fn flex_basis_eases() {
    // `#e` is the flex item, in a 200px-wide flex container.
    let common = "display:flex;width:200px;height:10px";
    let item = |from: &'static str, to: &'static str| {
        let on = Signal::new(false);
        let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
            rsx! {
                div { id: "cb", style: common,
                    div { id: "e",
                          style: {move || format!(
                              "flex-grow:0;flex-shrink:0;height:10px;\
                               transition:flex-basis 200ms linear; {}",
                              if on.get() { to } else { from }
                          )} }
                }
            }
        });
        app.settle();
        on.set(true);
        app.settle();
        app.advance_time(Duration::from_millis(100));
        app.bounds("#e").width
    };
    assert_near(
        "50px → 150px",
        item("flex-basis:50px", "flex-basis:150px"),
        100.0,
    );
    // 10% → 50% of 200px: 30%, 60px.
    assert_near("10% → 50%", item("flex-basis:10%", "flex-basis:50%"), 60.0);
    // `auto` against a length does not interpolate (the empty item's `auto`
    // basis is its content's 0).
    assert_near(
        "auto → 120px, at once",
        item("flex-basis:auto", "flex-basis:120px"),
        120.0,
    );
}

/// A shorthand covers its longhands (`padding` here), and the last item
/// naming a property decides its timing: a later `padding-left` overrides
/// the shorthand, and a later `all 0s` turns the transition off.
#[test]
fn a_shorthand_covers_its_longhands_and_the_last_item_wins() {
    let common =
        "width:10px;height:10px;transition:padding 1000ms linear, padding-left 200ms linear";
    let app = halfway(common, "padding:0", "padding:40px");
    assert_near(
        "padding-left, 200ms",
        app.bounds(".c").x - app.bounds("#e").x,
        20.0,
    );
    assert_near(
        "padding-top, 1000ms",
        app.bounds(".c").y - app.bounds("#e").y,
        4.0,
    );
    let off = "height:10px;transition:width 200ms linear, all 0s";
    let app = halfway(off, "width:0px", "width:100px");
    assert_near("width, at once", app.bounds("#e").width, 100.0);
}

/// An `@keyframes` animation of an inset eases the same way.
#[test]
fn a_keyframed_inset_animates() {
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
        rsx! {
            div { style { "@keyframes slide{from{left:0}to{left:50%}}" }
                div { id: "cb", style: "position:relative;width:200px;height:200px",
                    div { id: "e",
                          style: "position:absolute;width:10px;height:10px;\
                                  animation:slide 200ms linear" }
                }
            }
        }
    });
    app.settle();
    app.advance_time(Duration::from_millis(100));
    assert_near(
        "left 0 → 50%",
        app.bounds("#e").x - app.bounds("#cb").x,
        50.0,
    );
}

/// `NodeHandle::set_style` of an inset takes a fast path that skips the
/// cascade (#280); on a node whose `transition` covers the inset it declines,
/// so the move reaches the cascade and eases.
#[test]
fn an_inset_set_through_set_style_eases() {
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
        rsx! {
            div { id: "cb", style: "position:relative;width:200px;height:200px",
                div { id: "e",
                      style: "position:absolute;left:0;top:0;width:10px;height:10px;\
                              transition:left 200ms linear" }
            }
        }
    });
    app.settle();
    app.query("#e").unwrap().set_style("left", "100px");
    app.settle();
    app.advance_time(Duration::from_millis(100));
    assert_near(
        "left 0 → 100px",
        app.bounds("#e").x - app.bounds("#cb").x,
        50.0,
    );
}

/// An inset written through `set_style` while its transition runs, under a
/// `transition` whose last item for it is `0s`, cancels the running
/// transition and stands: the fast path declines for any item naming an
/// inset, so the write takes the cascade, which does the cancelling.
#[test]
fn an_inset_set_under_a_zero_item_cancels_the_running_transition() {
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
        rsx! {
            div { id: "cb", style: "position:relative;width:200px;height:200px",
                div { id: "e",
                      style: "position:absolute;left:0;top:0;width:10px;height:10px;\
                              transition:left 200ms linear" }
            }
        }
    });
    app.settle();
    let e = app.query("#e").unwrap();
    e.set_style("left", "100px");
    app.settle();
    app.advance_time(Duration::from_millis(100));
    e.set_style("transition", "left 200ms linear, all 0s");
    app.settle();
    e.set_style("left", "20px");
    app.settle();
    let at = |app: &TestApp| app.bounds("#e").x - app.bounds("#cb").x;
    assert_near("left 20px, at once", at(&app), 20.0);
    app.advance_time(Duration::from_millis(200));
    assert_near("left 20px, after", at(&app), 20.0);
}
