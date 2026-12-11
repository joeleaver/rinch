//! One PipeWire input stream on a loop of its own, through the libpipewire
//! loaded at run time (`loader`): connect to the portal's remote, offer
//! the formats `pod::enum_format` names, and hand each buffer to a
//! [`Handler`] until it asks to stop or the stream leaves the graph.
//!
//! Everything here runs on the calling thread: the loop's callbacks are
//! called from inside `pw_main_loop_run`, which is why they can reach the
//! state through a plain pointer.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::os::fd::{IntoRawFd, OwnedFd};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;

use super::ffi::{self, PwBuffer, PwStreamEvents, SpaHook, SpaLoopUtilsMethods, SpaPod};
use super::loader::Libpipewire;
use super::pod::{self, FormatInfo};

/// What the stream's owner does with it.
pub(super) trait Handler {
    /// A buffer's valid bytes (a picture of `info`, rows `stride` apart).
    fn frame(&mut self, bytes: &[u8], stride: i32, info: FormatInfo);
    /// Every tick of the loop's timer. `true` ends the loop.
    fn tick(&mut self) -> bool;
}

/// What the callbacks share, behind the pointer libpipewire hands back.
struct State<'h> {
    lib: &'static Libpipewire,
    stream: *mut ffi::PwStream,
    main_loop: *mut ffi::PwMainLoop,
    format: FormatInfo,
    /// The stream left the graph (its node removed) or failed, or a
    /// handler panicked: the loop ends at the next tick.
    over: bool,
    handler: &'h mut dyn Handler,
}

impl State<'_> {
    /// Run `f`; a panic ends the stream rather than unwinding into C.
    fn guarded(&mut self, f: impl FnOnce(&mut Self)) {
        if catch_unwind(AssertUnwindSafe(|| f(self))).is_err() {
            tracing::warn!("rinch-screen-capture: a capture callback panicked; ending the share");
            self.over = true;
        }
    }
}

/// The objects made, destroyed in reverse order however `run` ends.
struct Objects {
    lib: &'static Libpipewire,
    main_loop: *mut ffi::PwMainLoop,
    context: *mut ffi::PwContext,
    core: *mut ffi::PwCore,
    stream: *mut ffi::PwStream,
    /// The timer and the loop utils' object and methods it was made on.
    timer: Option<(*mut ffi::SpaSource, *mut c_void, *const SpaLoopUtilsMethods)>,
}

impl Drop for Objects {
    fn drop(&mut self) {
        let s = &self.lib.symbols;
        // SAFETY: each pointer is one this run made and has not freed, or
        // null; the loop is not running.
        unsafe {
            if let Some((source, object, methods)) = self.timer {
                ((*methods).destroy_source)(object, source);
            }
            if !self.stream.is_null() {
                (s.pw_stream_destroy)(self.stream);
            }
            if !self.core.is_null() {
                (s.pw_core_disconnect)(self.core);
            }
            if !self.context.is_null() {
                (s.pw_context_destroy)(self.context);
            }
            if !self.main_loop.is_null() {
                (s.pw_main_loop_destroy)(self.main_loop);
            }
        }
    }
}

static EVENTS: PwStreamEvents = PwStreamEvents {
    version: 0,
    destroy: None,
    state_changed: Some(on_state_changed),
    control_info: None,
    io_changed: None,
    param_changed: Some(on_param_changed),
    add_buffer: None,
    remove_buffer: None,
    process: Some(on_process),
    drained: None,
};

/// Whether a stream state means the source is gone for good: the node was
/// removed (the share was stopped) or the stream failed.
pub(super) fn leaves_the_graph(state: c_int) -> bool {
    matches!(
        state,
        ffi::PW_STREAM_STATE_UNCONNECTED | ffi::PW_STREAM_STATE_ERROR
    )
}

unsafe extern "C" fn on_state_changed(
    data: *mut c_void,
    old: c_int,
    new: c_int,
    error: *const c_char,
) {
    // SAFETY: `data` is the `State` `run` registered, alive while the loop
    // runs, and nothing else borrows it during a callback.
    let state = unsafe { &mut *data.cast::<State>() };
    let error = (!error.is_null())
        // SAFETY: a NUL-terminated message, valid for the call.
        .then(|| unsafe { CStr::from_ptr(error) }.to_string_lossy());
    state.guarded(|_| tracing::debug!("PipeWire stream state: {old} -> {new} {error:?}"));
    if leaves_the_graph(new) {
        state.over = true;
    }
}

unsafe extern "C" fn on_param_changed(data: *mut c_void, id: u32, param: *const SpaPod) {
    // SAFETY: as in `on_state_changed`.
    let state = unsafe { &mut *data.cast::<State>() };
    if id != pod::SPA_PARAM_FORMAT || param.is_null() {
        return;
    }
    // SAFETY: a pod starts with its body's size, and the whole pod (header
    // and body) is readable for the call.
    let bytes = unsafe {
        let size = param.cast::<u32>().read_unaligned() as usize;
        std::slice::from_raw_parts(param.cast::<u8>(), size + 8)
    };
    state.guarded(|st| {
        st.format = pod::parse_video_format(bytes);
        tracing::debug!("negotiated format: {:?}", st.format);
    });
}

unsafe extern "C" fn on_process(data: *mut c_void) {
    // SAFETY: as in `on_state_changed`.
    let state = unsafe { &mut *data.cast::<State>() };
    let s = &state.lib.symbols;
    // SAFETY: the stream is this run's, and a dequeued buffer is ours until
    // it is queued again, below.
    let buffer = unsafe { (s.pw_stream_dequeue_buffer)(state.stream) };
    if buffer.is_null() {
        return;
    }
    // SAFETY: the buffer and what it points to are libpipewire's, valid
    // until it is queued back.
    if let Some((bytes, stride)) = unsafe { valid_bytes(buffer) } {
        let info = state.format;
        if info.width > 0 && info.height > 0 {
            state.guarded(|st| st.handler.frame(bytes, stride, info));
        }
    }
    // SAFETY: the buffer was dequeued from this stream above.
    unsafe { (s.pw_stream_queue_buffer)(state.stream, buffer) };
}

/// A buffer's first plane: its chunk's valid bytes, bounds-checked against
/// the mapped size, and its stride.
///
/// # Safety
///
/// `buffer` is a dequeued `pw_buffer`, valid for `'a`.
unsafe fn valid_bytes<'a>(buffer: *mut PwBuffer) -> Option<(&'a [u8], i32)> {
    // SAFETY: the caller's.
    unsafe {
        let spa = (*buffer).buffer;
        if spa.is_null() || (*spa).n_datas == 0 || (*spa).datas.is_null() {
            return None;
        }
        let d = &*(*spa).datas;
        if d.data.is_null() || d.chunk.is_null() {
            return None;
        }
        let chunk = &*d.chunk;
        let (offset, size) = (chunk.offset as usize, chunk.size as usize);
        if size == 0 {
            return None;
        }
        let mapped = std::slice::from_raw_parts(d.data.cast::<u8>(), d.maxsize as usize);
        Some((mapped.get(offset..offset.checked_add(size)?)?, chunk.stride))
    }
}

unsafe extern "C" fn on_timer(data: *mut c_void, _expirations: u64) {
    // SAFETY: as in `on_state_changed`.
    let state = unsafe { &mut *data.cast::<State>() };
    let mut quit = state.over;
    state.guarded(|st| quit |= st.handler.tick());
    if quit || state.over {
        // SAFETY: the loop is running on this thread.
        unsafe { (state.lib.symbols.pw_main_loop_quit)(state.main_loop) };
    }
}

/// Stream the portal's node `node_id` over the remote `fd` until
/// `handler.tick` says to stop or the stream leaves the graph. Blocks.
pub(super) fn run(
    lib: &'static Libpipewire,
    fd: OwnedFd,
    node_id: u32,
    tick: Duration,
    handler: &mut dyn Handler,
) -> Result<(), String> {
    let s = &lib.symbols;
    // The listener's hook and the state the callbacks see. Declared before
    // `objects` so that they are dropped after it on every path, a panic's
    // unwinding included: destroying the stream calls back into `state` and
    // unlinks `hook`.
    let mut state: Box<State>;
    let mut hook: Box<SpaHook>;
    let mut objects = Objects {
        lib,
        main_loop: std::ptr::null_mut(),
        context: std::ptr::null_mut(),
        core: std::ptr::null_mut(),
        stream: std::ptr::null_mut(),
        timer: None,
    };
    // SAFETY: the calls below follow libpipewire's API: each object is made
    // from the one before, checked for null, and freed by `objects` in
    // reverse order. The listener's hook and the state are boxed, so they
    // do not move, and are declared first, so `objects` (the stream, the
    // timer) is dropped before them.
    unsafe {
        objects.main_loop = (s.pw_main_loop_new)(std::ptr::null());
        if objects.main_loop.is_null() {
            return Err("pw_main_loop_new failed".into());
        }
        let pw_loop = (s.pw_main_loop_get_loop)(objects.main_loop);
        objects.context = (s.pw_context_new)(pw_loop, std::ptr::null_mut(), 0);
        if objects.context.is_null() {
            return Err("pw_context_new failed".into());
        }
        // libpipewire owns the fd from here and closes it with the core. If
        // it fails before making the core it may leave the fd open, once per
        // failed share: there is no way to tell, so it is not closed here
        // (closing a descriptor libpipewire did close could close another).
        objects.core =
            (s.pw_context_connect_fd)(objects.context, fd.into_raw_fd(), std::ptr::null_mut(), 0);
        if objects.core.is_null() {
            return Err("pw_context_connect_fd failed".into());
        }
        let props = (s.pw_properties_new_string)(
            c"media.type=Video media.category=Capture media.role=Screen".as_ptr(),
        );
        objects.stream = (s.pw_stream_new)(objects.core, c"rinch-screen-capture".as_ptr(), props);
        if objects.stream.is_null() {
            return Err("pw_stream_new failed".into());
        }

        state = Box::new(State {
            lib,
            stream: objects.stream,
            main_loop: objects.main_loop,
            format: FormatInfo::default(),
            over: false,
            handler,
        });
        let data: *mut c_void = (&raw mut *state).cast();
        hook = Box::new(SpaHook::zeroed());
        (s.pw_stream_add_listener)(objects.stream, &raw mut *hook, &EVENTS, data);

        let offer = pod::enum_format();
        let mut params = [offer.as_ptr().cast::<SpaPod>()];
        let res = (s.pw_stream_connect)(
            objects.stream,
            ffi::PW_DIRECTION_INPUT,
            node_id,
            ffi::PW_STREAM_FLAG_AUTOCONNECT | ffi::PW_STREAM_FLAG_MAP_BUFFERS,
            params.as_mut_ptr(),
            1,
        );
        if res < 0 {
            drop(objects);
            return Err(format!("pw_stream_connect failed: {res}"));
        }

        // The timer: `pw_loop_add_timer` and `pw_loop_update_timer`, which
        // the headers make inline calls through the loop's utils.
        let utils = (*pw_loop).utils;
        let (object, methods) = (
            (*utils).cb.data,
            (*utils).cb.funcs.cast::<SpaLoopUtilsMethods>(),
        );
        let source = ((*methods).add_timer)(object, on_timer, data);
        if source.is_null() {
            drop(objects);
            return Err("adding the loop's timer failed".into());
        }
        objects.timer = Some((source, object, methods));
        let mut every = ffi::libc_timespec {
            tv_sec: tick.as_secs() as isize,
            tv_nsec: tick.subsec_nanos() as isize,
        };
        let mut interval = ffi::libc_timespec { ..every };
        ((*methods).update_timer)(object, source, &mut every, &mut interval, false);

        tracing::debug!("PipeWire stream connected, starting capture loop");
        (s.pw_main_loop_run)(objects.main_loop);
    }
    // Everything that can call back into `state` goes first: the timer, the
    // stream (and with it the listener), then the rest. `hook` and `state`
    // follow, as they were declared before `objects`.
    drop(objects);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_gone_stream_ends_the_share() {
        assert!(leaves_the_graph(ffi::PW_STREAM_STATE_UNCONNECTED));
        assert!(leaves_the_graph(ffi::PW_STREAM_STATE_ERROR));
        // Connecting, paused, streaming.
        for live in [1, 2, 3] {
            assert!(!leaves_the_graph(live));
        }
    }
}
