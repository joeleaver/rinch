//! Software presentation layer using softbuffer.
//!
//! Receives RGBA8 pixel data and presents it to a winit window via
//! softbuffer's CPU-based surface, bypassing the GPU entirely.
//! Supports window transparency via `AlphaMode::Premultiplied` on
//! platforms that support it (Wayland, macOS, DRM/KMS).
//!
//! A window that has drawn nothing for its idle period drops its softbuffer
//! surface, and the buffers with it (`Presenter`, #2843), and one presented
//! far smaller than its surface has been makes a new surface rather than
//! keep the large one's buffers (`Presenter`'s shrink rule).

use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rinch_core::element::IdleTrim;
use softbuffer::AlphaMode;
use winit::window::Window;

use self::damage::Changes;
use super::event_host::platform::RawHandles;

#[path = "softbuffer_damage.rs"]
pub(crate) mod damage;
#[path = "softbuffer_hosted.rs"]
mod hosted;
#[path = "softbuffer_presenter.rs"]
mod presenter;
#[cfg(test)]
pub(crate) use presenter::ShownFrame;
pub(crate) use presenter::{IdleTrimmed, PresentTarget, Presenter};

/// A software renderer that presents RGBA8 pixels to a window via softbuffer.
///
/// Its softbuffer surface is dropped once the window has drawn nothing for
/// its idle period ([`IdleTrim`], #2843), the buffers with it, and the next
/// present makes a new one. See `Presenter`.
pub struct SoftbufferRenderer {
    inner: IdleTrimmed<WindowSurface>,
    /// Its frames are held to the monitor's refresh interval: not on
    /// Wayland, where each present waits for a frame callback (#3317).
    paced_by_interval: bool,
}

/// Whether only the event thread may draw on a window: macOS lets nothing but
/// the process's main thread touch a view, and softbuffer refuses there.
const EVENT_THREAD_ONLY: bool = cfg!(target_os = "macos");

/// A window's softbuffer surface, drawn on by the interface or kept by the
/// event thread.
enum WindowSurface {
    Own(SoftSurface),
    Hosted(hosted::HostedSurface),
}

impl PresentTarget for WindowSurface {
    fn present(&mut self, pixels: &[u8], width: u32, height: u32, changes: Changes<'_>) {
        match self {
            Self::Own(surface) => surface.present(pixels, width, height, changes),
            Self::Hosted(surface) => surface.present(pixels, width, height, changes),
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        match self {
            Self::Own(surface) => surface.resize(width, height),
            Self::Hosted(surface) => surface.resize(width, height),
        }
    }

    fn request_frame_callback(&self) {
        match self {
            Self::Own(surface) => surface.request_frame_callback(),
            Self::Hosted(surface) => surface.request_frame_callback(),
        }
    }
}

/// A softbuffer surface on a window: a desktop window's [`PresentTarget`].
/// Its buffers live as long as it does.
pub(crate) struct SoftSurface {
    surface: softbuffer::Surface<RawHandles, RawHandles>,
    /// The window drawn on, which must outlive `surface`: declared after it.
    /// `None` for one the event thread keeps, and drops before its window.
    window: Option<Arc<dyn Window>>,
    width: u32,
    height: u32,
    /// Whether the surface was actually configured with premultiplied alpha (i.e.
    /// transparency is honored).
    ///
    /// This tracks the *resolved* alpha mode, NOT the requested `transparent`
    /// flag, because the two can diverge: e.g. the X11 backend does not support
    /// `Premultiplied`, so a `transparent: true` window still falls back to
    /// `AlphaMode::Opaque` — under which *every* presented pixel must be opaque or
    /// softbuffer's `present()` assertion fires. Gating alpha on the request
    /// instead of the resolved mode would write translucent pixels into an opaque
    /// surface and panic.
    premultiplied: bool,
    /// Whether the window keeps what it was last given (a Wayland one):
    /// only there is a present's damage less than the whole surface, since
    /// elsewhere a present also repairs an expose.
    retains: bool,
    /// The generations of its latest presents, the latest first
    /// (`damage::rects_to_copy`): what each of its buffers holds.
    presented: VecDeque<Option<u64>>,
}

/// Whether `window` is a Wayland surface, which keeps the buffer it was last
/// given.
fn retains_contents(window: &dyn Window) -> bool {
    use super::event_host::platform::{WindowSystem, window_system_of};
    window_system_of(window) == WindowSystem::Wayland
}

impl SoftbufferRenderer {
    /// Create a new software renderer for the given window. It keeps its
    /// buffers for its life ([`IdleTrim::Never`]): a trim needs the event
    /// loop to call `service_idle_trim` at the timer's wake, which only the
    /// runtime's own windows do (they are made with `with_idle_trim`).
    pub fn new(window: Arc<dyn Window>, width: u32, height: u32, transparent: bool) -> Self {
        Self::with_idle_trim(window, width, height, transparent, IdleTrim::Never)
    }

    /// [`Self::new`] with the window's [`IdleTrim`]
    /// (`WindowProps::idle_trim`).
    pub(crate) fn with_idle_trim(
        window: Arc<dyn Window>,
        width: u32,
        height: u32,
        transparent: bool,
        idle_trim: IdleTrim,
    ) -> Self {
        let retains = retains_contents(&*window);
        let hosted = EVENT_THREAD_ONLY && super::interface_thread::is_here();
        let own = (!hosted).then(|| {
            // SAFETY: `make` and each surface it makes hold the window.
            let handles = unsafe { RawHandles::take(&*window) }.unwrap();
            (softbuffer::Context::new(handles).unwrap(), handles)
        });
        let make = move |w: u32, h: u32| match &own {
            Some((context, handles)) => WindowSurface::Own(SoftSurface::new(
                context,
                *handles,
                Some(window.clone()),
                (w, h),
                transparent,
                retains,
            )),
            None => {
                WindowSurface::Hosted(hosted::HostedSurface::new(window.clone(), move |real| {
                    // SAFETY: the event thread drops the surface before the window.
                    let handles = unsafe { RawHandles::take(real) }.unwrap();
                    let context = softbuffer::Context::new(handles).unwrap();
                    SoftSurface::new(&context, handles, None, (w, h), transparent, retains)
                }))
            }
        };
        // The first surface is made now, as it always was: a window that
        // cannot have one fails here rather than at its first frame. Later
        // ones are made by the first present after an idle trim.
        let mut first = Some(make(width.max(1), height.max(1)));
        let make = move |w, h| first.take().unwrap_or_else(|| make(w, h));
        Self {
            inner: IdleTrimmed::new(Presenter::new(retains, idle_trim.period(), make)),
            // A Wayland surface (the one that retains its buffer) is paced
            // by frame callbacks.
            // Not from an interface thread: winit's callback, asked for on
            // another thread, could miss the commit it belongs to.
            paced_by_interval: !retains || super::interface_thread::is_here(),
        }
    }

    /// How long the window draws nothing before its buffers are given back
    /// ([`Presenter::idle_period`]): `None`, never.
    pub(crate) fn idle_period(&self) -> Option<Duration> {
        self.inner.idle_period()
    }

    /// Present the painter's frame `generation`, unless the surface already
    /// shows it ([`ShownFrame`](presenter::ShownFrame), #2698). Returns whether it presented.
    /// `log` says what each recent frame changed, so the present copies
    /// only what its buffer lacks (#3312).
    pub(crate) fn present_frame(
        &mut self,
        pixels: &[u8],
        width: u32,
        height: u32,
        generation: u64,
        log: &crate::app::pixels_log::PixelsLog,
    ) -> bool {
        self.inner
            .present_frame(pixels, width, height, generation, Some(log), Instant::now())
    }

    /// Present RGBA8 pixels to the window, whatever it shows
    /// (`SoftSurface`'s `present`).
    pub fn present_pixels(&mut self, pixels: &[u8], width: u32, height: u32) {
        self.inner
            .present_pixels(pixels, width, height, Instant::now());
    }

    /// Resize the surface to new dimensions (`Presenter::resize`). A
    /// present at another size resizes it too. With no surface (after an
    /// idle trim), or a size far below the largest the surface has had (the
    /// shrink rule), the next present makes one at the size of its frame.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.inner.resize(width, height);
    }

    /// Drop the surface, and its buffers, if the window has drawn nothing
    /// for its idle period (#2843). Called at every wake of the event loop.
    /// Returns [`Self::take_trimmed`] (the window's `[PERF] trimmed` line,
    /// #2852).
    pub(crate) fn service_idle_trim(&mut self) -> bool {
        self.inner.service_idle_trim(Instant::now());
        self.take_trimmed()
    }

    /// Whether an idle trim dropped the surface since the last call, at a
    /// wake or inside a redraw that presented nothing (the window's
    /// `[PERF] trimmed` line, #2852).
    pub(crate) fn take_trimmed(&mut self) -> bool {
        let trimmed = self.inner.take_trimmed();
        if trimmed {
            tracing::debug!("rinch: an idle window's software buffers were released (#2843)");
        }
        trimmed
    }

    /// Whether a present made the surface again after an idle trim since the
    /// last call (the window's `[PERF] untrimmed` line, #2852).
    pub(crate) fn take_untrimmed(&mut self) -> bool {
        self.inner.take_untrimmed()
    }

    /// How many frames the renderer has presented: a redraw that moved it
    /// presented one, which the window's frame pacing counts from (#3317).
    pub(crate) fn presents(&self) -> u64 {
        self.inner.presenter().presents()
    }

    /// Whether its frames are held to the monitor's refresh interval, rather
    /// than paced by Wayland frame callbacks (#3317).
    pub(crate) fn paced_by_interval(&self) -> bool {
        self.paced_by_interval
    }
}

impl SoftSurface {
    /// A surface on `window`, configured at `width` x `height`. Its buffers
    /// are allocated by its first present.
    fn new(
        context: &softbuffer::Context<RawHandles>,
        handles: RawHandles,
        window: Option<Arc<dyn Window>>,
        (width, height): (u32, u32),
        transparent: bool,
        retains: bool,
    ) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let mut surface = softbuffer::Surface::new(context, handles).unwrap();

        // Honor transparency only if the backend actually supports premultiplied
        // alpha; otherwise fall back to Opaque. Remember the *resolved* choice so
        // `present` can uphold the Opaque invariant regardless of request.
        let premultiplied = transparent && surface.supports_alpha_mode(AlphaMode::Premultiplied);
        let alpha_mode = if premultiplied {
            AlphaMode::Premultiplied
        } else {
            AlphaMode::Opaque
        };

        surface
            .configure(
                NonZeroU32::new(width).unwrap(),
                NonZeroU32::new(height).unwrap(),
                alpha_mode,
            )
            .unwrap();

        Self {
            surface,
            window,
            width,
            height,
            premultiplied,
            retains,
            presented: VecDeque::new(),
        }
    }

    /// Have the present reach the X server. softbuffer leaves it in the
    /// buffer of the connection it shares with winit, whose loop flushes it
    /// before it sleeps. From an interface thread that loop is asleep already
    /// (#3893), so it is woken: the last frame before an idle time would stay
    /// unseen until something else happened. softbuffer flushes Wayland's
    /// itself, and Windows has the frame once it is presented.
    fn send_off(&self) {
        if cfg!(freedesktop) && !self.retains && super::interface_thread::is_here() {
            if let Some(window) = &self.window {
                super::event_host::on_window(&**window, |_| {});
            }
        }
    }
}

impl PresentTarget for SoftSurface {
    /// Resize the surface to new dimensions. softbuffer grows the buffers
    /// behind it to fit and never shrinks them ([`Presenter`]'s shrink rule
    /// is what gives the memory back).
    fn resize(&mut self, width: u32, height: u32) {
        self.width = width.max(1);
        self.height = height.max(1);
        // Buffers of another size hold no frame this one can build on.
        self.presented.clear();
        self.surface
            .resize(
                NonZeroU32::new(self.width).unwrap(),
                NonZeroU32::new(self.height).unwrap(),
            )
            .unwrap();
    }

    /// Ask winit for a frame callback in the commit the present makes
    /// (#3317): on Wayland it holds the window's next `RedrawRequested` until
    /// the compositor answers, once a refresh, so frames are paced to the
    /// display. softbuffer asks for none of its own. Nothing elsewhere.
    fn request_frame_callback(&self) {
        // Paced by the interval instead on an interface thread.
        if !super::interface_thread::is_here() {
            if let Some(window) = &self.window {
                window.pre_present_notify();
            }
        }
    }

    /// Present RGBA8 pixels to the window.
    ///
    /// `pixels` is `width * height * 4` bytes, RGBA8, tightly packed. The
    /// softbuffer surface, however, may pad each row to a wider `byte_stride`
    /// (notably the Wayland backend), so the buffer is walked row by row at
    /// its own stride (`damage::copy_into`). A flat 1:1 index copy would
    /// misalign every row past the first and shear the image on any
    /// padded-stride surface.
    ///
    /// Only what changed since the frame the buffer holds is copied, when
    /// that is known (`damage::rects_to_copy`, #3312), and on a surface that
    /// keeps its contents only that is damaged.
    ///
    /// Under `AlphaMode::Opaque` every presented pixel must be opaque (softbuffer
    /// asserts this in `present()`), so the padding columns beyond the source
    /// width — which the source never covers — are still written opaque.
    /// Under premultiplied alpha the source alpha is passed through and the
    /// padding is left fully transparent.
    fn present(&mut self, pixels: &[u8], width: u32, height: u32, changes: Changes<'_>) {
        let (width, height) = (width.max(1), height.max(1));
        if width != self.width || height != self.height {
            self.resize(width, height);
        }

        let mut buffer = self.surface.next_buffer().unwrap();
        let rects = damage::rects_to_copy(buffer.age(), &self.presented, &changes);
        let stride = buffer.byte_stride().get() as usize / 4;
        damage::copy_into(
            buffer.pixels(),
            stride,
            pixels,
            (width, height),
            rects.as_deref(),
            self.premultiplied,
        );
        damage::note_presented(&mut self.presented, &changes);
        match rects {
            Some(rects) if self.retains => buffer
                .present_with_damage(&damage::damage_rects(&rects))
                .unwrap(),
            _ => buffer.present().unwrap(),
        }
        self.send_off();
    }
}
