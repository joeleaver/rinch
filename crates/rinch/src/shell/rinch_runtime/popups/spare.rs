//! The pool of renderers closed popups leave, kept to be used again.

#[cfg(feature = "gpu-renderer")]
use super::*;

/// The last few of something closed, kept to be used again: at most the
/// count it is given, the oldest let go past that, the last kept given
/// first; all let go once nothing was kept for the idle period of the last
/// one kept ([`Self::trim_if_idle`]). Never dropped with what it holds: as
/// a thread-local it is dropped while the thread's locals are being
/// destroyed, and a renderer dropped then touches others already gone (a
/// panic there aborts the process). The runtime empties it as it shuts
/// down ([`drop_spare_renderers`]); what is left at the thread's end
/// regardless (a runtime that never shut down) is let go with it.
#[cfg(any(test, feature = "gpu-renderer"))]
pub(in crate::shell::rinch_runtime) struct SparePool<T> {
    items: Vec<T>,
    /// When the kept items go if nothing is kept before then.
    deadline: Option<std::time::Instant>,
}

#[cfg(any(test, feature = "gpu-renderer"))]
impl<T> SparePool<T> {
    pub(in crate::shell::rinch_runtime) const fn new() -> Self {
        Self {
            items: Vec::new(),
            deadline: None,
        }
    }

    /// Keep `item` at `now`, at most `count` in all, until `idle` has passed
    /// with nothing kept (`None`: until taken or dropped).
    pub(in crate::shell::rinch_runtime) fn keep(
        &mut self,
        item: T,
        count: usize,
        now: std::time::Instant,
        idle: Option<std::time::Duration>,
    ) {
        if count == 0 {
            drop(item);
            return;
        }
        while self.items.len() >= count {
            self.items.remove(0);
        }
        self.items.push(item);
        self.deadline = idle.map(|idle| now + idle);
    }

    pub(in crate::shell::rinch_runtime) fn take(&mut self) -> Option<T> {
        self.items.pop()
    }

    /// Drop everything kept when its idle period is over at `now`; answers
    /// how many went.
    pub(in crate::shell::rinch_runtime) fn trim_if_idle(
        &mut self,
        now: std::time::Instant,
    ) -> usize {
        if self.deadline.is_none_or(|deadline| now < deadline) {
            return 0;
        }
        self.deadline = None;
        std::mem::take(&mut self.items).len()
    }

    /// Drop everything kept.
    #[cfg_attr(not(feature = "gpu-renderer"), allow(dead_code))]
    pub(in crate::shell::rinch_runtime) fn clear(&mut self) {
        self.deadline = None;
        drop(std::mem::take(&mut self.items));
    }
}

#[cfg(any(test, feature = "gpu-renderer"))]
impl<T> Drop for SparePool<T> {
    fn drop(&mut self) {
        for item in self.items.drain(..) {
            std::mem::forget(item);
        }
    }
}

#[cfg(feature = "gpu-renderer")]
thread_local! {
    /// The GPU renderers of the last popups to close, their surfaces gone
    /// (#2552): the next popups present with them rather than build their
    /// own. Building Vello's renderer was most of a GPU popup's opening
    /// (about 5 ms on RADV, 55–85 ms on llvmpipe); a surface costs a
    /// fraction.
    static SPARE_RENDERERS_KEPT: std::cell::RefCell<SparePool<WgpuRenderer>> =
        const { std::cell::RefCell::new(SparePool::new()) };
}

/// Keep `renderer`, a closing popup's, for a next popup: its surface goes
/// now. Up to `App::popup_renderers_kept` (3) are kept, the oldest dropped
/// past that, and all of them once `idle` (the popup's
/// `WindowProps::idle_trim`) has passed with none kept; a timer wakes the
/// loop then ([`trim_spare_renderers`]). One that holds anything of its
/// document beyond its next full frame (split slices, surface frames,
/// layers) is dropped instead.
#[cfg(feature = "gpu-renderer")]
pub(in crate::shell::rinch_runtime) fn keep_spare_renderer(
    mut renderer: WgpuRenderer,
    idle: Option<std::time::Duration>,
) {
    let count = crate::popup::renderers_kept();
    if renderer.holds_document_state() || count == 0 {
        return;
    }
    renderer.detach_surface();
    let now = std::time::Instant::now();
    SPARE_RENDERERS_KEPT.with(|s| s.borrow_mut().keep(renderer, count, now, idle));
    if let Some(idle) = idle {
        // Its callback runs nothing: the wake is what trims
        // (`RinchRuntime::proxy_wake_up`). Rounded up, so the wake finds the
        // deadline passed.
        let ms = u32::try_from(idle.as_micros().div_ceil(1000)).unwrap_or(u32::MAX);
        rinch_core::reactive::unowned(|| rinch_core::set_timeout(ms, || {}));
    }
}

/// A renderer a closed popup left, if any: the last one kept.
#[cfg(feature = "gpu-renderer")]
pub(in crate::shell::rinch_runtime) fn take_spare_renderer() -> Option<WgpuRenderer> {
    SPARE_RENDERERS_KEPT.with(|s| s.borrow_mut().take())
}

/// Drop the kept renderers whose idle period is over (a wake of the loop):
/// under `RINCH_PERF`, `[PERF] popup renderers trimmed: N`.
#[cfg(feature = "gpu-renderer")]
pub(in crate::shell::rinch_runtime) fn trim_spare_renderers() {
    let now = std::time::Instant::now();
    let trimmed = SPARE_RENDERERS_KEPT.with(|s| s.borrow_mut().trim_if_idle(now));
    if trimmed > 0 && rinch_dom::perf::perf_env_enabled() {
        eprintln!("[PERF] popup renderers trimmed: {trimmed}");
    }
}

/// Drop the kept renderers: their device is being replaced (#1788), or the
/// runtime is shutting down.
#[cfg(feature = "gpu-renderer")]
pub(in crate::shell::rinch_runtime) fn drop_spare_renderers() {
    SPARE_RENDERERS_KEPT.with(|s| s.borrow_mut().clear());
}
