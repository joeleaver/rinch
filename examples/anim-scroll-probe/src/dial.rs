//! rinchmon's dials, the shape that made #3344: a value arc is a dash along a
//! `pathLength="100"` circle, `transition: stroke-dashoffset 250ms
//! ease-out`, and a new value arrives once a second. Rinch used to draw every
//! display refresh of each 250 ms ease; it now draws only the frames that
//! move a dash end by a quarter of a device pixel or more.
//!
//! Four 80px dials, each stepping by a deterministic 1–6 % a second;
//! `ANIM_PROBE_DIALS=<n>` shows `n` of them instead.

use rinch::prelude::*;

/// Dials on the page: `ANIM_PROBE_DIALS`, or four.
fn dial_count() -> usize {
    std::env::var("ANIM_PROBE_DIALS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4)
}

/// The `k`-th value of dial `d`, in `0..100`: a slow walk of 1–6 % steps.
fn value(d: usize, k: u64) -> f32 {
    let mut v = 40.0 + 10.0 * d as f32;
    for i in 0..k {
        let step = 1.0 + ((i as usize * 7 + d * 13) % 6) as f32;
        v += if (i + d as u64).is_multiple_of(3) {
            -step
        } else {
            step
        };
        v = v.clamp(5.0, 95.0);
    }
    v
}

/// The arc's style for `v`: a dash of `v` path units, the rest a gap.
fn arc_style(v: f32) -> String {
    format!("stroke-dashoffset: {}", 100.0 - v)
}

#[component]
pub fn dials() -> NodeHandle {
    let root = __scope.create_element("div");
    root.set_attribute("style", "display: flex; gap: 16px; margin-top: 12px;");
    let style = __scope.create_element("style");
    style.append_child(&__scope.create_text(
        ".arc { fill: none; stroke: #4fc3f7; stroke-width: 8; stroke-linecap: round; \
                stroke-dasharray: 100; transition: stroke-dashoffset 250ms ease-out; } \
         .track { fill: none; stroke: #263238; stroke-width: 8; }",
    ));
    root.append_child(&style);
    let mut arcs = Vec::new();
    for d in 0..dial_count() {
        let svg = __scope.create_element("svg");
        svg.set_attribute("viewBox", "0 0 100 100");
        svg.set_attribute("style", "width: 80px; height: 80px; display: block;");
        for class in ["track", "arc"] {
            let c = __scope.create_element("circle");
            for (k, v) in [("class", class), ("cx", "50"), ("cy", "50"), ("r", "40")] {
                c.set_attribute(k, v);
            }
            if class == "arc" {
                c.set_attribute("pathLength", "100");
                c.set_attribute("transform", "rotate(-90 50 50)");
                c.set_attribute("style", &arc_style(value(d, 0)));
                arcs.push(c.clone());
            }
            svg.append_child(&c);
        }
        root.append_child(&svg);
    }
    let mut k = 0;
    set_interval(1000, move || {
        k += 1;
        for (d, arc) in arcs.iter().enumerate() {
            arc.set_attribute("style", &arc_style(value(d, k)));
        }
    });
    root
}
