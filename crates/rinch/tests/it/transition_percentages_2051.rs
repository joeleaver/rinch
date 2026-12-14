//! A transition starts between two values of any length-like kinds (#2051):
//! percentage → percentage, length ↔ percentage (as a `calc()`, #767), and
//! from the unitless `0` to a percentage, on every property the transition
//! differ handles. Chrome eases all of them. The differ used to start one on
//! `width`/`height`/`margin` only between two lengths, and compared padding
//! and corner radii by their pixel part, which reads a percentage as 0, so
//! each of these jumped to its end value.
//!
//! Every case runs a `linear` 200ms transition and reads it 100ms in, so
//! the expected value is the exact midpoint.

use rinch::prelude::*;
use rinch::testing::TestApp;
use std::time::Duration;

fn assert_near(what: &str, got: f32, want: f32) {
    assert!(
        (got - want).abs() < 0.5,
        "{what}: {got}, want {want} (half-way)"
    );
}

/// The issue's own repro: a meter whose fill is a percentage of its track
/// eases exactly as a fill in pixels does. With the track 200px wide, `w%`
/// is `2w` px, so at every instant the percentage bar is twice the pixel bar.
#[test]
fn a_percentage_meter_fill_eases_like_a_pixel_one() {
    let w = Signal::new(20);
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
        rsx! {
            div { style { ".x{transition:width 250ms ease-out}" }
                div { style: "display:flex;width:200px;height:10px",
                    div { id: "pct", class: "x", style: {move || format!("width: {}%", w.get())} }
                }
                div { style: "display:flex;width:200px;height:10px",
                    div { id: "px", class: "x", style: {move || format!("width: {}px", w.get())} }
                }
            }
        }
    });
    app.settle();
    w.set(100);
    app.settle();
    assert_near("#pct at the start", app.bounds("#pct").width, 40.0);
    app.advance_time(Duration::from_millis(100));
    let px = app.bounds("#px").width;
    let pct = app.bounds("#pct").width;
    assert!(px > 20.5 && px < 99.5, "#px is easing: {px}");
    // Bounds are whole device pixels, and doubling #px doubles its rounding.
    assert!(
        (pct - 2.0 * px).abs() <= 2.0,
        "#pct ({pct}) is twice #px ({px})"
    );
    app.advance_time(Duration::from_millis(200));
    assert_near("#pct at the end", app.bounds("#pct").width, 200.0);
}

/// A length against a percentage, both ways, interpolates as a `calc()`:
/// `40px` → `50%` of 200px is `calc(20px + 25%)` = 70px half-way, as in
/// Chrome, and `50%` → `40px` passes the same point.
#[test]
fn a_width_between_a_length_and_a_percentage_eases_as_a_calc() {
    let on = Signal::new(false);
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
        rsx! {
            div { style { ".x{transition:width 200ms linear;height:10px}" }
                div { style: "width:200px",
                    div { id: "up", class: "x",
                          style: {move || if on.get() { "width: 50%" } else { "width: 40px" }} }
                    div { id: "down", class: "x",
                          style: {move || if on.get() { "width: 40px" } else { "width: 50%" }} }
                }
            }
        }
    });
    app.settle();
    on.set(true);
    app.settle();
    app.advance_time(Duration::from_millis(100));
    assert_near("40px → 50%", app.bounds("#up").width, 70.0);
    assert_near("50% → 40px", app.bounds("#down").width, 70.0);
    app.advance_time(Duration::from_millis(200));
    assert_near("40px → 50% at the end", app.bounds("#up").width, 100.0);
    assert_near("50% → 40px at the end", app.bounds("#down").width, 40.0);
}

/// `height` from one percentage to another, of a 100px-tall parent.
#[test]
fn a_percentage_height_eases() {
    let on = Signal::new(false);
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
        rsx! {
            div { style: "height:100px;width:50px",
                div { id: "h",
                      style: {move || format!(
                          "transition: height 200ms linear; height: {}",
                          if on.get() { "80%" } else { "20%" }
                      )} }
            }
        }
    });
    app.settle();
    on.set(true);
    app.settle();
    app.advance_time(Duration::from_millis(100));
    assert_near("20% → 80%", app.bounds("#h").height, 50.0);
}

/// `padding: 0` → `10%` (of the 200px containing block): the inner box sits
/// 10px in half-way. The differ compared padding by its pixel part, so the
/// change read as `0 → 0` and started nothing.
#[test]
fn padding_from_zero_to_a_percentage_eases() {
    let on = Signal::new(false);
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
        rsx! {
            div { style: "width:200px",
                div { id: "outer",
                      style: {move || format!(
                          "transition: padding-left 200ms linear; padding-left: {}",
                          if on.get() { "10%" } else { "0" }
                      )},
                    div { id: "inner", style: "height:10px" }
                }
            }
        }
    });
    app.settle();
    on.set(true);
    app.settle();
    app.advance_time(Duration::from_millis(100));
    let offset = app.bounds("#inner").x - app.bounds("#outer").x;
    assert_near("padding-left 0 → 10%", offset, 10.0);
}

/// `margin-left` from `0` to a percentage, and from one percentage to
/// another, of a 200px containing block.
#[test]
fn a_percentage_margin_eases() {
    let on = Signal::new(false);
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
        rsx! {
            div { style { ".m{transition:margin-left 200ms linear;height:10px;width:10px}" }
                div { id: "cb", style: "width:200px",
                    div { id: "from-zero", class: "m",
                          style: {move || if on.get() { "margin-left: 25%" } else { "margin-left: 0" }} }
                    div { id: "pct", class: "m",
                          style: {move || if on.get() { "margin-left: 30%" } else { "margin-left: 10%" }} }
                }
            }
        }
    });
    app.settle();
    on.set(true);
    app.settle();
    app.advance_time(Duration::from_millis(100));
    let left = app.bounds("#cb").x;
    assert_near("0 → 25%", app.bounds("#from-zero").x - left, 25.0);
    assert_near("10% → 30%", app.bounds("#pct").x - left, 40.0);
}

/// A corner radius from `0` to `50%`: half-way it is `25%`. Compared by its
/// pixel part, the change was none and the corner jumped to `50%`.
#[test]
fn a_percentage_border_radius_eases() {
    let on = Signal::new(false);
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
        rsx! {
            div { id: "r",
                  style: {move || format!(
                      "width: 40px; height: 40px; transition: border-radius 200ms linear; \
                       border-radius: {}",
                      if on.get() { "50%" } else { "0" }
                  )} }
        }
    });
    app.settle();
    on.set(true);
    app.settle();
    app.advance_time(Duration::from_millis(100));
    // `0` computes to a length, so `0` → `50%` runs as a `calc()`: half-way
    // `calc(0px + 25%)`.
    let radius = app.computed_style("#r", "border_radius_top_left").unwrap();
    let value: serde_json::Value = serde_json::from_str(&radius).unwrap();
    let part = |name: &str| value["Calc"][name].as_f64();
    let (px, pct) = (part("px"), part("pct"));
    assert!(
        px.is_some_and(|px| px.abs() < 0.01) && pct.is_some_and(|pct| (pct - 0.25).abs() < 0.005),
        "0 → 50% half-way: {radius}"
    );
}

/// A running transition retargeted to a value it cannot interpolate to
/// (`auto`) is cancelled, and the box takes its new size at once, as in
/// Chrome (css-transitions-1 §3 item 4.2). The differ saw no change between
/// a length and `auto`, so the running transition went on writing its
/// lengths over the `auto` box until it finished at 100px.
#[test]
fn a_width_retargeted_to_auto_cancels_the_running_transition() {
    let auto = Signal::new(false);
    let wide = Signal::new(false);
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
        rsx! {
            div { style: "width:200px",
                div { id: "w",
                      style: {move || format!(
                          "height: 10px; transition: width 200ms linear; width: {}",
                          if auto.get() { "auto" } else if wide.get() { "100px" } else { "0px" }
                      )} }
            }
        }
    });
    app.settle();
    wide.set(true);
    app.settle();
    app.advance_time(Duration::from_millis(100));
    assert_near("0px → 100px", app.bounds("#w").width, 50.0);
    auto.set(true);
    app.settle();
    assert_near("auto, at once", app.bounds("#w").width, 200.0);
    app.advance_time(Duration::from_millis(300));
    assert_near("auto, after", app.bounds("#w").width, 200.0);
}
