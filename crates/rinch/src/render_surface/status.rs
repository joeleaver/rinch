//! How a surface's frames reach the screen, as an app can ask from any
//! thread (#3894).

use super::*;

/// How a surface's next frame reaches the screen:
/// [`RenderSurfaceHandle::status`], [`SurfaceWriter::status`] and
/// `GpuTextureRegistrar::status`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SurfaceStatus {
    /// Its window's presenter thread shows its frames, whatever the interface
    /// thread is doing.
    Presented,
    /// The interface thread has a part in each of its frames, so a frame waits
    /// while that thread is busy.
    InScene(InSceneReason),
    /// It is not on the screen: not mounted, not painted yet, or in a window
    /// that is hidden. With a presenter thread, also when nothing of it was in
    /// view as the window last painted (scrolled away, `display: none`); a
    /// surface that has no frame, a render callback or an unsuitable frame
    /// says that instead. And while the system says that such a
    /// window is minimised or covered; without the thread it counts as shown.
    Hidden,
}

/// Why a surface's frames wait for the interface thread
/// ([`SurfaceStatus::InScene`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum InSceneReason {
    /// The window has no presenter thread: the app did not ask for one
    /// (`App::presenter_thread`), or the window cannot have one (the software
    /// renderer, a layer surface), or its GPU device was lost and it has none
    /// yet. Always so for a `RenderSurface` in an embedded context, on
    /// Android and on the web, where the browser shows the canvas.
    NoPresenterThread,
    /// A render callback, which runs on the interface thread, draws it
    /// ([`RenderSurfaceHandle::set_render_callback`],
    /// `set_gpu_render_callback`).
    RenderCallback,
    /// It has had no frame. The first one takes a paint.
    NoFrame,
    /// Its frame cannot be drawn as it is. In a `RenderSurface` a texture has
    /// to be a 2D `Rgba8Unorm` one with a single sample, the usages
    /// `TEXTURE_BINDING` and `COPY_SRC`, and at most 8192 pixels a side; the
    /// sides of a [`SurfaceWriter`]'s frame are limited by the device's
    /// largest texture.
    UnsuitableFrame,
    /// It is in an element that is drawn as one group, as with an `opacity`
    /// below 1, or is one.
    GroupEffect,
    /// It is rotated or skewed.
    Transform,
    /// It overlaps another surface that the presenter thread shows.
    Overlap,
    /// The window's surfaces would take too much GPU memory.
    MemoryCap,
    /// The window draws every `RenderSurface` with the interface for now,
    /// because of another element: one with a CSS `filter` over a surface, or a
    /// `GameViewport` that cannot be shown apart from the interface (it is in
    /// a group or rotated, say). It tries again after some frames, and with a
    /// `GameViewport` soon after nothing stands in its way.
    Suspended,
}

#[cfg(feature = "gpu-renderer")]
impl From<rinch_dom::paint::painter::Refusal> for InSceneReason {
    fn from(refusal: rinch_dom::paint::painter::Refusal) -> Self {
        use rinch_dom::paint::painter::Refusal;
        match refusal {
            Refusal::Unsupported => Self::Suspended,
            Refusal::GroupEffect => Self::GroupEffect,
            Refusal::Transform => Self::Transform,
            Refusal::Overlap => Self::Overlap,
            Refusal::MemoryCap => Self::MemoryCap,
        }
    }
}

fn status_of(id: usize, shared: &SurfaceShared) -> SurfaceStatus {
    if !shared.is_mounted() {
        return SurfaceStatus::Hidden;
    }
    #[cfg(feature = "windowing")]
    let status = redraw::status_in_window(id).unwrap_or(if shared.is_embedded() {
        SurfaceStatus::InScene(InSceneReason::NoPresenterThread)
    } else {
        SurfaceStatus::Hidden
    });
    #[cfg(not(feature = "windowing"))]
    let status = {
        let _ = id;
        SurfaceStatus::InScene(InSceneReason::NoPresenterThread)
    };
    status
}

impl RenderSurfaceHandle {
    /// How this surface's next frame reaches the screen, and what keeps it
    /// waiting for the interface if something does. It follows each paint, and
    /// a hide, an unmount or a lost device at once. Not reactive: ask when it
    /// matters. Never waits for the interface or the GPU.
    pub fn status(&self) -> SurfaceStatus {
        status_of(self.id, &self.shared)
    }
}

impl SurfaceWriter {
    /// [`RenderSurfaceHandle::status`], from any thread.
    pub fn status(&self) -> SurfaceStatus {
        status_of(self.surface_id, &self.shared)
    }
}

#[cfg(feature = "gpu-renderer")]
impl GpuTextureRegistrar {
    /// [`RenderSurfaceHandle::status`], from any thread.
    pub fn status(&self) -> SurfaceStatus {
        status_of(self.surface_id, &self.shared)
    }
}
