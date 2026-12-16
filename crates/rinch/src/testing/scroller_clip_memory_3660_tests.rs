//! A page-sized scroll container costs no clip-mask memory on the software
//! painter (#3660).
//!
//! rinchmon's overview, a grid of cards holding a few hundred keyed rows
//! under a header, became a scroll container (`overflow-y: auto`), and its
//! live-heap peak rose by about 1.3 MiB, the same at 200 rows as at 2,000.
//! That was the clip's mask: a byte of coverage for every pixel of the
//! scroller, allocated for every frame that painted inside it and pooled
//! between them. Its clip is a whole-pixel rect, which is now a *full* mask
//! that holds no bytes (`paint::skia_painter`, "full masks").
//!
//! `examples/mem-probe --overflow auto|none` measures the heap itself; here
//! the painter's own counters pin it: the scroller's clip is pushed (so the
//! test is about it), and no mask pixel is filled and no mask buffer
//! allocated, whether its content fits or scrolls, on the frames after a
//! sample changes every row.
//!
//! The same holds for a container turned by a right angle or flipped
//! (#3737): its clip still covers whole pixels exactly, though the transform
//! is no longer free of rotation terms.

use rinch_core::Signal;
use rinch_core::dom::RenderScope;
use rinch_dom::perf::{Counter, FrameStats};

use super::TestApp;

const CARDS: usize = 10;

/// The overview at rinchmon's window size, `rows` rows in all, its grid
/// given `overflow-y: overflow` and `transform: transform`. Every row shows
/// a figure the returned signal sets.
fn overview(
    rows: usize,
    overflow: &'static str,
    transform: &'static str,
) -> (TestApp, Signal<u32>) {
    let tick = std::rc::Rc::new(std::cell::Cell::new(None));
    let t = tick.clone();
    let mut app = TestApp::builder(move |scope: &mut RenderScope| {
        let sample = Signal::new(0_u32);
        t.set(Some(sample));
        let root = scope.create_element("div");
        let header = scope.create_element("div");
        header.set_attribute("style", "height: 40px");
        root.append_child(&header);
        let grid = scope.create_element("div");
        grid.set_attribute(
            "style",
            &format!(
                "display: grid; grid-template-columns: repeat(5, 1fr); gap: 8px; \
                 padding: 8px; box-sizing: border-box; height: calc(100vh - 40px); \
                 font: 9px sans-serif; overflow-y: {overflow}; transform: {transform}"
            ),
        );
        root.append_child(&grid);
        for c in 0..CARDS {
            let card = scope.create_element("div");
            card.set_attribute("style", "border: 1px solid #ccc; padding: 4px");
            grid.append_child(&card);
            for r in 0..rows.div_ceil(CARDS) {
                // A process row as rinchmon draws it: a name and a figure.
                let row = scope.create_element("div");
                row.set_attribute("style", "display: flex; gap: 4px; height: 9px");
                row.set_attribute("data-key", &format!("{c}-{r}"));
                let name = scope.create_element("span");
                name.append_child(&scope.create_text(&format!("proc {c}-{r}")));
                row.append_child(&name);
                let figure = scope.create_element("span");
                let text = scope.create_text("");
                figure.append_child(&text);
                row.append_child(&figure);
                card.append_child(&row);
                scope.create_effect(move || {
                    text.set_text(&format!("{}%", (r as u32 + sample.get()) % 100))
                });
            }
        }
        root
    })
    .size(1180, 1060)
    .mount();
    app.settle();
    let sample = tick.get().expect("mounted");
    (app, sample)
}

/// The frames `pump` painted, counted.
fn painted(app: &mut TestApp, pump: impl FnOnce(&mut TestApp)) -> FrameStats {
    app.painted = FrameStats::default();
    app.app.reset_perf();
    pump(app);
    let mut total = std::mem::take(&mut app.painted);
    if let Some(rest) = app.app.end_perf_frame() {
        total.accumulate(&rest);
    }
    total
}

fn expect_no_mask_bytes(what: &str, frames: &FrameStats) {
    assert!(frames.get(Counter::PaintFrames) > 0, "{what}: painted");
    assert!(
        frames.get(Counter::ClipMasks) > 0,
        "{what}: the scroller's clip is pushed"
    );
    assert_eq!(
        frames.get(Counter::ClipMaskPx),
        0,
        "{what}: no clip-mask pixel filled"
    );
    assert_eq!(
        frames.get(Counter::PaintSurfaceAllocs),
        0,
        "{what}: no mask buffer allocated"
    );
}

fn every_row_changes(app: &mut TestApp, sample: Signal<u32>) {
    for step in 1..=3 {
        let frames = painted(app, |app| {
            sample.set(step);
            app.settle();
        });
        expect_no_mask_bytes(&format!("sample {step}"), &frames);
    }
}

#[test]
fn a_scroller_whose_rows_fit_holds_no_mask() {
    let (mut app, sample) = overview(300, "auto", "none");
    every_row_changes(&mut app, sample);
}

#[test]
fn a_scroller_whose_rows_overflow_holds_no_mask() {
    let (mut app, sample) = overview(3000, "auto", "none");
    every_row_changes(&mut app, sample);
}

#[test]
fn a_clipping_container_holds_no_mask() {
    for overflow in ["hidden", "clip"] {
        let (mut app, sample) = overview(300, overflow, "none");
        every_row_changes(&mut app, sample);
    }
}

#[test]
fn a_scroller_turned_by_a_right_angle_or_flipped_holds_no_mask() {
    // Before #3737 the two rotations filled a mask of the scroller's area
    // (`rotate()`'s sine and cosine are never exactly 0, so the transform
    // was not axis-aligned to the old test); the flip already held none.
    for transform in [
        "rotate(180deg)",
        "rotate(90deg)",
        "rotate(-90deg)",
        "scaleX(-1)",
    ] {
        let (mut app, sample) = overview(300, "auto", transform);
        let frames = painted(&mut app, |app| {
            sample.set(1);
            app.settle();
        });
        expect_no_mask_bytes(transform, &frames);
    }
}
