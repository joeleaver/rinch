//! The part of libpipewire's C API the capture uses, written out by hand so
//! that nothing links the library (#3325) and nothing runs bindgen at build
//! time (#3326: `libspa-sys` 0.8's bindgen 0.69 read libclang 22's structs
//! as opaque).
//!
//! Every layout below is the same in every libpipewire-0.3 (the soname is
//! the ABI promise, 0.3.x and 1.x alike). The structs that libspa defines
//! in its headers only (`spa_buffer`, `spa_data`, `spa_chunk`, `spa_hook`,
//! the loop's interface) are part of that ABI too: a client and the
//! library exchange them by pointer.

use std::ffi::{c_char, c_int, c_void};

use libloading::Library;

/// Opaque libpipewire objects.
macro_rules! opaque {
    ($($name:ident),* $(,)?) => {$(
        #[repr(C)]
        pub struct $name {
            _private: [u8; 0],
        }
    )*};
}
opaque!(
    PwMainLoop,
    PwContext,
    PwCore,
    PwStream,
    PwProperties,
    SpaSource,
    SpaPod
);

/// `struct pw_loop`: the head is the four interfaces; only `utils` is used.
#[repr(C)]
pub struct PwLoop {
    pub system: *mut c_void,
    pub loop_: *mut c_void,
    pub control: *mut c_void,
    pub utils: *mut SpaInterface,
}

/// `struct spa_callbacks`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SpaCallbacks {
    pub funcs: *const c_void,
    pub data: *mut c_void,
}

/// `struct spa_interface`.
#[repr(C)]
pub struct SpaInterface {
    pub type_: *const c_char,
    pub version: u32,
    pub cb: SpaCallbacks,
}

pub type TimerFn = unsafe extern "C" fn(data: *mut c_void, expirations: u64);

/// `struct spa_loop_utils_methods`, version 0: the `pw_loop_add_timer` and
/// `pw_loop_update_timer` of the headers are inline calls through it (the
/// library exports them only since 1.4).
#[repr(C)]
pub struct SpaLoopUtilsMethods {
    pub version: u32,
    pub add_io: *const c_void,
    pub update_io: *const c_void,
    pub add_idle: *const c_void,
    pub enable_idle: *const c_void,
    pub add_event: *const c_void,
    pub signal_event: *const c_void,
    pub add_timer: unsafe extern "C" fn(
        object: *mut c_void,
        func: TimerFn,
        data: *mut c_void,
    ) -> *mut SpaSource,
    pub update_timer: unsafe extern "C" fn(
        object: *mut c_void,
        source: *mut SpaSource,
        value: *mut libc_timespec,
        interval: *mut libc_timespec,
        absolute: bool,
    ) -> c_int,
    pub add_signal: *const c_void,
    pub destroy_source: unsafe extern "C" fn(object: *mut c_void, source: *mut SpaSource),
}

/// `struct timespec` on Linux: `time_t` and `long`, both the word size.
#[repr(C)]
#[allow(non_camel_case_types)]
pub struct libc_timespec {
    pub tv_sec: isize,
    pub tv_nsec: isize,
}

/// `struct spa_list`.
#[repr(C)]
pub struct SpaList {
    pub next: *mut SpaList,
    pub prev: *mut SpaList,
}

/// `struct spa_hook`: filled in by `pw_stream_add_listener`, and must stay
/// where it is until the stream is destroyed.
#[repr(C)]
pub struct SpaHook {
    pub link: SpaList,
    pub cb: SpaCallbacks,
    pub removed: *const c_void,
    pub priv_: *mut c_void,
}

impl SpaHook {
    pub fn zeroed() -> Self {
        Self {
            link: SpaList {
                next: std::ptr::null_mut(),
                prev: std::ptr::null_mut(),
            },
            cb: SpaCallbacks {
                funcs: std::ptr::null(),
                data: std::ptr::null_mut(),
            },
            removed: std::ptr::null(),
            priv_: std::ptr::null_mut(),
        }
    }
}

/// `enum pw_stream_state`.
pub const PW_STREAM_STATE_ERROR: c_int = -1;
pub const PW_STREAM_STATE_UNCONNECTED: c_int = 0;

/// `enum pw_direction` (`SPA_DIRECTION_INPUT`).
pub const PW_DIRECTION_INPUT: c_int = 0;
/// `enum pw_stream_flags`.
pub const PW_STREAM_FLAG_AUTOCONNECT: c_int = 1 << 0;
pub const PW_STREAM_FLAG_MAP_BUFFERS: c_int = 1 << 2;

/// `struct pw_stream_events`, version 0: `command` (version 1) and
/// `trigger_done` (version 2) are left out, and the library reads no
/// further than the version says.
#[repr(C)]
pub struct PwStreamEvents {
    pub version: u32,
    pub destroy: Option<unsafe extern "C" fn(data: *mut c_void)>,
    pub state_changed: Option<
        unsafe extern "C" fn(data: *mut c_void, old: c_int, state: c_int, error: *const c_char),
    >,
    pub control_info:
        Option<unsafe extern "C" fn(data: *mut c_void, id: u32, control: *const c_void)>,
    pub io_changed:
        Option<unsafe extern "C" fn(data: *mut c_void, id: u32, area: *mut c_void, size: u32)>,
    pub param_changed:
        Option<unsafe extern "C" fn(data: *mut c_void, id: u32, param: *const SpaPod)>,
    pub add_buffer: Option<unsafe extern "C" fn(data: *mut c_void, buffer: *mut PwBuffer)>,
    pub remove_buffer: Option<unsafe extern "C" fn(data: *mut c_void, buffer: *mut PwBuffer)>,
    pub process: Option<unsafe extern "C" fn(data: *mut c_void)>,
    pub drained: Option<unsafe extern "C" fn(data: *mut c_void)>,
}

/// The head of `struct pw_buffer`; later versions append fields, read
/// through a pointer the library owns.
#[repr(C)]
pub struct PwBuffer {
    pub buffer: *mut SpaBuffer,
    pub user_data: *mut c_void,
    pub size: u64,
}

/// `struct spa_buffer`.
#[repr(C)]
pub struct SpaBuffer {
    pub n_metas: u32,
    pub n_datas: u32,
    pub metas: *mut c_void,
    pub datas: *mut SpaData,
}

/// `struct spa_data`.
#[repr(C)]
pub struct SpaData {
    pub type_: u32,
    pub flags: u32,
    pub fd: i64,
    pub mapoffset: u32,
    pub maxsize: u32,
    pub data: *mut c_void,
    pub chunk: *mut SpaChunk,
}

/// `struct spa_chunk`.
#[repr(C)]
pub struct SpaChunk {
    pub offset: u32,
    pub size: u32,
    pub stride: i32,
    pub flags: i32,
}

/// Declares the functions, and `Symbols::resolve`, which looks every one up
/// when the library is loaded: a library missing one is refused whole.
macro_rules! symbols {
    ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        /// Every function used, resolved from one loaded library.
        pub struct Symbols {
            $(pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }

        impl Symbols {
            /// # Safety
            ///
            /// `library` is a libpipewire-0.3, whose functions have the
            /// types declared here, and it outlives the result.
            pub unsafe fn resolve(library: &Library) -> Result<Self, &'static str> {
                Ok(Self {
                    $($name: *unsafe {
                        library.get::<unsafe extern "C" fn($($arg),*) $(-> $ret)?>(
                            concat!(stringify!($name), "\0").as_bytes(),
                        )
                    }
                    .map_err(|_| stringify!($name))?,)*
                })
            }
        }
    };
}

symbols! {
    pw_init: fn(*mut c_int, *mut *mut *mut c_char);
    pw_get_library_version: fn() -> *const c_char;
    pw_properties_new_string: fn(*const c_char) -> *mut PwProperties;
    pw_main_loop_new: fn(*const c_void) -> *mut PwMainLoop;
    pw_main_loop_get_loop: fn(*mut PwMainLoop) -> *mut PwLoop;
    pw_main_loop_run: fn(*mut PwMainLoop) -> c_int;
    pw_main_loop_quit: fn(*mut PwMainLoop) -> c_int;
    pw_main_loop_destroy: fn(*mut PwMainLoop);
    pw_context_new: fn(*mut PwLoop, *mut PwProperties, usize) -> *mut PwContext;
    pw_context_destroy: fn(*mut PwContext);
    pw_context_connect_fd: fn(*mut PwContext, c_int, *mut PwProperties, usize) -> *mut PwCore;
    pw_core_disconnect: fn(*mut PwCore) -> c_int;
    pw_stream_new: fn(*mut PwCore, *const c_char, *mut PwProperties) -> *mut PwStream;
    pw_stream_add_listener: fn(*mut PwStream, *mut SpaHook, *const PwStreamEvents, *mut c_void);
    pw_stream_connect: fn(*mut PwStream, c_int, u32, c_int, *mut *const SpaPod, u32) -> c_int;
    pw_stream_dequeue_buffer: fn(*mut PwStream) -> *mut PwBuffer;
    pw_stream_queue_buffer: fn(*mut PwStream, *mut PwBuffer) -> c_int;
    pw_stream_destroy: fn(*mut PwStream);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    /// The layouts against the C headers' (x86_64 and aarch64: LP64).
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn layouts_match_the_c_abi() {
        assert_eq!(size_of::<SpaHook>(), 48);
        assert_eq!(size_of::<SpaInterface>(), 32);
        assert_eq!(offset_of!(SpaInterface, cb), 16);
        assert_eq!(offset_of!(PwLoop, utils), 24);
        assert_eq!(offset_of!(SpaLoopUtilsMethods, add_timer), 56);
        assert_eq!(offset_of!(SpaLoopUtilsMethods, update_timer), 64);
        assert_eq!(offset_of!(SpaLoopUtilsMethods, destroy_source), 80);
        assert_eq!(offset_of!(PwStreamEvents, param_changed), 40);
        assert_eq!(offset_of!(PwStreamEvents, process), 64);
        assert_eq!(size_of::<PwStreamEvents>(), 80);
        assert_eq!(size_of::<SpaBuffer>(), 24);
        assert_eq!(offset_of!(SpaBuffer, datas), 16);
        assert_eq!(size_of::<SpaData>(), 40);
        assert_eq!(offset_of!(SpaData, data), 24);
        assert_eq!(offset_of!(SpaData, chunk), 32);
        assert_eq!(size_of::<SpaChunk>(), 16);
        assert_eq!(size_of::<libc_timespec>(), 16);
    }
}
