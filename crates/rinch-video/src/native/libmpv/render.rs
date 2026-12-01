//! mpv's software render context.

use std::ffi::{c_int, c_void};
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use super::ffi::{self, MpvRenderContext, MpvRenderParam};
use super::handle::Handle;
use super::loader::Libmpv;
use crate::error::VideoError;

/// Renders a core's video into memory.
pub(crate) struct RenderContext {
    lib: &'static Libmpv,
    ctx: NonNull<MpvRenderContext>,
    /// Set by mpv when there is a new frame. mpv holds a pointer to it until
    /// the context is freed.
    needs_render: Arc<AtomicBool>,
    /// The core, which must outlive the context.
    _core: Arc<Mutex<Handle>>,
}

// SAFETY: a render context may be used from any thread, one at a time; every
// method that renders takes `&mut self`.
unsafe impl Send for RenderContext {}

/// Called by mpv, from any thread, when there is a new frame.
unsafe extern "C" fn on_update(flag: *mut c_void) {
    // SAFETY: `flag` is the `AtomicBool` given with this callback, kept alive
    // until the context is freed, after which mpv no longer calls this.
    unsafe { &*flag.cast::<AtomicBool>() }.store(true, Ordering::Release);
}

impl RenderContext {
    pub fn new(core: &Arc<Mutex<Handle>>) -> Result<Self, VideoError> {
        let handle = core.lock().unwrap_or_else(PoisonError::into_inner);
        let lib = handle.lib();
        let mut params = [
            MpvRenderParam {
                kind: ffi::MPV_RENDER_PARAM_API_TYPE,
                data: c"sw".as_ptr().cast_mut().cast(),
            },
            MpvRenderParam {
                kind: ffi::MPV_RENDER_PARAM_INVALID,
                data: ptr::null_mut(),
            },
        ];
        let mut ctx = ptr::null_mut();
        // SAFETY: the core is live; the parameter list ends with INVALID and
        // holds what each kind asks for.
        let code = unsafe {
            (lib.symbols.mpv_render_context_create)(&mut ctx, handle.as_ptr(), params.as_mut_ptr())
        };
        drop(handle);
        let ctx = NonNull::new(ctx)
            .filter(|_| code >= 0)
            .ok_or_else(|| VideoError::Mpv {
                action: "create the software renderer",
                message: lib.error_string(code),
            })?;
        let needs_render = Arc::new(AtomicBool::new(false));
        // SAFETY: the context is live, and `needs_render` outlives it (`Drop`
        // frees the context before the fields are dropped).
        unsafe {
            (lib.symbols.mpv_render_context_set_update_callback)(
                ctx.as_ptr(),
                Some(on_update),
                Arc::as_ptr(&needs_render).cast_mut().cast(),
            );
        }
        Ok(Self {
            lib,
            ctx,
            needs_render,
            _core: Arc::clone(core),
        })
    }

    /// Whether there is a new frame since this was last asked.
    pub fn take_update(&self) -> bool {
        self.needs_render.swap(false, Ordering::AcqRel)
    }

    /// Render the current frame as RGBX rows of exactly `width` pixels.
    ///
    /// Panics unless `pixels` is `width * height * 4` bytes long.
    pub fn render(&mut self, pixels: &mut [u8], width: u32, height: u32) {
        let stride = width as usize * 4;
        assert_eq!(Some(pixels.len()), stride.checked_mul(height as usize));
        let (Ok(w), Ok(h)) = (c_int::try_from(width), c_int::try_from(height)) else {
            return;
        };
        let mut size: [c_int; 2] = [w, h];
        let mut stride = stride;
        // Don't block: frame pacing is handled by the update callback's flag.
        let mut block: c_int = 0;
        let mut params = [
            MpvRenderParam {
                kind: ffi::MPV_RENDER_PARAM_SW_SIZE,
                data: size.as_mut_ptr().cast(),
            },
            MpvRenderParam {
                kind: ffi::MPV_RENDER_PARAM_SW_FORMAT,
                data: c"rgb0".as_ptr().cast_mut().cast(),
            },
            MpvRenderParam {
                kind: ffi::MPV_RENDER_PARAM_SW_STRIDE,
                data: (&raw mut stride).cast(),
            },
            MpvRenderParam {
                kind: ffi::MPV_RENDER_PARAM_SW_POINTER,
                data: pixels.as_mut_ptr().cast(),
            },
            MpvRenderParam {
                kind: ffi::MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                data: (&raw mut block).cast(),
            },
            MpvRenderParam {
                kind: ffi::MPV_RENDER_PARAM_INVALID,
                data: ptr::null_mut(),
            },
        ];
        // SAFETY: the context is live and `&mut self` makes this the only
        // render; every parameter points to the type its kind asks for, and
        // the buffer is exactly the size the stride and height describe.
        let code = unsafe {
            (self.lib.symbols.mpv_render_context_render)(self.ctx.as_ptr(), params.as_mut_ptr())
        };
        if code < 0 {
            tracing::warn!("mpv SW render failed: {}", self.lib.error_string(code));
        }
        // Note: we do NOT call report_swap() here. With SW rendering, each
        // report_swap() advances mpv's internal timing, causing fast-forward.
        // Instead, we let the audio clock drive playback and just render the
        // frame at the current audio position via BLOCK=0.
    }
}

impl Drop for RenderContext {
    fn drop(&mut self) {
        // SAFETY: the context is live and nothing uses it after this. The core
        // is still alive (`_core`), and mpv stops calling `on_update` before
        // this returns, so `needs_render` is dropped after its last use.
        unsafe { (self.lib.symbols.mpv_render_context_free)(self.ctx.as_ptr()) };
    }
}
