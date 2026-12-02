//! The part of libmpv's C API this crate uses (`client.h`, `render.h` and
//! `stream_cb.h`), written out by hand so that nothing links the library.
//!
//! Every layout and value below is the same in client API 1.109 (mpv 0.33 and
//! 0.34) and in every 2.x so far, which is what `loader` accepts.

use std::ffi::{c_char, c_int, c_ulong, c_void};

use crate::libmpv_error::LibmpvError;

/// An opaque `mpv_handle`.
#[repr(C)]
pub struct MpvHandle {
    _private: [u8; 0],
}

/// An opaque `mpv_render_context`.
#[repr(C)]
pub struct MpvRenderContext {
    _private: [u8; 0],
}

pub const MPV_ERROR_INVALID_PARAMETER: c_int = -4;
pub const MPV_ERROR_OPTION_NOT_FOUND: c_int = -5;
pub const MPV_ERROR_LOADING_FAILED: c_int = -13;

pub const MPV_END_FILE_REASON_STOP: c_int = 2;

pub const MPV_FORMAT_NONE: c_int = 0;
pub const MPV_FORMAT_STRING: c_int = 1;
pub const MPV_FORMAT_FLAG: c_int = 3;
pub const MPV_FORMAT_INT64: c_int = 4;
pub const MPV_FORMAT_DOUBLE: c_int = 5;

pub const MPV_EVENT_NONE: c_int = 0;
pub const MPV_EVENT_SHUTDOWN: c_int = 1;
pub const MPV_EVENT_COMMAND_REPLY: c_int = 5;
pub const MPV_EVENT_START_FILE: c_int = 6;
pub const MPV_EVENT_END_FILE: c_int = 7;
pub const MPV_EVENT_FILE_LOADED: c_int = 8;
pub const MPV_EVENT_PLAYBACK_RESTART: c_int = 21;
pub const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;

pub const MPV_RENDER_PARAM_INVALID: c_int = 0;
pub const MPV_RENDER_PARAM_API_TYPE: c_int = 1;
pub const MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;
pub const MPV_RENDER_PARAM_SW_SIZE: c_int = 17;
pub const MPV_RENDER_PARAM_SW_FORMAT: c_int = 18;
pub const MPV_RENDER_PARAM_SW_STRIDE: c_int = 19;
pub const MPV_RENDER_PARAM_SW_POINTER: c_int = 20;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MpvEvent {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MpvEventProperty {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

/// `mpv_event_start_file`, since 1.108.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MpvEventStartFile {
    pub playlist_entry_id: i64,
}

/// The head of `mpv_event_end_file`. Later API versions append fields; this
/// crate only reads these, all there since 1.108, through a pointer mpv owns.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MpvEventEndFile {
    pub reason: c_int,
    pub error: c_int,
    pub playlist_entry_id: i64,
}

#[repr(C)]
pub struct MpvRenderParam {
    pub kind: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvStreamCbInfo {
    pub cookie: *mut c_void,
    pub read_fn: Option<unsafe extern "C" fn(*mut c_void, *mut c_char, u64) -> i64>,
    pub seek_fn: Option<unsafe extern "C" fn(*mut c_void, i64) -> i64>,
    pub size_fn: Option<unsafe extern "C" fn(*mut c_void) -> i64>,
    pub close_fn: Option<unsafe extern "C" fn(*mut c_void)>,
    pub cancel_fn: Option<unsafe extern "C" fn(*mut c_void)>,
}

pub type StreamOpenFn =
    unsafe extern "C" fn(*mut c_void, *mut c_char, *mut MpvStreamCbInfo) -> c_int;

pub type RenderUpdateFn = unsafe extern "C" fn(*mut c_void);

/// Declares [`Symbols`]: one field per function, resolved together, so a
/// library missing any one of them is an error at load and never a call
/// through a bad pointer later.
macro_rules! symbols {
    ($($name:ident: fn($($arg:ty),* $(,)?) $(-> $ret:ty)?;)*) => {
        /// Every libmpv function this crate calls.
        pub struct Symbols {
            $(pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }

        impl Symbols {
            /// The names of the functions, as libmpv exports them.
            #[cfg(test)]
            pub const NAMES: &[&str] = &[$(stringify!($name)),*];

            /// Resolve every function, or name the first one missing.
            ///
            /// # Safety
            ///
            /// `library` must be a libmpv whose client API the declarations
            /// above describe, and must stay loaded while the result is used.
            pub unsafe fn resolve(
                library: &libloading::Library,
                path: &std::path::Path,
            ) -> Result<Self, LibmpvError> {
                Ok(Self {
                    $($name: {
                        let name = concat!(stringify!($name), "\0");
                        // SAFETY: the type is the function's C declaration,
                        // and the caller promises the library matches it and
                        // outlives the pointer copied out.
                        *unsafe { library.get(name.as_bytes()) }.map_err(|_| {
                            LibmpvError::MissingSymbol {
                                path: path.to_owned(),
                                symbol: stringify!($name),
                            }
                        })?
                    },)*
                })
            }
        }
    };
}

/// `mpv_client_api_version`, resolved alone first: what version a library is
/// decides whether the rest can be expected.
pub type ClientApiVersionFn = unsafe extern "C" fn() -> c_ulong;

symbols! {
    mpv_error_string: fn(c_int) -> *const c_char;
    mpv_free: fn(*mut c_void);
    mpv_create: fn() -> *mut MpvHandle;
    mpv_initialize: fn(*mut MpvHandle) -> c_int;
    mpv_destroy: fn(*mut MpvHandle);
    mpv_set_option_string: fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int;
    mpv_command: fn(*mut MpvHandle, *mut *const c_char) -> c_int;
    mpv_command_async: fn(*mut MpvHandle, u64, *mut *const c_char) -> c_int;
    mpv_set_property: fn(*mut MpvHandle, *const c_char, c_int, *mut c_void) -> c_int;
    mpv_get_property: fn(*mut MpvHandle, *const c_char, c_int, *mut c_void) -> c_int;
    mpv_observe_property: fn(*mut MpvHandle, u64, *const c_char, c_int) -> c_int;
    mpv_wait_event: fn(*mut MpvHandle, f64) -> *mut MpvEvent;
    mpv_render_context_create:
        fn(*mut *mut MpvRenderContext, *mut MpvHandle, *mut MpvRenderParam) -> c_int;
    mpv_render_context_set_update_callback:
        fn(*mut MpvRenderContext, Option<RenderUpdateFn>, *mut c_void);
    mpv_render_context_render: fn(*mut MpvRenderContext, *mut MpvRenderParam) -> c_int;
    mpv_render_context_free: fn(*mut MpvRenderContext);
    mpv_stream_cb_add_ro:
        fn(*mut MpvHandle, *const c_char, *mut c_void, StreamOpenFn) -> c_int;
}
