//! Presenting a window's frames (#3894, stage P1 of
//! `docs/design/interface-threads.md`): all that touches a window's
//! `wgpu::Surface` once `event_host::platform::gpu_surface` has made it.
//!
//! The renderer ([`WgpuRenderer`](crate::shell::desktop::WgpuRenderer))
//! paints the interface and makes a [`UiFrame`] of it; the window's
//! [`WindowPresenter`] composites that frame and presents it, called in line,
//! on the thread that painted. The presenter reads nothing of the renderer
//! but the frame it is given.
//!
//! With [`App::presenter_thread`](crate::App::presenter_thread) (stage P3) the
//! `WindowPresenter` moves to a thread of its own ([`PresenterThread`]) and
//! gets its frames through a [`Mailbox`]. That thread composites the newest
//! one again, with no help of the interface, whenever a surface it places has
//! a new texture. The interface paints into its one texture as before, and
//! gives the thread copies ([`UiRing`]).

use std::sync::Arc;

use wgpu::{Device, PresentMode, Queue, Surface, SurfaceConfiguration, Texture};

use super::compositor::LayerCompositor;
use super::desktop::{pacing_outcomes, retarget_present_mode};
use super::frame_pacing::FramePacing;
use super::frame_upload::FrameUploader;
use super::split_compositor::SplitCompositor;
use crate::device_life::DeviceLife;

#[cfg(all(test, freedesktop))]
mod callback_race_tests;
mod compose;
#[cfg(test)]
mod cpu_frame_tests;
mod frame_copies;
mod handle;
mod mailbox;
mod pacing;
#[cfg(test)]
mod pacing_tests;
mod picture;
mod present;
#[cfg(test)]
mod ring_tests;
#[cfg(test)]
mod stuck_tests;
mod surface;
#[cfg(test)]
mod test_target;
#[cfg(test)]
mod tests;
mod thread;
#[cfg(test)]
mod thread_tests;
mod ui_frame;
mod ui_ring;
mod uploads;
#[cfg(freedesktop)]
mod wayland;
mod window_target;

use frame_copies::FrameCopier;
#[cfg(test)]
pub(crate) use handle::{EndIt, NO_THREADS};
pub(crate) use handle::{PRESENTER_LIMIT, PresenterThread, StoppingPresenter, resume_panic};
pub(crate) use mailbox::{Mailbox, Reports};
pub(crate) use present::{FrameWork, Outcome};
pub(crate) use surface::{detached_configuration, surface_configuration};
pub(crate) use ui_frame::{PlacedAt, SurfacePlace, UiFrame};
pub(crate) use ui_ring::{Painted, UiRing};

/// A window's surface, its configuration, and what composites frames for it.
///
/// `surface` is declared first, so it is dropped before the device; the
/// window it was made on must outlive it ([`Self::detach`]).
pub(crate) struct WindowPresenter {
    /// `None` while there is no window to present to: a hidden window's
    /// renderer (#2545, #2633), and in tests.
    pub(crate) surface: Option<Surface<'static>>,
    /// How `surface` is configured, or is to be ([`Self::reconfigure`]).
    config: SurfaceConfiguration,
    /// The present modes the surface offers (#2095).
    present_modes: Vec<PresentMode>,
    /// The surface is not configured at `config` (its `present_mode` changed,
    /// or the last configure did not go through, #3891): [`Self::present`]
    /// configures it before acquiring a frame.
    reconfigure: bool,
    /// A configure did not go through since [`Self::take_configure_failed`]
    /// was last asked, so a frame was not presented (#3891).
    configure_failed: bool,
    device: Arc<Device>,
    queue: Arc<Queue>,
    /// Whether [`Self::device`] is known to be lost: every poll goes through it.
    life: DeviceLife,
    /// Layer compositor (created lazily, by the first frame that needs it).
    layer_compositor: Option<LayerCompositor>,
    /// Frame uploader (reusable texture for decoded frames).
    layer_uploader: Option<FrameUploader>,
    split_compositor: Option<SplitCompositor>,
    /// The CPU frames of the surfaces a presenter thread's frames place.
    uploads: uploads::Uploads,
    /// Composited output texture (layers + UI), which a screenshot reads.
    /// Created lazily, invalidated on resize.
    composited_texture: Option<Texture>,
    /// Whether this window's presented frames go to the app's
    /// `on_frame_composited` handlers (#2215): the app's window, not the
    /// DevTools window.
    pub(crate) hands_over_frames: bool,
    /// On a presenter thread, in place of [`Self::hands_over_frames`]: these
    /// run on the interface thread.
    pub(crate) copier: Option<FrameCopier>,
    /// And these on the presenter's.
    pub(crate) handlers: Option<Arc<crate::composited_frame::SentHandlers>>,
    /// The window presented to and whether a frame callback is outstanding
    /// there (#2669): see [`super::frame_pacing`].
    pub(crate) pacing: FramePacing,
    /// Tests only: with no surface, [`Self::present`] presents to a new
    /// texture of the surface's size and keeps it here, as if it were the
    /// swapchain's (#2669).
    #[cfg(test)]
    pub(crate) stand_in: Option<Vec<Texture>>,
    /// Tests only: where the stand-in's textures go instead, as they are
    /// presented: a presenter thread's [`Self::stand_in`] is out of reach.
    #[cfg(test)]
    pub(crate) shown_to: Option<std::sync::mpsc::SyncSender<Texture>>,
}

impl WindowPresenter {
    /// A presenter with no surface yet, on `device`, whose queue and life
    /// these are. `config` holds until [`Self::attach`] gives it a surface.
    pub(crate) fn detached(
        device: Arc<Device>,
        queue: Arc<Queue>,
        life: DeviceLife,
        config: SurfaceConfiguration,
        present_modes: Vec<PresentMode>,
    ) -> Self {
        Self {
            surface: None,
            config,
            present_modes,
            reconfigure: false,
            configure_failed: false,
            device,
            queue,
            life,
            layer_compositor: None,
            layer_uploader: None,
            split_compositor: None,
            uploads: Default::default(),
            composited_texture: None,
            hands_over_frames: false,
            copier: None,
            handlers: None,
            pacing: FramePacing::default(),
            #[cfg(test)]
            stand_in: None,
            #[cfg(test)]
            shown_to: None,
        }
    }

    /// Present to `surface` from now on, configured as `config`; it offers
    /// `present_modes`. Should configuring it not go through (#3891), the
    /// next present tries again.
    pub(crate) fn attach(
        &mut self,
        surface: Surface<'static>,
        config: SurfaceConfiguration,
        present_modes: Vec<PresentMode>,
    ) {
        self.surface = Some(surface);
        self.config = config;
        self.present_modes = present_modes;
        self.configure_surface();
    }

    /// Drop the surface, whose window is about to be destroyed, and what was
    /// made for it: the compositors and the composited texture, each made
    /// again when first needed.
    pub(crate) fn detach(&mut self) {
        self.surface = None;
        self.configure_failed = false;
        self.pacing.detach();
        self.layer_compositor = None;
        self.split_compositor = None;
        self.uploads = Default::default();
        self.composited_texture = None;
    }

    pub(crate) fn has_surface(&self) -> bool {
        self.surface.is_some()
    }

    /// Whether [`Self::present`] has somewhere to present to: the surface, or
    /// a test's stand-in for it.
    pub(crate) fn can_present(&self) -> bool {
        #[cfg(test)]
        if self.stand_in.is_some() {
            return true;
        }
        self.surface.is_some()
    }

    /// The window's surface is `width` x `height` device pixels now.
    pub(crate) fn resize(&mut self, width: u32, height: u32) {
        self.config.width = width;
        self.config.height = height;
        // Should it not go through, the next present configures it.
        self.configure_surface();
        self.composited_texture = None;
    }

    /// [`Self::resize`], put off to the next present: until then the window
    /// keeps its picture.
    fn resize_at_next_present(&mut self, width: u32, height: u32) {
        let (width, height) = (width.max(1), height.max(1));
        if (self.config.width, self.config.height) != (width, height) {
            (self.config.width, self.config.height) = (width, height);
            self.reconfigure = true;
        }
    }

    /// What [`Self::present`] will do now, by the frame callbacks.
    #[cfg(freedesktop)]
    fn next_step(&self) -> super::frame_pacing::PresentStep {
        self.pacing.gate.step(self.config.present_mode)
    }

    /// Give a presenter thread this presenter, and keep one without a surface
    /// that knows what the window's does with vsync.
    pub(crate) fn take_for_thread(&mut self) -> Self {
        let shadow = Self::detached(
            self.device.clone(),
            self.queue.clone(),
            self.life.clone(),
            self.config.clone(),
            self.present_modes.clone(),
        );
        std::mem::replace(self, shadow)
    }

    /// Configure the window's surface at `config`. `false` when threads that
    /// submit without a guard kept it from being configured (#3891): no frame
    /// may be acquired, the next present tries again, and
    /// [`Self::take_configure_failed`] has the event loop ask for one.
    fn configure_surface(&mut self) -> bool {
        let configured = self.surface.as_ref().is_none_or(|surface| {
            crate::gpu_submit::configure(
                &self.life,
                surface,
                &self.device,
                &self.queue,
                &self.config,
            )
        });
        self.reconfigure = !configured;
        self.configure_failed |= !configured;
        configured
    }

    /// Whether a frame was not presented because the surface could not be
    /// configured (#3891), since this was last asked.
    pub(crate) fn take_configure_failed(&mut self) -> bool {
        std::mem::take(&mut self.configure_failed)
    }

    /// Turn vsync on or off (#2095), and say what the surface does now: see
    /// [`WgpuRenderer::set_vsync`](crate::shell::desktop::WgpuRenderer::set_vsync).
    pub(crate) fn set_vsync(&mut self, on: bool) -> crate::window::Presentation {
        let (presentation, changed) =
            retarget_present_mode(&mut self.config.present_mode, on, &self.present_modes);
        self.reconfigure |= changed;
        presentation
    }

    /// What the surface does with vsync on and with it off.
    pub(crate) fn pacing_outcomes(&self) -> crate::window::PacingOutcomes {
        pacing_outcomes(&self.present_modes)
    }

    /// The texture the last frame with layers or split surfaces was
    /// presented from; `None` once a frame without any has been.
    #[cfg(feature = "debug")]
    pub(crate) fn composited_texture(&self) -> Option<&Texture> {
        self.composited_texture.as_ref()
    }
}
