use super::decide;
use rinch_core::reactive::ElementBounds;

fn b(x: f32, y: f32, w: f32, h: f32) -> ElementBounds {
    ElementBounds {
        x,
        y,
        width: w,
        height: h,
    }
}

#[test]
fn it_opens_right_of_the_panel_overlapping_by_the_offset() {
    let (x, y, flipped, cap) = decide(
        b(110.0, 57.0, 180.0, 30.0),
        b(100.0, 40.0, 200.0, 300.0),
        (150.0, 120.0),
        (800.0, 600.0),
        -3.0,
        11.0,
        true,
        true,
    );
    assert_eq!((x, y, flipped, cap), (297.0, 46.0, false, None));
}

#[test]
fn it_flips_left_at_the_right_edge_and_shifts_up_at_the_bottom() {
    let (x, y, flipped, _) = decide(
        b(610.0, 540.0, 180.0, 30.0),
        b(600.0, 400.0, 200.0, 190.0),
        (150.0, 120.0),
        (800.0, 600.0),
        -3.0,
        11.0,
        true,
        true,
    );
    assert!(flipped);
    assert_eq!(x, 600.0 + 3.0 - 150.0);
    assert_eq!(y, 600.0 - 4.0 - 120.0);
}

#[test]
fn without_flip_or_shift_it_stays_where_it_was_put() {
    let (x, y, flipped, cap) = decide(
        b(610.0, 540.0, 180.0, 30.0),
        b(600.0, 400.0, 200.0, 190.0),
        (150.0, 120.0),
        (800.0, 600.0),
        -3.0,
        11.0,
        false,
        false,
    );
    assert_eq!((x, y, flipped, cap), (797.0, 529.0, false, None));
}

#[test]
fn taller_than_the_window_is_capped() {
    let (_, y, _, cap) = decide(
        b(110.0, 57.0, 180.0, 30.0),
        b(100.0, 40.0, 200.0, 300.0),
        (150.0, 900.0),
        (800.0, 600.0),
        -3.0,
        0.0,
        true,
        true,
    );
    assert_eq!((y, cap), (4.0, Some(592.0)));
}
