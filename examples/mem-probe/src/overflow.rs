//! `--overflow none|auto|hidden|clip [--rows N] [--transform CSS]`: what
//! making a window-sized box an overflow container costs the heap (issue
//! #3660), headless.
//!
//! Mounts, in `rinch::testing::TestApp` (software painter, 1180x1060, the
//! window rinchmon measured #3660 in), a document shaped like a system
//! monitor's overview: one grid that fills the window and holds ten cards
//! of keyed rows (`N` in all, default 300), with `overflow-y` set to the
//! mode (`none` leaves it unset). At 300 rows the content fits, so nothing
//! scrolls. It settles, then changes every row's figure once a step, as the
//! monitor's samples do, and prints one JSON line:
//!
//! - `heap_kb`: the live heap after the last step;
//! - `peak_kb`: the most heap any step had live at once.
//!
//! `--transform` sets the grid's CSS `transform` (`"rotate(180deg)"`,
//! `"scaleX(-1)"`, `"rotate(90deg)"`): a container turned by a right angle
//! or flipped clips whole pixels just as an upright one does (#3737).
//!
//! Compare a mode's figures with `none`'s: the difference is what the
//! overflow container costs. Both are the counting allocator's bytes,
//! deterministic for one build.

use crate::heap;
use rinch::prelude::*;
use rinch::testing::TestApp;

/// rinchmon's window when #3660 was measured.
const WINDOW: (u32, u32) = (1180, 1060);
const CARDS: usize = 10;
const STEPS: usize = 12;

pub fn run(mode: &str, rows: usize, transform: Option<&str>) -> Result<(), String> {
    let overflow = match mode {
        "none" => String::new(),
        "auto" | "hidden" | "clip" => format!("; overflow-y: {mode}"),
        other => {
            return Err(format!(
                "no --overflow mode {other} (none, auto, hidden, clip)"
            ));
        }
    };
    let transform_css = transform.map_or(String::new(), |t| format!("; transform: {t}"));
    let tick = Signal::new(0usize);
    let per_card = rows.div_ceil(CARDS);
    let grid_style = format!(
        "display: grid; grid-template-columns: repeat(5, 1fr); gap: 8px; padding: 8px; \
         box-sizing: border-box; height: calc(100vh - 40px); font: 9px sans-serif{overflow}{transform_css}"
    );
    let mut app = TestApp::builder(move |__scope: &mut RenderScope| {
        let style = grid_style.clone();
        rsx! {
          div {
            div { style: "height: 40px; font: 14px sans-serif", "Overview" }
            div {
                style: style,
                for c in (0..CARDS).collect::<Vec<usize>>() {
                    div {
                        key: c,
                        style: "border: 1px solid #ccc; border-radius: 6px; padding: 4px",
                        h3 { style: "margin: 0; font-size: 11px", {format!("Card {c}")} }
                        for r in (0..per_card).collect::<Vec<usize>>() {
                            div {
                                key: r,
                                style: "display: flex; gap: 4px; height: 9px",
                                span { {format!("proc {c}-{r}")} }
                                span { {move || format!("{}%", (r + tick.get()) % 100)} }
                            }
                        }
                    }
                }
            }
          }
        }
    })
    .size(WINDOW.0, WINDOW.1)
    .mount();
    app.settle();
    let mut peak = 0;
    for _ in 0..STEPS {
        heap::reset_peak();
        tick.update(|t| *t += 1);
        app.settle();
        peak = peak.max(heap::live_and_peak().1);
    }
    let (live, _) = heap::live_and_peak();
    let kb = |bytes: usize| bytes as f64 / 1024.0;
    println!(
        "{{\"probe\":\"overflow\",\"mode\":\"{mode}\",\"rows\":{rows},\"transform\":{:?},\
         \"heap_kb\":{:.0},\"peak_kb\":{:.0}}}",
        transform.unwrap_or("none"),
        kb(live),
        kb(peak),
    );
    drop(app);
    Ok(())
}
