use peniko::kurbo::{BezPath, Circle, Point, Shape};

use super::sides::{push_dot, push_polygon};
use super::*;

fn spans(dash: Dash, length: f64, width: f64) -> Vec<(f64, f64)> {
    straight_marks(dash, length, width).spans
}

#[test]
fn a_1px_dotted_side_of_even_length_doubles_its_first_dot() {
    // Chrome 156 on a 40px side: `##.#.#…#.#`.
    let s = spans(Dash::Dotted, 40.0, 1.0);
    assert_eq!(s[0], (0.0, 2.0));
    assert_eq!(s[1], (3.0, 4.0));
    assert_eq!(*s.last().unwrap(), (39.0, 40.0));
    assert_eq!(s.len(), 1 + 19);
}

#[test]
fn a_1px_dotted_side_of_odd_length_alternates() {
    let s = spans(Dash::Dotted, 61.0, 1.0);
    assert_eq!(s.len(), 31);
    assert!(
        s.iter()
            .enumerate()
            .all(|(i, &(a, b))| a == 2.0 * i as f64 && b == a + 1.0)
    );
}

#[test]
fn dashes_start_and_end_a_side() {
    for (len, w) in [
        (60.0, 1.0),
        (61.0, 2.0),
        (60.0, 3.0),
        (60.0, 5.0),
        (31.0, 3.0),
    ] {
        let s = spans(Dash::Dashed, len, w);
        assert_eq!(s[0].0, 0.0, "{len} {w}");
        assert!((s.last().unwrap().1 - len).abs() < 1e-9, "{len} {w}: {s:?}");
        let on = if w >= 3.0 { 2.0 * w } else { 3.0 * w };
        assert!(
            s.iter().all(|&(a, b)| ((b - a) - on).abs() < 1e-9),
            "{len} {w}: {s:?}"
        );
    }
}

/// An uncut dot is kurbo's circle, which must wind as the rects do, or a
/// non-zero fill would cancel a dot against a dash it overlaps.
#[test]
fn a_dot_winds_like_a_dash() {
    let mut dot = BezPath::new();
    push_dot(&mut dot, Circle::new((5.0, 5.0), 2.0), &[]);
    let mut rect = BezPath::new();
    push_polygon(
        &mut rect,
        &[
            Point::new(0.0, 0.0),
            Point::new(4.0, 0.0),
            Point::new(4.0, 4.0),
            Point::new(0.0, 4.0),
        ],
        &[],
    );
    assert!(
        dot.area() * rect.area() > 0.0,
        "{} {}",
        dot.area(),
        rect.area()
    );
}

#[test]
fn round_dots_touch_both_ends() {
    let m = straight_marks(Dash::Dotted, 60.0, 5.0);
    assert!(m.spans.is_empty());
    assert_eq!(m.dots[0], 2.5);
    // Blink's epsilon shortens each period by 0.01, so the last of seven
    // dots is 0.06 short of the end, as Chrome's is.
    assert!((m.dots.last().unwrap() - 57.5).abs() < 0.1, "{:?}", m.dots);
}
