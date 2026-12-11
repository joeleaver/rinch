//! The surface's present mode and vsync (#2095).

use wgpu::PresentMode;

use super::WgpuRenderer;

// ── Present mode (#2095) ─────────────────────────────────────────────────────

/// The present mode a surface offering `offered` is configured with: with
/// vsync, `FifoRelaxed` where offered, else `Fifo` (wgpu's `AutoVsync`
/// order); without, `Immediate`, else `Mailbox`, else `Fifo` (wgpu's
/// `AutoNoVsync` order). Resolved here rather than left to wgpu's `Auto*`, so
/// the shell can say what the surface does. `Fifo` is the one mode every
/// surface supports.
pub(crate) fn choose_present_mode(vsync: bool, offered: &[PresentMode]) -> PresentMode {
    let has = |m: PresentMode| offered.contains(&m);
    if !vsync {
        return if has(PresentMode::Immediate) {
            PresentMode::Immediate
        } else if has(PresentMode::Mailbox) {
            PresentMode::Mailbox
        } else {
            PresentMode::Fifo
        };
    }
    if has(PresentMode::FifoRelaxed) {
        PresentMode::FifoRelaxed
    } else {
        PresentMode::Fifo
    }
}

/// What a configured present mode does, for the app.
pub(crate) fn presentation_of(mode: PresentMode) -> crate::window::Presentation {
    use crate::window::Presentation;
    match mode {
        PresentMode::Immediate => Presentation::Immediate,
        PresentMode::Mailbox => Presentation::Mailbox,
        // `Auto*` never reaches a configuration: `choose_present_mode`
        // resolves them.
        _ => Presentation::Vsync,
    }
}

/// Point a surface's configured `mode` at the vsync request: what the
/// surface does now, and whether the mode changed (the surface needs
/// configuring again). A request for what it already does changes nothing,
/// so it costs no reconfigure.
pub(crate) fn retarget_present_mode(
    mode: &mut PresentMode,
    vsync: bool,
    offered: &[PresentMode],
) -> (crate::window::Presentation, bool) {
    let wanted = choose_present_mode(vsync, offered);
    let changed = wanted != *mode;
    *mode = wanted;
    (presentation_of(wanted), changed)
}

/// A surface whose vsync the runtime switches (#2095): the GPU renderer, or a
/// fake in a test.
pub(crate) trait VsyncTarget {
    fn set_vsync(&mut self, on: bool) -> crate::window::Presentation;
}

impl VsyncTarget for WgpuRenderer {
    fn set_vsync(&mut self, on: bool) -> crate::window::Presentation {
        WgpuRenderer::set_vsync(self, on)
    }
}

/// Apply a vsync request to each of a runtime's surfaces that exists.
pub(crate) fn apply_vsync_to<'a, T: VsyncTarget + 'a>(
    on: bool,
    targets: impl IntoIterator<Item = Option<&'a mut T>>,
) {
    for target in targets.into_iter().flatten() {
        target.set_vsync(on);
    }
}

/// What a surface offering `offered` does with vsync on and with it off.
pub(crate) fn pacing_outcomes(offered: &[PresentMode]) -> crate::window::PacingOutcomes {
    crate::window::PacingOutcomes {
        on: presentation_of(choose_present_mode(true, offered)),
        off: presentation_of(choose_present_mode(false, offered)),
    }
}
