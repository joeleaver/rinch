//! `TestApp::computed_style` reads SVG's paint and geometry properties
//! (#3333), in their CSS spelling, a transition's value as it runs included.
//! They were `serde(skip)`ped out of the computed style's JSON, so every
//! one read `None`.

use rinch::prelude::*;
use rinch::testing::TestApp;
use std::time::Duration;

/// The issue's own repro.
#[test]
fn a_paths_stroke_properties_read() {
    let mut app = TestApp::mount(|__scope: &mut RenderScope| {
        rsx! {
            svg { viewBox: "0 0 10 10",
                path { id: "p", d: "M0 5 H10", pathLength: "100",
                       style: "stroke: red; stroke-dasharray: 100 200; stroke-dashoffset: 40" }
            }
        }
    });
    app.settle();
    let read = |name: &str| app.computed_style("#p", name);
    assert_eq!(read("stroke-dashoffset").as_deref(), Some("40px"));
    assert_eq!(read("stroke_dasharray").as_deref(), Some("100px, 200px"));
    assert_eq!(read("stroke").as_deref(), Some("#ff0000"));
    assert_eq!(read("d").as_deref(), Some(r#"path("M 0 5 H 10")"#));
}

/// A `stroke-dashoffset` transition, eased by `advance_time`: half-way it
/// reads half-way.
#[test]
fn a_stroke_dashoffset_transition_reads_as_it_runs() {
    let on = Signal::new(false);
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
        rsx! {
            svg { viewBox: "0 0 10 10",
                circle { id: "c", r: "4", stroke: "green",
                    style: {move || format!(
                        "transition: stroke-dashoffset 200ms linear; stroke-dashoffset: {}",
                        if on.get() { "40px" } else { "0px" }
                    )}
                }
            }
        }
    });
    app.settle();
    assert_eq!(
        app.computed_style("#c", "stroke-dashoffset").as_deref(),
        Some("0px")
    );
    on.set(true);
    app.settle();
    app.advance_time(Duration::from_millis(100));
    let mid = app.computed_style("#c", "stroke-dashoffset").unwrap();
    let px: f32 = mid.strip_suffix("px").unwrap().parse().unwrap();
    assert!(px > 0.0 && px < 40.0, "mid-way: {mid}");
    app.advance_time(Duration::from_millis(200));
    assert_eq!(
        app.computed_style("#c", "stroke-dashoffset").as_deref(),
        Some("40px")
    );
}
