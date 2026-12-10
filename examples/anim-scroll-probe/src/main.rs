//! A history graph scrolled by a CSS animation, the shape that made #3318:
//! rinchmon's graphs move by `transform: translateX` at less than a device
//! pixel a second, and rinch used to paint them at the display's full rate.
//!
//! One 600-sample `<polyline>` (drawn twice, so the scroll wraps without a
//! seam) slides left one sample a second: 0.6 CSS px a second. Nothing else
//! on the page changes.
//!
//! Measure paints a second with `RINCH_PERF=1` (one `[PERF] frame` line per
//! presented frame on stderr) and the process's CPU time over the same
//! window; `RINCH_RENDERER=software` selects the software renderer.
//!
//! ```text
//! RINCH_PERF=1 cargo run --release -p anim-scroll-probe 2>&1 | grep -c '^\[PERF\] frame'
//! ```

use rinch::prelude::*;
use std::fmt::Write as _;

/// Samples in the history.
const SAMPLES: usize = 600;
/// CSS px a sample takes: the 600 samples fill 360px.
const SAMPLE_PX: f32 = 0.6;

/// A deterministic, graph-like series in `0..100`.
fn points() -> String {
    let mut out = String::new();
    for copy in 0..2 {
        for i in 0..SAMPLES {
            let x = (copy * SAMPLES + i) as f32;
            let t = i as f32 / SAMPLES as f32 * std::f32::consts::TAU;
            let y = 50.0 + 30.0 * (3.0 * t).sin() + 12.0 * (17.0 * t).sin();
            let _ = write!(out, "{x},{y:.1} ");
        }
    }
    out
}

#[component]
fn app() -> NodeHandle {
    let width = SAMPLES as f32 * SAMPLE_PX;
    let css = format!(
        "@keyframes scroll {{ from {{ transform: translateX(0px); }} \
                             to {{ transform: translateX(-{width}px); }} }}
         .graph {{ width: {width}px; height: 120px; overflow: hidden; \
                   background: #10141a; border-radius: 6px; }}
         .strip {{ width: {strip}px; height: 120px; \
                   animation: scroll {SAMPLES}s linear infinite; }}",
        strip = 2.0 * width,
    );
    let view_box = format!("0 0 {} 100", 2 * SAMPLES);
    let pts = points();
    rsx! {
        div { style: "padding: 24px; font-family: sans-serif; background: #f4f5f7; height: 100vh;",
            style { {css} }
            p { "cpu, one sample a second" }
            div { class: "graph",
                div { class: "strip",
                    svg {
                        width: "100%", height: "100%",
                        view_box: view_box.clone(),
                        preserve_aspect_ratio: "none",
                        polyline {
                            points: pts.clone(),
                            fill: "none", stroke: "#4fc3f7", stroke_width: "1.5",
                            vector_effect: "non-scaling-stroke",
                        }
                    }
                }
            }
        }
    }
}

fn main() {
    App::new(app)
        .title("anim-scroll-probe")
        .size(480, 240)
        .run();
}
