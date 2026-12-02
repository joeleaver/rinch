//! A safe wrapper over one mpv core.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr::{self, NonNull};
use std::sync::Arc;

use super::ffi::{self, MpvEvent, MpvEventEndFile, MpvEventProperty, MpvEventStartFile, MpvHandle};
use super::loader::Libmpv;
use super::locale;
use crate::error::VideoError;
use crate::native::local_stream::LocalStream;

/// The value of an observed property.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Value {
    Flag(bool),
    Int(i64),
    Double(f64),
}

impl Value {
    /// Read the value of an `mpv_event_property`.
    ///
    /// # Safety
    ///
    /// `data` must be what mpv gives with `format`.
    unsafe fn read(format: c_int, data: *const c_void) -> Option<Self> {
        if data.is_null() {
            return None;
        }
        // SAFETY: mpv documents the type behind `data` for each format.
        unsafe {
            match format {
                ffi::MPV_FORMAT_FLAG => Some(Self::Flag(*data.cast::<c_int>() != 0)),
                ffi::MPV_FORMAT_INT64 => Some(Self::Int(*data.cast::<i64>())),
                ffi::MPV_FORMAT_DOUBLE => Some(Self::Double(*data.cast::<f64>())),
                _ => None,
            }
        }
    }
}

/// The events this crate acts on.
#[derive(Debug, PartialEq)]
pub(crate) enum Event {
    Property(String, Value),
    /// This playlist entry (`playlist/N/id`) is about to be opened.
    StartFile(i64),
    FileLoaded,
    /// Playback begins, or would if it were not paused: what is first shown has
    /// been decoded, or could not be. Also after a seek.
    PlaybackRestart,
    /// A command run by [`Handle::command_async`] has run.
    CommandReply {
        /// The number it was run with.
        reply: u64,
        /// Whether it succeeded.
        ok: bool,
    },
    EndFile,
    /// The file could not be played.
    Failed {
        /// mpv's reason.
        reason: String,
        /// The file's playlist entry.
        entry: i64,
    },
    Shutdown,
    /// Anything else.
    Other,
}

/// A core with no file and no options yet: what options are set on, before
/// [`initialize`](Uninitialized::initialize).
pub(crate) struct Uninitialized(Handle);

impl Uninitialized {
    /// Create a core.
    pub fn new(lib: &'static Libmpv) -> Result<Self, VideoError> {
        // SAFETY: mpv_create has no preconditions; it answers null when out of
        // memory or when LC_NUMERIC is not "C".
        let ctx = unsafe { (lib.symbols.mpv_create)() };
        let ctx = NonNull::new(ctx).ok_or_else(|| match locale::refused() {
            Some(error) => VideoError::Libmpv(error),
            None => VideoError::Mpv {
                action: "create a player",
                message: locale::OTHERWISE.into(),
            },
        })?;
        Ok(Self(Handle {
            lib,
            ctx,
            stream: None,
        }))
    }

    /// Set an option, answering mpv's error code (`0` or more is success).
    pub fn set_option(&self, name: &CStr, value: &CStr) -> c_int {
        // SAFETY: the handle is live and both strings are NUL-terminated.
        unsafe {
            (self.0.lib.symbols.mpv_set_option_string)(
                self.0.ctx.as_ptr(),
                name.as_ptr(),
                value.as_ptr(),
            )
        }
    }

    pub fn lib(&self) -> &'static Libmpv {
        self.0.lib
    }

    /// Finish creating the core. What is set from here on is a property.
    pub fn initialize(self) -> Result<Handle, VideoError> {
        // SAFETY: the handle is live and was not initialized before: this
        // consumes the only way to call it.
        let code = unsafe { (self.0.lib.symbols.mpv_initialize)(self.0.ctx.as_ptr()) };
        self.0.check("initialize mpv", code)?;
        Ok(self.0)
    }
}

/// An mpv core.
pub(crate) struct Handle {
    lib: &'static Libmpv,
    ctx: NonNull<MpvHandle>,
    /// Where an untrusted player's core reads its file from. The core holds a
    /// pointer to it, so it is dropped after the core (see `Drop`).
    stream: Option<Arc<LocalStream>>,
}

// SAFETY: the client API may be called from any thread, and from several at
// once. The one exception, `mpv_wait_event`, takes `&mut self`.
unsafe impl Send for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is live and nothing uses it after this. It is the
        // core's only client, so this returns once the core's threads are
        // joined; `stream`, which they may be reading, is dropped after.
        unsafe { (self.lib.symbols.mpv_destroy)(self.ctx.as_ptr()) };
    }
}

impl Handle {
    pub fn lib(&self) -> &'static Libmpv {
        self.lib
    }

    /// The raw handle, for the render context.
    pub fn as_ptr(&self) -> *mut MpvHandle {
        self.ctx.as_ptr()
    }

    fn check(&self, action: &'static str, code: c_int) -> Result<(), VideoError> {
        if code >= 0 {
            Ok(())
        } else {
            Err(VideoError::Mpv {
                action,
                message: self.lib.error_string(code),
            })
        }
    }

    /// Make the core read `LocalStream::PROTOCOL` URLs from `stream`.
    pub fn add_stream(&mut self, stream: Arc<LocalStream>) -> Result<(), VideoError> {
        assert!(self.stream.is_none(), "a core has one stream");
        let data = Arc::as_ptr(&stream).cast_mut().cast::<c_void>();
        // Kept first: were the call to fail halfway, the core could hold it.
        self.stream = Some(stream);
        // SAFETY: the handle is live, the protocol is NUL-terminated and
        // copied by mpv, and `data` is the `LocalStream` that `open` expects,
        // kept alive by `self.stream` until the core is gone.
        let code = unsafe {
            (self.lib.symbols.mpv_stream_cb_add_ro)(
                self.ctx.as_ptr(),
                LocalStream::PROTOCOL.as_ptr(),
                data,
                LocalStream::open,
            )
        };
        self.check("register the file reader", code)
    }

    /// Run a command. Its arguments are passed as they are: nothing in them is
    /// parsed, expanded or quoted.
    pub fn command(&self, args: &[&str]) -> Result<(), VideoError> {
        let args = c_strings(args)?;
        let mut argv = argv(&args);
        // SAFETY: the handle is live; `argv` is a null-terminated array of
        // strings that outlive the call.
        let code = unsafe { (self.lib.symbols.mpv_command)(self.ctx.as_ptr(), argv.as_mut_ptr()) };
        self.check("run a command", code)
    }

    /// Have a command run, as [`command`](Self::command) does, without waiting
    /// for it. Once it has run, [`Event::CommandReply`] with `reply` is among
    /// the events: after every event from before it ran. `reply` must not be
    /// 0, which the reply to any other request has.
    pub fn command_async(&self, reply: u64, args: &[&str]) -> Result<(), VideoError> {
        assert_ne!(reply, 0, "0 is the number of every other reply");
        let args = c_strings(args)?;
        let mut argv = argv(&args);
        // SAFETY: the handle is live; `argv` is a null-terminated array of
        // strings that outlive the call, which copies them.
        let code = unsafe {
            (self.lib.symbols.mpv_command_async)(self.ctx.as_ptr(), reply, argv.as_mut_ptr())
        };
        self.check("run a command", code)
    }

    /// # Safety
    ///
    /// `data` must point to a value of the type mpv documents for `format`.
    unsafe fn set_raw(
        &self,
        name: &str,
        format: c_int,
        data: *mut c_void,
    ) -> Result<(), VideoError> {
        let name = c_string(name)?;
        // SAFETY: the handle is live, the name is NUL-terminated, and the
        // caller vouches for `data`.
        let code = unsafe {
            (self.lib.symbols.mpv_set_property)(self.ctx.as_ptr(), name.as_ptr(), format, data)
        };
        self.check("set a property", code)
    }

    pub fn set_str(&self, name: &str, value: &str) -> Result<(), VideoError> {
        let value = c_string(value)?;
        let mut data = value.as_ptr();
        // SAFETY: MPV_FORMAT_STRING takes a `char **`.
        unsafe { self.set_raw(name, ffi::MPV_FORMAT_STRING, (&raw mut data).cast()) }
    }

    pub fn set_flag(&self, name: &str, value: bool) -> Result<(), VideoError> {
        let mut data = c_int::from(value);
        // SAFETY: MPV_FORMAT_FLAG takes an `int *`.
        unsafe { self.set_raw(name, ffi::MPV_FORMAT_FLAG, (&raw mut data).cast()) }
    }

    pub fn set_int(&self, name: &str, value: i64) -> Result<(), VideoError> {
        let mut data = value;
        // SAFETY: MPV_FORMAT_INT64 takes an `int64_t *`.
        unsafe { self.set_raw(name, ffi::MPV_FORMAT_INT64, (&raw mut data).cast()) }
    }

    pub fn get_int(&self, name: &str) -> Option<i64> {
        let name = c_string(name).ok()?;
        let mut data = 0i64;
        // SAFETY: the handle is live, and MPV_FORMAT_INT64 writes an `int64_t`.
        let code = unsafe {
            (self.lib.symbols.mpv_get_property)(
                self.ctx.as_ptr(),
                name.as_ptr(),
                ffi::MPV_FORMAT_INT64,
                (&raw mut data).cast(),
            )
        };
        (code >= 0).then_some(data)
    }

    pub fn get_double(&self, name: &str) -> Option<f64> {
        let name = c_string(name).ok()?;
        let mut data = 0f64;
        // SAFETY: the handle is live, and MPV_FORMAT_DOUBLE writes a `double`.
        let code = unsafe {
            (self.lib.symbols.mpv_get_property)(
                self.ctx.as_ptr(),
                name.as_ptr(),
                ffi::MPV_FORMAT_DOUBLE,
                (&raw mut data).cast(),
            )
        };
        (code >= 0).then_some(data)
    }

    pub fn get_str(&self, name: &str) -> Option<String> {
        let name = c_string(name).ok()?;
        let mut data: *mut c_char = ptr::null_mut();
        // SAFETY: the handle is live, and MPV_FORMAT_STRING writes a `char *`.
        let code = unsafe {
            (self.lib.symbols.mpv_get_property)(
                self.ctx.as_ptr(),
                name.as_ptr(),
                ffi::MPV_FORMAT_STRING,
                (&raw mut data).cast(),
            )
        };
        if code < 0 || data.is_null() {
            return None;
        }
        // SAFETY: on success mpv gives a NUL-terminated string that is ours,
        // freed with mpv_free after copying it.
        unsafe {
            let value = CStr::from_ptr(data).to_string_lossy().into_owned();
            (self.lib.symbols.mpv_free)(data.cast());
            Some(value)
        }
    }

    /// Ask for an event when `name` changes. `format` is an `MPV_FORMAT_*` of
    /// a [`Value`].
    pub fn observe(&self, name: &str, format: c_int) -> Result<(), VideoError> {
        let name = c_string(name)?;
        // SAFETY: the handle is live and the name is NUL-terminated.
        let code = unsafe {
            (self.lib.symbols.mpv_observe_property)(self.ctx.as_ptr(), 0, name.as_ptr(), format)
        };
        self.check("observe a property", code)
    }

    /// The next pending event, without waiting for one.
    pub fn next_event(&mut self) -> Option<Event> {
        // SAFETY: the handle is live, and `&mut self` makes this the only call
        // in progress. The event is valid until the next one: it is copied
        // out, and what it points to is read before returning.
        let event: MpvEvent = unsafe { *(self.lib.symbols.mpv_wait_event)(self.ctx.as_ptr(), 0.0) };
        Some(match event.event_id {
            ffi::MPV_EVENT_NONE => return None,
            ffi::MPV_EVENT_SHUTDOWN => Event::Shutdown,
            ffi::MPV_EVENT_START_FILE if !event.data.is_null() => {
                // SAFETY: a START_FILE event's data is an mpv_event_start_file.
                let start = unsafe { *event.data.cast::<MpvEventStartFile>() };
                Event::StartFile(start.playlist_entry_id)
            }
            ffi::MPV_EVENT_FILE_LOADED => Event::FileLoaded,
            ffi::MPV_EVENT_PLAYBACK_RESTART => Event::PlaybackRestart,
            ffi::MPV_EVENT_COMMAND_REPLY if event.reply_userdata != 0 => Event::CommandReply {
                reply: event.reply_userdata,
                ok: event.error >= 0,
            },
            ffi::MPV_EVENT_END_FILE if !event.data.is_null() => {
                // SAFETY: an END_FILE event's data is an mpv_event_end_file.
                let end = unsafe { *event.data.cast::<MpvEventEndFile>() };
                if end.error < 0 {
                    Event::Failed {
                        reason: self.lib.error_string(end.error),
                        entry: end.playlist_entry_id,
                    }
                } else if end.reason == ffi::MPV_END_FILE_REASON_STOP {
                    // Stopped, or replaced by another file: not the end of
                    // what is played now.
                    Event::Other
                } else {
                    Event::EndFile
                }
            }
            ffi::MPV_EVENT_PROPERTY_CHANGE if !event.data.is_null() => {
                // SAFETY: a PROPERTY_CHANGE event's data is an
                // mpv_event_property, whose name is NUL-terminated and whose
                // format says what its data is.
                unsafe {
                    let property = *event.data.cast::<MpvEventProperty>();
                    match Value::read(property.format, property.data) {
                        Some(value) => Event::Property(
                            CStr::from_ptr(property.name).to_string_lossy().into_owned(),
                            value,
                        ),
                        // Not available, as after the end of a file.
                        None => Event::Other,
                    }
                }
            }
            _ => Event::Other,
        })
    }
}

fn c_strings(args: &[&str]) -> Result<Vec<CString>, VideoError> {
    args.iter().map(|arg| c_string(arg)).collect()
}

/// A null-terminated array of `args`, valid while they are.
fn argv(args: &[CString]) -> Vec<*const c_char> {
    args.iter()
        .map(|arg| arg.as_ptr())
        .chain([ptr::null()])
        .collect()
}

fn c_string(s: &str) -> Result<CString, VideoError> {
    CString::new(s).map_err(|_| VideoError::Source("contains a NUL character".into()))
}
