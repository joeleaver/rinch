//! Scroll snapping under keys, the scrollbar, a scroll into view and a smooth
//! programmatic scroll (#3630, `docs/design/scroll-snap.md` §2–§3), against
//! Chrome 159's numbers on the shared fixture (`scroll_snap_fixture`).

use super::scroll_snap_fixture::*;
use super::*;

/// `key` pressed `n` times from `from`, each glide run to its end.
fn presses(f: &mut Fixture, from: f64, key: KeyCode, n: usize) -> Vec<f64> {
    f.set_top(from);
    f.click_inside();
    let mut seen = vec![f.top()];
    for _ in 0..n {
        f.key(key);
        seen.push(f.settle());
    }
    seen
}

#[test]
fn arrow_keys_step_to_the_next_position_and_through_the_tall_block() {
    let mut f = mandatory();
    assert_eq!(
        presses(&mut f, 0.0, KeyCode::ArrowDown, 7),
        [0.0, 100.0, 250.0, 330.0, 370.0, 410.0, 430.0, 630.0]
    );
    assert_eq!(
        presses(&mut f, 750.0, KeyCode::ArrowUp, 7),
        [750.0, 630.0, 430.0, 390.0, 350.0, 330.0, 250.0, 100.0]
    );
}

#[test]
fn page_keys_pick_the_position_nearest_a_page() {
    let mut f = mandatory();
    assert_eq!(
        presses(&mut f, 0.0, KeyCode::PageDown, 5),
        [0.0, 100.0, 250.0, 425.0, 630.0, 750.0]
    );
    assert_eq!(
        presses(&mut f, 750.0, KeyCode::PageUp, 5),
        [750.0, 630.0, 430.0, 250.0, 100.0, 0.0]
    );
}

#[test]
fn a_page_key_stops_at_an_always_area() {
    // Twelve 100 px blocks, the third `always`: PageDown from 100 (intended
    // 275) stops at 200, not 300.
    let blocks = (0..12)
        .map(|i| {
            let stop = if i == 2 {
                "scroll-snap-stop: always"
            } else {
                ""
            };
            (100, stop.to_string())
        })
        .collect();
    let mut f = mount_blocks("scroll-snap-type: y mandatory", blocks);
    assert_eq!(presses(&mut f, 100.0, KeyCode::PageDown, 1), [100.0, 200.0]);
}

#[test]
fn home_and_end_go_to_the_edges() {
    let mut f = mandatory();
    assert_eq!(presses(&mut f, 0.0, KeyCode::End, 1), [0.0, 750.0]);
    assert_eq!(presses(&mut f, 330.0, KeyCode::Home, 1), [330.0, 0.0]);
}

#[test]
fn with_smooth_scrolling_off_a_key_lands_at_once() {
    let mut f = mandatory();
    f.app.set_smooth_wheel_scroll(false);
    f.click_inside();
    f.key(KeyCode::ArrowDown);
    assert_eq!(f.top(), 100.0);
}

#[test]
fn a_scrollbar_drag_settles_at_the_release() {
    use rinch_dom::paint::scrollbar::{MARGIN, THICKNESS};
    let mut f = mandatory();
    let track = {
        let d = f.app.doc.as_ref().unwrap().borrow();
        rinch_dom::paint::scrollbar::scrollbars(&d.tree, f.scroller, 1.0)
            .vertical
            .expect("a vertical bar")
    };
    let x = (300.0 - (MARGIN + THICKNESS / 2.0)) as f32;
    let grab = track.thumb_start(0.0) + track.thumb_len / 2.0;
    let press = |f: &mut Fixture, event| f.app.handle_event(event, VP, 1.0);
    press(&mut f, PlatformEvent::MouseMove { x, y: grab as f32 });
    press(
        &mut f,
        PlatformEvent::MouseDown {
            x,
            y: grab as f32,
            button: rinch_platform::MouseButton::Left,
        },
    );
    assert!(f.app.scrollbar_drag.is_some(), "positive control: held");
    // Drag the thumb so the content moves by about 70 px.
    let to = grab + 70.0 * track.thumb_len / 200.0;
    press(&mut f, PlatformEvent::MouseMove { x, y: to as f32 });
    let dragged = f.top();
    assert!(dragged > 40.0 && dragged < 100.0, "dragged to {dragged}");
    f.frames(40);
    assert_eq!(f.top(), dragged, "snapped under a held thumb");
    press(
        &mut f,
        PlatformEvent::MouseUp {
            x,
            y: to as f32,
            button: rinch_platform::MouseButton::Left,
        },
    );
    assert_eq!(f.settle(), 100.0);
}

#[test]
fn a_scroll_into_view_snaps_where_it_aligned_the_target() {
    let mut f = mandatory();
    // `nearest` aligns the third block's end at 130, which snaps to 100
    // (Chrome's `block: end` and `nearest` alike), not to the block's 250.
    let third = by_id(&f.app, "i2");
    request(&mut f, third, None);
    assert_eq!(f.top(), 100.0);
    // The fifth's end aligns at 550: 630 is nearer than the tall block's 430.
    f.set_top(0.0);
    let fifth = by_id(&f.app, "i4");
    request(&mut f, fifth, None);
    assert_eq!(f.top(), 630.0);
    // A placed scroll (`scroll_to_fraction`) snaps the same way: the third
    // block's top at the bottom, 130, snaps to 100.
    f.set_top(0.0);
    request(&mut f, third, Some((1.0, 0.0)));
    assert_eq!(f.top(), 100.0);
}

fn request(f: &mut Fixture, target: u64, placement: Option<(f32, f32)>) {
    {
        let doc = f.app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        let id = rinch_core::dom::NodeId(target);
        match placement {
            None => rinch_core::dom::DomScroll::request_scroll_into_view(&mut *d, id),
            Some((fraction, margin)) => rinch_core::dom::DomScroll::request_scroll_to_fraction(
                &mut *d, id, fraction, margin,
            ),
        }
    }
    f.app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    f.settle();
}

#[test]
fn a_smooth_write_glides_to_the_snapped_position() {
    let mut f = mount("scroll-snap-type: y mandatory; scroll-behavior: smooth", "");
    f.set_top(60.0);
    assert_eq!(f.top(), 0.0, "a smooth write moves nothing at once");
    f.frames(3);
    let mid = f.top();
    assert!(mid > 0.0 && mid < 100.0, "gliding at {mid}");
    assert_eq!(f.settle(), 100.0);
}
