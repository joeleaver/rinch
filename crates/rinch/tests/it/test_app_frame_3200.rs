//! #3200: `TestApp::frame` hands a test the frame the window presented, as
//! RGBA pixels at its physical size, and `TestApp::frame_region` the part an
//! element is painted in.

use rinch::prelude::*;
use rinch::testing::{Frame, TestApp};

const RED: [u8; 4] = [255, 0, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

/// Every pixel of `frame`, as `[r, g, b, a]`.
fn pixels(frame: &Frame) -> impl Iterator<Item = [u8; 4]> + '_ {
    frame.pixels().as_chunks::<4>().0.iter().copied()
}

/// A 40x20 box at (30, 10) whose colour follows `colour`.
fn boxed(colour: Signal<&'static str>) -> impl FnOnce(&mut RenderScope) -> NodeHandle {
    move |__scope: &mut RenderScope| {
        rsx! {
            div {
                style { "body { margin: 0; }" }
                div {
                    id: "box",
                    style: {move || format!(
                        "position: absolute; left: 30px; top: 10px; width: 40px; \
                         height: 20px; background: {}", colour.get()
                    )},
                }
            }
        }
    }
}

#[test]
fn the_frame_is_what_the_window_painted_at_its_physical_size() {
    let colour = Signal::new("rgb(255, 0, 0)");
    let mut app = TestApp::builder(boxed(colour)).size(120, 80).mount();
    let frame = app.frame().expect("a shown window has presented a frame");
    assert_eq!((frame.width(), frame.height()), (120, 80));
    assert_eq!(frame.pixels().len(), 120 * 80 * 4);
    assert_eq!(frame.pixel(30, 10), RED, "the box's first pixel");
    assert_eq!(frame.pixel(69, 29), RED, "the box's last pixel");
    assert_eq!(frame.pixel(70, 29), WHITE, "past its right edge");
    assert_eq!(frame.pixel(29, 10), WHITE, "before its left edge");

    let region = app.frame_region("#box").unwrap();
    assert_eq!((region.width(), region.height()), (40, 20));
    assert!(pixels(&region).all(|p| p == RED), "the box, all of it");

    // A change is in the frame once a turn has painted it.
    colour.set("rgb(0, 0, 255)");
    app.settle();
    assert_eq!(app.frame().unwrap().pixel(40, 20), [0, 0, 255, 255]);
}

#[test]
fn at_scale_two_the_frame_and_a_region_are_in_device_pixels() {
    let mut app = TestApp::builder(boxed(Signal::new("rgb(255, 0, 0)")))
        .size(120, 80)
        .scale_factor(2.0)
        .mount();
    let frame = app.frame().unwrap();
    assert_eq!((frame.width(), frame.height()), (240, 160));
    assert_eq!(frame.pixel(60, 20), RED);
    assert_eq!(frame.pixel(59, 20), WHITE);
    let region = app.frame_region("#box").unwrap();
    assert_eq!((region.width(), region.height()), (80, 40));
    assert!(pixels(&region).all(|p| p == RED));

    app.set_scale_factor(1.0);
    let frame = app.frame().unwrap();
    assert_eq!(
        (frame.width(), frame.height()),
        (120, 80),
        "the new surface"
    );
}

#[test]
fn a_hidden_window_has_no_frame() {
    let mut app = TestApp::builder(boxed(Signal::new("red")))
        .window_props(WindowProps {
            visible: false,
            ..Default::default()
        })
        .mount();
    assert!(app.frame().is_none(), "mounted hidden: nothing presented");
    assert!(app.frame_region("#box").is_none());

    rinch::windows::show_current_window();
    app.settle();
    assert!(app.is_visible());
    assert!(app.frame().is_some(), "shown, it presents");

    rinch::windows::hide_current_window();
    app.settle();
    assert!(!app.is_visible());
    assert!(app.frame().is_none(), "hidden again, it presents nothing");
}

#[test]
fn text_has_ink_in_its_box() {
    let mut app = TestApp::mount(|__scope: &mut RenderScope| {
        rsx! {
            div {
                p { id: "ink", style: "color: black; width: max-content", "Hello" }
                p { id: "blank", style: "color: white; width: max-content", "Hello" }
            }
        }
    });
    app.settle();
    let dark = |frame: Frame| pixels(&frame).filter(|p| p[0] < 128).count();
    assert!(
        dark(app.frame_region("#ink").unwrap()) > 0,
        "black text on white"
    );
    assert_eq!(
        dark(app.frame_region("#blank").unwrap()),
        0,
        "white text on white has none"
    );
}

#[test]
fn the_same_document_paints_the_same_bytes() {
    let paint = || {
        let mut app = TestApp::mount(|__scope: &mut RenderScope| {
            rsx! {
                div {
                    style: "padding: 12px; border-radius: 8px; background: rgb(30, 120, 200)",
                    p { style: "color: white", "Same bytes, every time" }
                }
            }
        });
        app.settle();
        app.frame().unwrap()
    };
    assert_eq!(paint(), paint());
}

#[test]
fn a_region_outside_the_frame_is_empty() {
    let app = TestApp::builder(|__scope: &mut RenderScope| {
        rsx! { div { id: "far", style: "position: absolute; left: 500px; top: 0; width: 10px; height: 10px" } }
    })
    .size(100, 100)
    .mount();
    let region = app.frame_region("#far").unwrap();
    assert_eq!((region.width(), region.height()), (0, 0));
}
