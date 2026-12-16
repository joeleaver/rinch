//! The choice strategies against Chrome 159's numbers
//! (`docs/design/scroll-snap.md` §1–§2): a 300x200 scroller holding blocks
//! 100, 150, 80, 300, 120, 100 and 100 px tall (tops 0, 100, 250, 330, 630,
//! 750, 850; range 0..=750), the fourth taller than the snapport.

use super::super::geometry::{AxisGeometry, Candidate, Port, candidate};
use super::*;
use crate::computed_style::SnapAlign;

const HEIGHTS: [f64; 7] = [100.0, 150.0, 80.0, 300.0, 120.0, 100.0, 100.0];

fn port(start: f64, len: f64, max: f64) -> Port {
    Port {
        start,
        len,
        bounds: (0.0, max),
    }
}

/// Areas of `heights` stacked from 0, each grown by `margin_top`, aligned
/// `align` on `port`.
fn stack(port: Port, heights: &[f64], align: SnapAlign, margin_top: f64) -> AxisGeometry {
    let mut top = 0.0;
    let mut candidates = Vec::new();
    for (i, h) in heights.iter().enumerate() {
        let c = candidate(&port, (top - margin_top, top + h), align, false).unwrap();
        candidates.push(Candidate {
            area: i as u64,
            ..c
        });
        top += h;
    }
    AxisGeometry { port, candidates }
}

fn base(align: SnapAlign) -> AxisGeometry {
    stack(port(0.0, 200.0, 750.0), &HEIGHTS, align, 0.0)
}

fn end(g: &AxisGeometry, mandatory: bool, at: f64) -> f64 {
    choose_axis(g, mandatory, at, at, SnapStrategy::End, |_| true).offset
}

/// Steps of `strategy`, each `step` px from where the last ended.
fn walk(
    g: &AxisGeometry,
    mandatory: bool,
    from: f64,
    step: f64,
    n: usize,
    s: SnapStrategy,
) -> Vec<f64> {
    let mut at = from;
    let mut seen = vec![at];
    for _ in 0..n {
        at = choose_axis(g, mandatory, at, at + step, s, |_| true).offset;
        seen.push(at);
    }
    seen
}

#[test]
fn end_position_matches_chrome_for_each_alignment() {
    let at = [20.0, 60.0, 200.0, 500.0, 560.0, 800.0];
    let rows = [
        (SnapAlign::Start, [0.0, 100.0, 250.0, 430.0, 630.0, 750.0]),
        (SnapAlign::Center, [0.0, 75.0, 190.0, 430.0, 590.0, 750.0]),
        (SnapAlign::End, [0.0, 50.0, 130.0, 550.0, 550.0, 750.0]),
    ];
    for (align, want) in rows {
        let g = base(align);
        let got: Vec<f64> = at.iter().map(|&v| end(&g, true, v)).collect();
        assert_eq!(got, want, "{align:?}");
    }
    // Inside the covering block's range the offset stands.
    assert_eq!(end(&base(SnapAlign::Start), true, 400.0), 400.0);
    assert_eq!(end(&base(SnapAlign::Start), true, 300.0), 330.0);
    assert_eq!(end(&base(SnapAlign::Center), true, 650.0), 700.0);
}

#[test]
fn end_position_with_scroll_padding_and_margin() {
    // `scroll-padding-top: 20px` on the scroller, `scroll-margin-top: 10px`
    // on each block.
    let g = stack(port(20.0, 180.0, 750.0), &HEIGHTS, SnapAlign::Start, 10.0);
    let got: Vec<f64> = [40.0, 200.0, 560.0]
        .iter()
        .map(|&v| end(&g, true, v))
        .collect();
    assert_eq!(got, [70.0, 220.0, 600.0]);
}

#[test]
fn proximity_snaps_within_a_third_of_the_snapport() {
    let g = base(SnapAlign::Start);
    assert_eq!(end(&g, false, 496.0), 430.0);
    assert_eq!(end(&g, false, 497.0), 497.0);
    // `scroll-padding-top: 100px`: a 100 px snapport, 33.3 px of reach.
    let g = stack(
        port(100.0, 100.0, 750.0),
        &[100.0; 10],
        SnapAlign::Start,
        0.0,
    );
    assert_eq!(end(&g, false, 133.0), 100.0);
    assert_eq!(end(&g, false, 134.0), 134.0);
}

#[test]
fn line_keys_step_to_the_next_position_and_through_a_covering_area() {
    let g = base(SnapAlign::Start);
    let down = walk(&g, true, 0.0, 40.0, 7, SnapStrategy::LineKey);
    assert_eq!(down, [0.0, 100.0, 250.0, 330.0, 370.0, 410.0, 430.0, 630.0]);
    let up = walk(&g, true, 750.0, -40.0, 7, SnapStrategy::LineKey);
    assert_eq!(up, [750.0, 630.0, 430.0, 390.0, 350.0, 330.0, 250.0, 100.0]);
    let prox = walk(&g, false, 0.0, 40.0, 7, SnapStrategy::LineKey);
    assert_eq!(prox, [0.0, 40.0, 100.0, 140.0, 180.0, 220.0, 250.0, 290.0]);
    // 15 px blocks: the next one, though the line would go 40 px.
    let small = stack(
        port(0.0, 200.0, 2000.0),
        &[15.0; 200],
        SnapAlign::Start,
        0.0,
    );
    assert_eq!(
        walk(&small, true, 0.0, 40.0, 1, SnapStrategy::LineKey)[1],
        15.0
    );
    // 144 px blocks, proximity: measured from where the key started.
    let tall = stack(
        port(0.0, 200.0, 2000.0),
        &[144.0; 20],
        SnapAlign::Start,
        0.0,
    );
    let got = walk(&tall, false, 0.0, 40.0, 3, SnapStrategy::LineKey);
    assert_eq!(got, [0.0, 40.0, 80.0, 144.0]);
}

#[test]
fn page_keys_pick_nearest_the_page_and_stop_at_always_areas() {
    let g = base(SnapAlign::Start);
    let down = walk(&g, true, 0.0, 175.0, 5, SnapStrategy::PageKey);
    assert_eq!(down, [0.0, 100.0, 250.0, 425.0, 630.0, 750.0]);
    let up = walk(&g, true, 750.0, -175.0, 5, SnapStrategy::PageKey);
    assert_eq!(up, [750.0, 630.0, 430.0, 250.0, 100.0, 0.0]);
    let blocks = stack(
        port(0.0, 200.0, 4000.0),
        &[200.0; 21],
        SnapAlign::Start,
        0.0,
    );
    let page = |from: f64| {
        choose_axis(
            &blocks,
            false,
            from,
            from + 175.0,
            SnapStrategy::PageKey,
            |_| true,
        )
        .offset
    };
    assert_eq!(page(1090.0), 1200.0);
    assert_eq!(page(1095.0), 1270.0);
    let mut stops = stack(
        port(0.0, 200.0, 1000.0),
        &[100.0; 12],
        SnapAlign::Start,
        0.0,
    );
    stops.candidates[2].stop = true;
    let got = choose_axis(&stops, true, 100.0, 275.0, SnapStrategy::PageKey, |_| true);
    assert_eq!(got.offset, 200.0);
    assert_eq!(got.area, Some(2));
}

#[test]
fn wheel_notches_skip_covering_edges_and_pass_always_areas() {
    let g = base(SnapAlign::Start);
    let mandatory = walk(&g, true, 0.0, 40.0, 7, SnapStrategy::Wheel);
    assert_eq!(
        mandatory,
        [0.0, 100.0, 250.0, 330.0, 370.0, 410.0, 630.0, 750.0]
    );
    let prox = walk(&g, false, 0.0, 40.0, 8, SnapStrategy::Wheel);
    assert_eq!(
        prox,
        [0.0, 100.0, 140.0, 180.0, 250.0, 330.0, 370.0, 410.0, 450.0]
    );
    let mut small = stack(
        port(0.0, 200.0, 2000.0),
        &[15.0; 200],
        SnapAlign::Start,
        0.0,
    );
    small.candidates[2].stop = true;
    assert_eq!(
        walk(&small, true, 0.0, 40.0, 1, SnapStrategy::Wheel)[1],
        45.0
    );
}

#[test]
fn an_area_not_visible_on_the_other_axis_is_no_candidate() {
    let g = base(SnapAlign::Start);
    let got = choose_axis(&g, true, 60.0, 60.0, SnapStrategy::End, |c| c.area != 1);
    assert_eq!(got.offset, 0.0);
    let none = choose_axis(&g, true, 60.0, 60.0, SnapStrategy::End, |_| false);
    assert_eq!((none.offset, none.area), (60.0, None));
}
