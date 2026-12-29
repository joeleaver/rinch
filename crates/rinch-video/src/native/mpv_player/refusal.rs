//! What only an untrusted player does: take one checked file, and refuse it
//! when it is over a limit or cannot be shown.

use std::cell::Cell;
use std::sync::{Arc, PoisonError};

use super::{MpvPlayer, Stage};
use crate::error::VideoError;
use crate::native::local_stream::LocalStream;

/// The state only an untrusted player has.
pub(super) struct UntrustedSource {
    pub(super) stream: Arc<LocalStream>,
    /// The source's playlist entry.
    pub(super) entry: Cell<Option<i64>>,
    /// Whether that entry has a video track, other than a cover picture, of
    /// which no picture is known to have been decoded.
    pub(super) undecoded: Cell<bool>,
    /// Whether it is known if the source plays: there is none, or it has begun
    /// to, has ended, or was refused.
    pub(super) settled: Cell<bool>,
}

impl MpvPlayer {
    /// Offer `file` to the core and play it. An error unless this player is
    /// untrusted.
    pub(in crate::native) fn load_untrusted(&self, file: std::fs::File) -> Result<(), VideoError> {
        let Some(untrusted) = &self.untrusted else {
            return Err(VideoError::Source("not an untrusted player".into()));
        };
        // Whatever is known of the last file is not true of this one.
        self.forget_video();
        self.forget_seek();
        // The last source's outcome is not this one's.
        self.set_stage(Stage::Waiting);
        let url = untrusted.stream.offer(file);
        untrusted.entry.set(None);
        untrusted.undecoded.set(false);
        untrusted.settled.set(false);
        let entry = {
            let core = self.core.lock().unwrap_or_else(PoisonError::into_inner);
            core.command(&["loadfile", &url])?;
            core.get_int("playlist/0/id")
        };
        self.take_entry(entry)
    }

    /// The source is the playlist entry `entry`, as mpv said once it took the
    /// file. Without it, no event could be told to be about this file rather
    /// than the last: none would be taken, and it would neither play nor be
    /// refused. So it is an error (#3123).
    pub(in crate::native) fn take_entry(&self, entry: Option<i64>) -> Result<(), VideoError> {
        let Some(untrusted) = &self.untrusted else {
            return Err(VideoError::Source("not an untrusted player".into()));
        };
        let entry = entry.ok_or(VideoError::Mpv {
            action: "play the file",
            message: "it did not say which playlist entry the file is".into(),
        })?;
        untrusted.entry.set(Some(entry));
        Ok(())
    }

    fn forget_video(&self) {
        *self.render_buffer.borrow_mut() = Vec::new();
        self.video_size.set((0, 0));
    }

    /// What mpv says now of a size, zero where it does not know.
    fn sizes(&self, width: &str, height: &str) -> (i64, i64) {
        let core = self.core.lock().unwrap_or_else(PoisonError::into_inner);
        (
            core.get_int(width).unwrap_or(0),
            core.get_int(height).unwrap_or(0),
        )
    }

    /// A frame or a file of a size over the limits was seen. The report may be
    /// out of date (about the last file, or half of a size change), so the file
    /// is refused once it is known to be the one open, and by what mpv says
    /// now. `width` and `height` are the properties it
    /// came from.
    ///
    /// Either way nothing is rendered at the size reported.
    pub(super) fn refuse_size(&self, width: &str, height: &str) {
        let (w, h) = self.sizes(width, height);
        let stale = self.untrusted.is_some() && self.is_waiting();
        if stale || w <= 0 || h <= 0 || self.limits.check(w, h).is_some() {
            self.video_size.set((0, 0));
            return;
        }
        tracing::error!("rinch-video: a {w}x{h} video is over the size limit");
        self.reject(format!("the video is too large ({w}x{h})"));
    }

    /// Stop playing the source and stay in an error state until another is
    /// set. Only for an untrusted player; a trusted one carries on.
    pub(super) fn reject(&self, reason: String) {
        let Some(untrusted) = &self.untrusted else {
            return;
        };
        untrusted.stream.withdraw();
        self.forget_video();
        untrusted.settled.set(true);
        {
            let core = self.core.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = core.command(&["stop"]);
        }
        self.fail(reason);
    }

    /// `entry` begins to play, or would if it were not paused: whether it can
    /// is known now.
    pub(super) fn settle(&self, entry: i64) {
        let Some(untrusted) = &self.untrusted else {
            return;
        };
        if untrusted.entry.get() != Some(entry) {
            return;
        }
        untrusted.settled.set(true);
        // A paused player renders nothing, so it is not seen there.
        let (w, h) = self.sizes("dwidth", "dheight");
        if w > 0 && h > 0 && self.limits.check(w, h).is_none() {
            self.refuse_size("dwidth", "dheight");
        } else {
            self.refuse_undecoded();
        }
    }

    /// Refuse the source if it has a video of which the decoder has refused
    /// every picture. mpv treats that as a video that has ended.
    pub(super) fn refuse_undecoded(&self) {
        let Some(untrusted) = self.untrusted.as_ref().filter(|u| u.undecoded.get()) else {
            return;
        };
        // Not `width` or `dwidth`: before the first picture they can be what
        // the file declares. Of the picture itself, nothing is declared.
        let decoded = {
            let core = self.core.lock().unwrap_or_else(PoisonError::into_inner);
            core.get_str("video-params/pixelformat").is_some()
        };
        if decoded {
            untrusted.undecoded.set(false);
            return;
        }
        tracing::error!("rinch-video: no picture of the video could be decoded");
        self.reject("no picture of the video could be decoded".into());
    }
}
