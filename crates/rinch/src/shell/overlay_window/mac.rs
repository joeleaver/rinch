use super::WindowLevel;

/// `NSStatusWindowLevel` (`kCGStatusWindowLevel`).
pub(crate) const STATUS_LEVEL: isize = 25;
/// `NSScreenSaverWindowLevel` (`kCGScreenSaverWindowLevel`).
pub(crate) const SCREEN_SAVER_LEVEL: isize = 1000;

// `NSWindowCollectionBehavior` bits.
pub(crate) const CAN_JOIN_ALL_SPACES: u64 = 1 << 0;
pub(crate) const MOVE_TO_ACTIVE_SPACE: u64 = 1 << 1;
pub(crate) const MANAGED: u64 = 1 << 2;
pub(crate) const TRANSIENT: u64 = 1 << 3;
pub(crate) const STATIONARY: u64 = 1 << 4;
pub(crate) const PARTICIPATES_IN_CYCLE: u64 = 1 << 5;
pub(crate) const IGNORES_CYCLE: u64 = 1 << 6;
pub(crate) const FULL_SCREEN_PRIMARY: u64 = 1 << 7;
pub(crate) const FULL_SCREEN_AUXILIARY: u64 = 1 << 8;
pub(crate) const FULL_SCREEN_NONE: u64 = 1 << 9;

/// The `setLevel:` rinch makes itself: `None` where winit's own level is
/// right (`Normal`; `Floating` is winit's `AlwaysOnTop`).
pub(crate) fn level(level: WindowLevel) -> Option<isize> {
    match level {
        WindowLevel::Normal | WindowLevel::Floating => None,
        WindowLevel::StatusBar => Some(STATUS_LEVEL),
        WindowLevel::ScreenSaver => Some(SCREEN_SAVER_LEVEL),
    }
}

/// The collection behavior bits to add.
pub(crate) fn collection(all_workspaces: bool, skip_taskbar: bool) -> u64 {
    let mut bits = 0;
    if all_workspaces {
        // Every Space, and the Space of another app's fullscreen window.
        bits |= CAN_JOIN_ALL_SPACES | FULL_SCREEN_AUXILIARY;
    }
    if skip_taskbar {
        // Out of Cmd-` and the Window menu; left in place (not laid
        // out) by Mission Control.
        bits |= IGNORES_CYCLE | STATIONARY;
    }
    bits
}

/// `current` with `add` laid over it, dropping each bit `add` excludes:
/// AppKit raises on `canJoinAllSpaces | moveToActiveSpace`, on more than
/// one of `managed` / `transient` / `stationary`, on both cycle bits and
/// on more than one of the three fullscreen bits.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(crate) fn merge(current: u64, add: u64) -> u64 {
    let mut clear = 0;
    if add & CAN_JOIN_ALL_SPACES != 0 {
        clear |= MOVE_TO_ACTIVE_SPACE;
    }
    if add & STATIONARY != 0 {
        clear |= MANAGED | TRANSIENT;
    }
    if add & IGNORES_CYCLE != 0 {
        clear |= PARTICIPATES_IN_CYCLE;
    }
    if add & FULL_SCREEN_AUXILIARY != 0 {
        clear |= FULL_SCREEN_PRIMARY | FULL_SCREEN_NONE;
    }
    (current & !clear) | add
}
