//! The thread that reads mpv's events and passes them to the main thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use super::libmpv::ffi::{MPV_FORMAT_DOUBLE, MPV_FORMAT_FLAG, MPV_FORMAT_INT64};
use super::libmpv::handle::{Event, Handle, Value};
use crate::error::VideoError;

/// What the main thread is told.
#[derive(Debug)]
pub(super) enum MpvUpdate {
    Position(f64),
    Duration(f64),
    Paused(bool),
    Volume(f32),
    Muted(bool),
    EofReached(bool),
    CacheDuration(f64),
    PausedForCache(bool),
    /// A file was opened. `video` is the size its video track declares, if it
    /// has one: the container's word, before anything is decoded.
    FileLoaded {
        /// Its playlist entry.
        entry: i64,
        video: Option<(i64, i64)>,
        /// Whether that track is a cover picture, of a file of sound.
        cover: bool,
    },
    /// The first of a file has been decoded, or could not be.
    PlaybackRestart {
        /// Its playlist entry.
        entry: i64,
    },
    /// The [`seek`] numbered `seek` is over: it has been shown where it
    /// landed, or it failed. Nothing about the position from before it is
    /// reported after this.
    SeekDone {
        seek: u64,
    },
    EndFile,
    /// The file could not be played.
    Error {
        reason: String,
        /// The playlist entry of the file.
        entry: i64,
    },
    VideoWidth(i64),
    VideoHeight(i64),
}

/// The properties observed.
const OBSERVED: &[(&str, std::ffi::c_int)] = &[
    ("time-pos", MPV_FORMAT_DOUBLE),
    ("duration", MPV_FORMAT_DOUBLE),
    ("pause", MPV_FORMAT_FLAG),
    ("volume", MPV_FORMAT_DOUBLE),
    ("mute", MPV_FORMAT_FLAG),
    // Video dimensions, for sizing the render target.
    ("dwidth", MPV_FORMAT_INT64),
    ("dheight", MPV_FORMAT_INT64),
    // The end of a file: with keep-open=yes there is no EndFile event.
    ("eof-reached", MPV_FORMAT_FLAG),
    // Buffering, for network streams.
    ("demuxer-cache-duration", MPV_FORMAT_DOUBLE),
    ("paused-for-cache", MPV_FORMAT_FLAG),
];

/// Ask mpv for the events `run` reads.
pub(super) fn observe(core: &Handle) -> Result<(), VideoError> {
    OBSERVED
        .iter()
        .try_for_each(|&(name, format)| core.observe(name, format))
}

fn property(name: &str, value: Value) -> Option<MpvUpdate> {
    use MpvUpdate::*;
    Some(match (name, value) {
        ("time-pos", Value::Double(v)) => Position(v),
        ("duration", Value::Double(v)) => Duration(v),
        ("pause", Value::Flag(v)) => Paused(v),
        ("volume", Value::Double(v)) => Volume((v as f32) / 100.0),
        ("mute", Value::Flag(v)) => Muted(v),
        ("dwidth", Value::Int(v)) => VideoWidth(v),
        ("dheight", Value::Int(v)) => VideoHeight(v),
        ("eof-reached", Value::Flag(v)) => EofReached(v),
        ("demuxer-cache-duration", Value::Double(v)) => CacheDuration(v),
        ("paused-for-cache", Value::Flag(v)) => PausedForCache(v),
        _ => return None,
    })
}

/// Seek to `seconds` from the start, as the seek numbered `seek`, which is not
/// 0. [`MpvUpdate::SeekDone`] says when it is over.
pub(super) fn seek(core: &Handle, seek: u64, seconds: f64) -> Result<(), VideoError> {
    core.command_async(seek, &["seek", &seconds.to_string(), "absolute"])
}

/// Read events until `running` is cleared, the core shuts down, or the player
/// is gone. Returning drops `tx`, which tells the player that nothing more
/// will be reported.
pub(super) fn run(core: Arc<Mutex<Handle>>, running: Arc<AtomicBool>, tx: mpsc::Sender<MpvUpdate>) {
    // The playlist entry being played. mpv counts them from 1.
    let mut started = 0;
    // The last seek mpv has taken in, if it has not restarted since. Its
    // reply follows every event from before it, and mpv restarts playback
    // once a seek has shown where it landed: a PLAYBACK_RESTART after the
    // reply is about that seek, or a later one, never an earlier one.
    let mut seeking = None;
    while running.load(Ordering::Acquire) {
        // Lock mpv briefly, with a non-blocking event poll.
        //
        // CRITICAL: next_event does not wait, to minimize lock hold time. With
        // a blocking wait, this thread would hold the mpv mutex for as long,
        // preventing the main thread from calling play(), pause(), seek(), or
        // render — causing UI freezes/deadlocks.
        //
        // Pending events are drained in a tight loop, releasing the lock
        // between them, then the thread sleeps.
        loop {
            let Ok(mut core) = core.lock() else {
                return; // Mutex poisoned
            };
            let Some(event) = core.next_event() else {
                break;
            };
            match event {
                Event::Property(name, value) => {
                    if let Some(update) = property(&name, value) {
                        let _ = tx.send(update);
                    }
                }
                Event::StartFile(entry) => started = entry,
                Event::FileLoaded => {
                    // Sync-query dimensions while we hold the lock
                    if let Some(w) = core.get_int("width").filter(|&w| w > 0) {
                        let _ = tx.send(MpvUpdate::VideoWidth(w));
                    }
                    if let Some(h) = core.get_int("height").filter(|&h| h > 0) {
                        let _ = tx.send(MpvUpdate::VideoHeight(h));
                    }
                    let declared = |name| core.get_int(name);
                    let picture = core.get_str("current-tracks/video/albumart");
                    let _ = tx.send(MpvUpdate::FileLoaded {
                        entry: started,
                        video: declared("current-tracks/video/demux-w")
                            .zip(declared("current-tracks/video/demux-h")),
                        cover: picture.as_deref() == Some("yes"),
                    });
                }
                Event::PlaybackRestart => {
                    let _ = tx.send(MpvUpdate::PlaybackRestart { entry: started });
                    if let Some(seek) = seeking.take() {
                        let _ = tx.send(MpvUpdate::SeekDone { seek });
                    }
                }
                Event::CommandReply { reply, ok: true } => seeking = Some(reply),
                // Refused: there will be no restart for it.
                Event::CommandReply { reply, ok: false } => {
                    let _ = tx.send(MpvUpdate::SeekDone { seek: reply });
                }
                Event::EndFile => {
                    let _ = tx.send(MpvUpdate::EndFile);
                }
                Event::Failed { reason, entry } => {
                    let _ = tx.send(MpvUpdate::Error { reason, entry });
                }
                Event::Shutdown => return,
                Event::Other => {}
            }
        }

        // Sleep after draining all events — keeps CPU usage low while ensuring
        // the main thread can always acquire the mpv lock promptly.
        std::thread::sleep(Duration::from_millis(8));
    }
}
