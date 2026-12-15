//! `<html>`'s style in a window, now that its `computed_style` is its
//! cascaded style (#3190, PR #3498).
//!
//! - #3500: `<html>` restyled to `display: none` hides the whole page, as in
//!   Chrome: nothing is painted and a click reaches nothing. It used to keep
//!   every box where it was, painted and clickable.
//! - #3501: `html { overflow-y: auto }` over a `visible` body scrolls the
//!   page: the wheel moves the page scroller (`<body>`, the viewport's
//!   stand-in), and the content moves on screen. It used to scroll `<html>`,
//!   whose offset nothing paints, so nothing moved.

use rinch::prelude::*;
use rinch::testing::TestApp;

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// A 100x50 red box at the origin that counts its clicks, under `css`.
fn clickable_box(
    css: &'static str,
    clicks: Signal<u32>,
) -> impl FnOnce(&mut RenderScope) -> NodeHandle {
    move |__scope: &mut RenderScope| {
        rsx! {
            div {
                style { {format!("body {{ margin: 0; }} #box {{ width: 100px; height: 50px; background: red; }} {css}")} }
                div { id: "box", onclick: move || clicks.update(|n| *n += 1) }
            }
        }
    }
}

#[test]
fn html_restyled_to_display_none_hides_the_page_and_shows_it_again() {
    let clicks = Signal::new(0);
    let mut app = TestApp::builder(clickable_box("html.gone { display: none }", clicks))
        .size(200, 100)
        .mount();
    assert_eq!(app.frame().unwrap().pixel(10, 10), RED, "positive control");
    app.click(10.0, 10.0);
    assert_eq!(clicks.get(), 1, "positive control: the box takes a click");

    app.query("html").unwrap().set_attribute("class", "gone");
    app.settle();
    let frame = app.frame().unwrap();
    assert_eq!(frame.pixel(10, 10), WHITE, "the box is not painted");
    assert_eq!(frame.pixel(99, 49), WHITE, "the box is not painted");
    app.click(10.0, 10.0);
    assert_eq!(clicks.get(), 1, "a click reaches nothing");

    app.query("html").unwrap().set_attribute("class", "");
    app.settle();
    assert_eq!(app.frame().unwrap().pixel(10, 10), RED, "the page is back");
    app.click(10.0, 10.0);
    assert_eq!(clicks.get(), 2);
}

/// 300px of red over 300px of blue, in a 100px-tall window, under `css`.
fn tall_page(css: &'static str) -> impl FnOnce(&mut RenderScope) -> NodeHandle {
    move |__scope: &mut RenderScope| {
        rsx! {
            div {
                style { {format!("body {{ margin: 0; }} #red {{ height: 300px; background: red; }} #blue {{ height: 300px; background: blue; }} {css}")} }
                div { id: "red" }
                div { id: "blue" }
            }
        }
    }
}

#[test]
fn htmls_overflow_scrolls_the_page_and_the_content_moves() {
    let mut app = TestApp::builder(tall_page(
        "html { overflow-y: auto } body { overflow: visible }",
    ))
    .size(200, 100)
    .mount();
    assert_eq!(app.frame().unwrap().pixel(50, 50), RED, "positive control");

    app.wheel(50.0, 50.0, 0.0, 400.0);
    app.settle();
    assert_eq!(
        app.query("html").unwrap().scroll_top(),
        0.0,
        "<html> never scrolls"
    );
    assert_eq!(
        app.query("body").unwrap().scroll_top(),
        400.0,
        "the page scroller does"
    );
    assert_eq!(
        app.frame().unwrap().pixel(50, 50),
        BLUE,
        "and the content moved"
    );
}

/// `html { overflow: hidden }` stops the page scrolling, as in Chrome.
#[test]
fn a_hidden_html_stops_the_page_scrolling() {
    let mut app = TestApp::builder(tall_page("html { overflow: hidden }"))
        .size(200, 100)
        .mount();
    app.wheel(50.0, 50.0, 0.0, 400.0);
    app.settle();
    assert_eq!(app.query("body").unwrap().scroll_top(), 0.0);
    assert_eq!(app.frame().unwrap().pixel(50, 50), RED);
}
