//! How much of a window an on-screen keyboard covers, from the two rectangles.

use peniko::kurbo::{Rect, Size};

/// A keyboard leaving less than this in the window (points) is a hardware
/// one's: iOS keeps a strip of shortcuts on screen beside it, about 55 high.
/// The lowest on-screen keyboard, a phone's on its side, is over 150.
const LOWEST_KEYBOARD: f64 = 100.0;

/// How much of the bottom of a window of size `window` the keyboard at
/// `keyboard`, in the window's own coordinates, covers: 0 for one that does not
/// reach its bottom edge and both sides (a floating or split one on an iPad,
/// which the user moves), is past it, or is only a hardware keyboard's strip.
pub(super) fn keyboard_cover(window: Size, keyboard: Rect) -> f64 {
    // UIKit's rectangles are sums of fractions.
    const SLOP: f64 = 1.0;
    let docked = keyboard.y1 >= window.height - SLOP
        && keyboard.x0 <= SLOP
        && keyboard.x1 >= window.width - SLOP;
    let cover = window.height - keyboard.y0.max(0.0);
    if docked && cover >= LOWEST_KEYBOARD {
        cover
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: Size = Size::new(402.0, 874.0);
    const PAD: Size = Size::new(1024.0, 1366.0);

    fn at(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect::new(x, y, x + w, y + h)
    }

    #[test]
    fn a_docked_keyboard_covers_its_height() {
        assert_eq!(
            keyboard_cover(PHONE, at(0.0, 538.0, 402.0, 336.0)),
            336.0,
            "the home indicator's strip is under the keyboard, and counted"
        );
        assert_eq!(
            keyboard_cover(Size::new(874.0, 402.0), at(0.0, 198.0, 874.0, 204.0)),
            204.0,
            "on its side"
        );
    }

    #[test]
    fn only_the_part_in_the_window_counts() {
        // A window higher than the bottom of the screen: the keyboard reaches
        // past its edge.
        assert_eq!(keyboard_cover(PHONE, at(-50.0, 700.0, 600.0, 336.0)), 174.0);
    }

    #[test]
    fn a_keyboard_that_is_away_covers_nothing() {
        assert_eq!(keyboard_cover(PHONE, at(0.0, 874.0, 402.0, 336.0)), 0.0);
        assert_eq!(keyboard_cover(PHONE, Rect::ZERO), 0.0);
    }

    #[test]
    fn a_floating_or_split_keyboard_covers_nothing() {
        assert_eq!(keyboard_cover(PAD, at(600.0, 900.0, 320.0, 260.0)), 0.0);
        assert_eq!(
            keyboard_cover(PAD, at(600.0, 1106.0, 320.0, 260.0)),
            0.0,
            "at the bottom, but not across it"
        );
        assert_eq!(
            keyboard_cover(PAD, at(0.0, 800.0, 1024.0, 400.0)),
            0.0,
            "undocked"
        );
    }

    #[test]
    fn a_hardware_keyboards_strip_covers_nothing() {
        assert_eq!(keyboard_cover(PAD, at(0.0, 1311.0, 1024.0, 55.0)), 0.0);
        assert_eq!(keyboard_cover(PAD, at(0.0, 1311.0, 1024.0, 420.0)), 0.0);
    }
}
