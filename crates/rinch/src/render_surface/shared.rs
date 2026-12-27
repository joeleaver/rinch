//! What a surface's handle, writers and registrars share with its window's
//! presenter thread: whether it is mounted, and whether it sets the pace.

use std::sync::atomic::AtomicU64;

use super::*;

/// The number the next surface to set the pace gets.
static NEXT_PACE: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Default)]
pub(crate) struct SurfaceShared {
    mounted: AtomicBool,
    /// An embedded context has drawn it since it was mounted.
    embedded: AtomicBool,
    /// 0: it does not set the pace. The highest in a window wins.
    pace: AtomicU64,
}

impl SurfaceShared {
    pub(super) fn set_mounted(&self, mounted: bool) {
        self.mounted.store(mounted, Ordering::Release);
        if !mounted {
            self.embedded.store(false, Ordering::Release);
        }
    }

    pub(super) fn is_mounted(&self) -> bool {
        self.mounted.load(Ordering::Acquire)
    }

    #[cfg(any(feature = "gpu-renderer", feature = "embed"))]
    fn note_embedded(&self) {
        self.embedded.store(true, Ordering::Release);
    }

    #[cfg(feature = "windowing")]
    pub(super) fn is_embedded(&self) -> bool {
        self.embedded.load(Ordering::Acquire)
    }

    #[cfg(any(feature = "gpu-renderer", test))]
    pub(crate) fn pace(&self) -> u64 {
        self.pace.load(Ordering::Acquire)
    }

    pub(crate) fn set_pace(&self, on: bool) {
        let pace = if on {
            NEXT_PACE.fetch_add(1, Ordering::Relaxed)
        } else {
            0
        };
        self.pace.store(pace, Ordering::Release);
    }
}

thread_local! {
    /// The names of the mounted `GameViewport`s with `pace: true`, whose
    /// surfaces may be made later.
    static PACING_VIEWPORTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// A `GameViewport` named `name` with `pace: true` mounts.
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
pub(crate) fn mount_pacing_viewport(name: &str) {
    PACING_VIEWPORTS.with(|v| v.borrow_mut().push(name.to_string()));
    let surface = SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        reg.iter().find(|s| s.viewport_name == name).cloned()
    });
    if let Some(surface) = surface {
        surface.set_pace(true);
    }
}

/// It unmounts.
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
pub(crate) fn unmount_pacing_viewport(name: &str) {
    let _ = PACING_VIEWPORTS.try_with(|v| {
        let mut names = v.borrow_mut();
        if let Some(at) = names.iter().position(|n| n == name) {
            names.remove(at);
        }
    });
}

/// Whether a mounted `GameViewport` asks the surface `name` to set the pace.
pub(super) fn viewport_paces(name: &str) -> bool {
    PACING_VIEWPORTS.with(|v| v.borrow().iter().any(|n| n == name))
}

impl RenderSurfaceHandle {
    pub(super) fn set_mounted(&self, mounted: bool) {
        self.shared.set_mounted(mounted);
        #[cfg(feature = "gpu-renderer")]
        self.texture_slot.set_mounted(mounted);
    }

    /// Have this surface set the pace of its window: what else is new there,
    /// the interface's own changes and other surfaces' frames, is shown
    /// together with this surface's next frame. So a game at 40 frames a
    /// second is shown evenly, not between frames of something else.
    ///
    /// Nothing waits long: when the surface has had no new frame for 100 ms,
    /// everything is shown as it comes, until it has one again. When several
    /// surfaces of a window set the pace, the one asked last does; turned off
    /// there, or no longer shown, it is the one asked before. The change
    /// counts at once, and through a hide or an unmount.
    ///
    /// It has an effect only in a window with a presenter thread
    /// (`App::presenter_thread`): none with the software renderer, in an embedded context, on Android or on the
    /// web, where the setting is kept and nothing else happens. Nor has it
    /// while a frame of the surface takes a paint: see [`Self::status`].
    ///
    /// `pace: true` on [`RenderSurface`] or `GameViewport` calls this as the
    /// component mounts.
    pub fn set_pace(&self, on: bool) {
        self.shared.set_pace(on);
        #[cfg(feature = "gpu-renderer")]
        redraw::pace_changed(self.id);
    }
}

/// An embedded context draws the surfaces `ids`.
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
pub(crate) fn note_embedded(ids: &[usize]) {
    SURFACE_REGISTRY.with(|reg| {
        for surface in reg.borrow().iter().filter(|s| ids.contains(&s.id)) {
            surface.shared.note_embedded();
        }
    });
}

/// What surface `id` shares, while it is registered.
#[cfg(feature = "gpu-renderer")]
pub(crate) fn shared_of(id: usize) -> Option<Arc<SurfaceShared>> {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        reg.iter().find(|s| s.id == id).map(|s| s.shared.clone())
    })
}
