//! #2727: in an option list, a hovered option, the selected option and a plain
//! option are three different colours, in the light scheme and in the dark one.
//!
//! The theme used to give `--rinch-color-option-hover` and
//! `--rinch-color-option-selected` the same value in the light scheme (both
//! `primary-color-0`), so the option under the pointer looked selected; and in
//! the dark scheme `option-selected` was `default-hover` (both `dark-4`), so a
//! hovered default control looked like a selected option.
//!
//! This reads what a real cascade **paints**: the real theme sheet and the real
//! component sheet, a `Select`'s option classes, a real `:hover` (the pointer
//! moved onto the option), the frame the window presented
//! (`TestApp::frame`). A token-string comparison would miss a component rule
//! that stops using the tokens, or two different `var()`s that resolve to one
//! colour.
//!
//! Until `TestApp::frame` (#3200) this built its document by hand, drove
//! `update_hover` itself, changed the viewport so the second layout could not
//! return early, and painted with its own `TinySkiaPainter`.
//!
//! Set `RINCH_2727_PPM=<dir>` to also write each scheme's render as a PPM.

use rinch::prelude::*;
use rinch::testing::{Frame, TestApp};

const ROW: f32 = 30.0;
const WIDTH: f32 = 200.0;

/// The rows, top to bottom. Each is one option of a Select's list (inside its
/// panel background), except the last, a box painted `default-hover`.
const ROWS: [(&str, &str); 5] = [
    ("plain", "rinch-select__option"),
    ("hovered", "rinch-select__option"),
    (
        "highlighted",
        "rinch-select__option rinch-select__option--highlighted",
    ),
    (
        "selected",
        "rinch-select__option rinch-select__option--selected",
    ),
    ("default-hover", "default-hover"),
];

/// The rows painted in `dark`'s scheme, the pointer on the `hovered` one.
fn render(dark: bool) -> (TestApp, Frame) {
    let theme = rinch_theme::Theme {
        dark_mode: dark,
        ..Default::default()
    };
    let css = format!(
        "{}\n{}\n
         html, body {{ margin: 0; }}
         .panel {{ position: absolute; left: 0; top: 0; width: {WIDTH}px;
                   background-color: var(--rinch-color-body); }}
         .panel > div {{ height: {ROW}px; padding: 0; margin: 0; }}
         .default-hover {{ background-color: var(--rinch-color-default-hover); }}",
        rinch_theme::generate_theme_css(&theme),
        rinch_components::generate_component_css(),
    );
    // Options without text, one fixed-height row each, so the sample point is
    // the option's own background and nothing else.
    let mut app = TestApp::builder(move |__scope: &mut RenderScope| {
        rsx! {
            div {
                style { {css} }
                div { class: "panel",
                    for (name, class) in ROWS {
                        div { key: name, id: name, class: class }
                    }
                }
            }
        }
    })
    .size(240, 200)
    .mount();
    app.hover("#hovered");
    let frame = app.frame().expect("the window is shown");
    (app, frame)
}

fn pixel(frame: &Frame, x: u32, y: u32) -> [u8; 3] {
    let [r, g, b, _] = frame.pixel(x, y);
    [r, g, b]
}

fn dump(frame: &Frame, scheme: &str) {
    let Ok(dir) = std::env::var("RINCH_2727_PPM") else {
        return;
    };
    let (w, h) = (frame.width(), (ROW * ROWS.len() as f32) as u32);
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    for y in 0..h {
        for x in 0..w {
            out.extend_from_slice(&pixel(frame, x, y));
        }
    }
    std::fs::write(format!("{dir}/option-states-{scheme}.ppm"), out).unwrap();
}

fn check(dark: bool) {
    let scheme = if dark { "dark" } else { "light" };
    let (app, frame) = render(dark);
    dump(&frame, scheme);
    let colours: Vec<(&str, [u8; 3])> = ROWS
        .iter()
        .map(|(name, _)| {
            let (x, y) = app.center(format!("#{name}"));
            (*name, pixel(&frame, x as u32, y as u32))
        })
        .collect();
    assert_eq!(
        app.bounds("#selected").y,
        ROW * 3.0,
        "the rows are where the fixture puts them"
    );
    let of = |name: &str| colours.iter().find(|(n, _)| *n == name).unwrap().1;
    let report = format!("{scheme} scheme, painted: {colours:?}");

    // The hover and the keyboard highlight are one kind of "here" (#434).
    assert_eq!(of("hovered"), of("highlighted"), "{report}");
    assert_ne!(of("hovered"), of("plain"), "hover shows nothing; {report}");
    assert_ne!(
        of("selected"),
        of("plain"),
        "selection shows nothing; {report}"
    );
    assert_ne!(
        of("hovered"),
        of("selected"),
        "a hovered option looks selected; {report}"
    );
    assert_ne!(
        of("default-hover"),
        of("selected"),
        "a hovered default control looks like a selected option; {report}"
    );
}

#[test]
fn light_scheme_option_states_are_distinct() {
    check(false);
}

#[test]
fn dark_scheme_option_states_are_distinct() {
    check(true);
}
