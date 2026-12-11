use super::*;
use crate::app::pixels_log::PixelsChange;

fn r(x0: u32, y0: u32, x1: u32, y1: u32) -> PixelRect {
    PixelRect::new(x0, y0, x1, y1).unwrap()
}

/// Frames 1 (full), 2 and 3 (a rect each).
fn log() -> PixelsLog {
    let mut log = PixelsLog::default();
    log.record(1, PixelsChange::Full);
    log.record(2, PixelsChange::Rects(vec![r(0, 0, 2, 2)]));
    log.record(3, PixelsChange::Rects(vec![r(2, 2, 3, 3)]));
    log
}

#[test]
fn a_buffer_copies_what_changed_since_the_frame_it_holds() {
    let log = log();
    let frame3 = Changes::Frame {
        generation: 3,
        log: &log,
    };
    // Presents of 2, then 1: the latest first.
    let presented: VecDeque<_> = [Some(2), Some(1)].into();
    // Age 1 holds frame 2: frame 3's rect.
    assert_eq!(
        rects_to_copy(1, &presented, &frame3),
        Some(vec![r(2, 2, 3, 3)])
    );
    // Age 2 holds frame 1, before frame 2's rect too.
    assert_eq!(
        rects_to_copy(2, &presented, &frame3),
        Some(vec![r(0, 0, 2, 2), r(2, 2, 3, 3)])
    );
    // A new buffer, one older than the history, a present of no known frame,
    // or a frame with no known changes: everything.
    assert_eq!(rects_to_copy(0, &presented, &frame3), None);
    assert_eq!(rects_to_copy(3, &presented, &frame3), None);
    assert_eq!(rects_to_copy(1, &[None].into(), &frame3), None);
    assert_eq!(rects_to_copy(1, &presented, &Changes::Unknown), None);
}

#[test]
fn the_history_keeps_the_latest_presents() {
    let log = log();
    let mut presented = VecDeque::new();
    for g in 1..=6 {
        note_presented(
            &mut presented,
            &Changes::Frame {
                generation: g,
                log: &log,
            },
        );
    }
    note_presented(&mut presented, &Changes::Unknown);
    assert_eq!(presented, VecDeque::from([None, Some(6), Some(5), Some(4)]));
}

/// A partial copy writes the rects' pixels and leaves the rest of the buffer
/// as it was, padding included; a full copy writes every pixel and pads.
#[test]
fn copy_into_writes_only_the_rects() {
    let (w, h, stride) = (3u32, 2u32, 4usize);
    let pixels: Vec<u8> = (0..w * h).flat_map(|i| [i as u8, 0, 0, 128]).collect();
    let old = softbuffer::Pixel::new_rgba(9, 9, 9, 0xFF);
    let mut buffer = vec![old; stride * h as usize];
    copy_into(
        &mut buffer,
        stride,
        &pixels,
        (w, h),
        Some(&[r(1, 1, 3, 2)]),
        false,
    );
    let red: Vec<u8> = buffer.iter().map(|p| p.r).collect();
    assert_eq!(red, [9, 9, 9, 9, 9, 4, 5, 9]);
    assert!(buffer.iter().all(|p| p.a == 0xFF));

    copy_into(&mut buffer, stride, &pixels, (w, h), None, true);
    let red: Vec<u8> = buffer.iter().map(|p| p.r).collect();
    assert_eq!(red, [0, 1, 2, 0, 3, 4, 5, 0]);
    assert_eq!(buffer[1].a, 128, "premultiplied alpha is kept");
    assert_eq!(buffer[3].a, 0, "padding is clear");
}
