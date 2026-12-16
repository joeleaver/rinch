/// Movement threshold (CSS px) before a *mouse* drag activates — matches desktop.
pub const WEB_DRAG_THRESHOLD: f32 = 5.0;
/// Hold duration (ms) before a *touch/pen* drag activates via long-press.
pub const TOUCH_LONG_PRESS_MS: i32 = 350;
/// Movement (CSS px) a touch/pen contact may drift during the long-press hold
/// before the gesture is reclassified as a scroll and the drag abandoned.
pub const TOUCH_MOVE_SLOP: f32 = 10.0;

/// Which physical input started the drag. Drives the activation policy.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PointerKind {
    Mouse,
    Pen,
    Touch,
}

impl PointerKind {
    /// Map a `PointerEvent.pointerType` string onto the enum.
    pub fn from_type(pointer_type: &str) -> Self {
        match pointer_type {
            "touch" => Self::Touch,
            "pen" => Self::Pen,
            // "mouse" and anything unrecognized behave like a mouse.
            _ => Self::Mouse,
        }
    }

    /// Touch and pen arm via a long-press hold; a mouse uses the movement
    /// threshold and activates immediately past it.
    pub fn uses_long_press(self) -> bool {
        matches!(self, Self::Touch | Self::Pen)
    }
}

/// Decision for a pointermove that arrives while the drag is still *pending*
/// (activation not yet reached).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PendingMove {
    /// Stay pending; do nothing.
    Ignore,
    /// Cross the movement threshold → activate now (mouse only).
    Activate,
    /// A touch/pen contact moved during the hold — treat as a scroll/pan and
    /// abandon the pending drag so the browser scrolls.
    AbortScroll,
}

/// Classify a pending-state pointer move given the travel from the start point.
pub fn pending_move_decision(kind: PointerKind, dx: f32, dy: f32) -> PendingMove {
    let dist_sq = dx * dx + dy * dy;
    if kind.uses_long_press() {
        // Long-press pointers only ever activate from the timer. Any real
        // movement before it fires means the user is scrolling.
        if dist_sq > TOUCH_MOVE_SLOP * TOUCH_MOVE_SLOP {
            PendingMove::AbortScroll
        } else {
            PendingMove::Ignore
        }
    } else if dist_sq >= WEB_DRAG_THRESHOLD * WEB_DRAG_THRESHOLD {
        PendingMove::Activate
    } else {
        PendingMove::Ignore
    }
}

/// True when the primary button/contact is no longer down (`buttons & 1 == 0`),
/// i.e. a pointerup/pointercancel was missed and the drag should self-heal.
pub fn primary_released(buttons: u16) -> bool {
    (buttons & 1) == 0
}

/// True when a *deferred* (touch/pen) click candidate has travelled far enough
/// from its press point to be reclassified as a scroll — at which point the
/// click is abandoned so the browser pans the container. Uses the same slop as
/// a pending drag, so a tap and a scroll are split at the same threshold.
pub fn pending_click_is_scroll(dx: f32, dy: f32) -> bool {
    dx * dx + dy * dy > TOUCH_MOVE_SLOP * TOUCH_MOVE_SLOP
}

#[cfg(test)]
mod tests;
