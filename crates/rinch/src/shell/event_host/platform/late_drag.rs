//! A window drag asked for by an interface on its own thread, on macOS, where
//! AppKit starts one from the mouse event being handled. The question comes
//! some time after that event: another may have been handled since, or the
//! button released.

/// What a late drag starts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LateDrag {
    /// AppKit's current event is still the press, or a move with it held.
    CurrentEvent,
    /// The button is still held, but another event came since.
    NewPress,
    /// The button was released: there is nothing to drag with.
    Over,
}

/// `NSEventTypeLeftMouseDown`.
pub(super) const LEFT_DOWN: usize = 1;
/// `NSEventTypeLeftMouseDragged`.
pub(super) const LEFT_DRAGGED: usize = 6;

/// `current`: the type of AppKit's current event, if it has one. `held`:
/// whether the left button is down now.
pub(super) fn late_drag(current: Option<usize>, held: bool) -> LateDrag {
    match current {
        _ if !held => LateDrag::Over,
        Some(LEFT_DOWN | LEFT_DRAGGED) => LateDrag::CurrentEvent,
        _ => LateDrag::NewPress,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_drag_needs_the_button_and_an_event_of_its_own() {
        /// `NSEventTypePressure`, which a trackpad sends after each press.
        const PRESSURE: usize = 34;
        for current in [None, Some(LEFT_DOWN), Some(PRESSURE)] {
            assert_eq!(late_drag(current, false), LateDrag::Over);
        }
        assert_eq!(late_drag(Some(LEFT_DOWN), true), LateDrag::CurrentEvent);
        assert_eq!(late_drag(Some(LEFT_DRAGGED), true), LateDrag::CurrentEvent);
        assert_eq!(late_drag(Some(PRESSURE), true), LateDrag::NewPress);
        assert_eq!(late_drag(None, true), LateDrag::NewPress);
    }
}
