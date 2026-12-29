//! What only an untrusted player does: take one checked file, and refuse it
//! when it is over a limit or cannot be shown.

use std::cell::{Cell, RefCell};
use std::sync::{Arc, PoisonError};

use super::MpvPlayer;
use crate::error::VideoError;
use crate::native::local_stream::LocalStream;
use crate::player::{PlaybackState, Polling};

/// The state only an untrusted player has.
pub(super) struct UntrustedSource {
    pub(super) stream: Arc<LocalStream>,
    /// The source's playlist entry.
    pub(super) entry: Cell<Option<i64>>,
    /// Whether mpv has opened that entry. Until then what it says of sizes may
    /// be about the last one.
    pub(super) loaded: Cell<bool>,
    /// Whether that entry has a video track, other than a cover picture, of
    /// which no picture is known to have been decoded.
    pub(super) undecoded: Cell<bool>,
    /// Whether it is known if the source plays: there is none, or it has begun
    /// to, has ended, or was refused.
    pub(super) settled: Cell<bool>,
    /// Why the source was refused, until another is set.
    pub(super) rejected: RefCell<Option<String>>,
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
        // The last source's end is not this one's, so a refusal is reported.
        self.finished.set(false);
        untrusted.rejected.take();
        let url = untrusted.stream.offer(file);
        untrusted.entry.set(None);
        untrusted.loaded.set(false);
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
    pub(super) fn take_entry(&self, entry: Option<i64>) -> Result<(), VideoError> {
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

    /// Whether this is an untrusted player and mpv is paused, by itself (at
    /// the end of a file) or not. Asked of mpv: the events that say so are
    /// late.
    pub(super) fn is_paused_untrusted(&self) -> bool {
        self.untrusted.is_some() && {
            let core = self.core.lock().unwrap_or_else(PoisonError::into_inner);
            core.get_str("pause").as_deref() == Some("yes")
        }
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
        let stale = self.untrusted.as_ref().is_some_and(|u| !u.loaded.get());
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
        self.forget_seek();
        untrusted.settled.set(true);
        untrusted.rejected.replace(Some(reason));
        {
            let core = self.core.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = core.command(&["stop"]);
        }
        self.hold_rejection();
    }

    /// Whether the source was refused. If so, discard what mpv says of it and
    /// keep the error state, which `play()` overwrites.
    pub(super) fn hold_rejection(&self) -> bool {
        let Some(reason) = self
            .untrusted
            .as_ref()
            .and_then(|untrusted| untrusted.rejected.borrow().clone())
        else {
            return false;
        };
        while self.update_rx.try_recv().is_ok() {}
        self.signals.playing.set_if_changed(false);
        self.signals
            .state
            .set_if_changed(PlaybackState::Error(reason));
        true
    }

    /// When this player is to be polled, when no seek is in progress. An
    /// untrusted one, also while it is paused and it is not known yet whether
    /// its source is refused, or its end is still to be reported.
    pub(super) fn untrusted_polling(&self) -> Polling {
        let state = self.signals.state.try_get();
        // Playing, or about to say whether it is: mpv is not asked, which
        // would lock the core on every frame of a load (#3136). `Loading` is
        // never a paused player's: it is the state before FILE_LOADED, or a
        // stall for the cache, which mpv only makes of one that plays.
        let underway = matches!(state, Some(PlaybackState::Playing | PlaybackState::Loading));
        let Some(untrusted) = &self.untrusted else {
            // Not after a seek while paused. At the end of the file mpv
            // pauses itself, and the end is still to be reported.
            return if underway || !self.paused_before_the_end() {
                Polling::WhilePlaying
            } else {
                Polling::Done
            };
        };
        if untrusted.rejected.borrow().is_some() {
            return match state {
                Some(PlaybackState::Error(_)) => Polling::Done,
                _ => Polling::Needed,
            };
        }
        if !untrusted.settled.get() {
            Polling::Needed
        } else if self.finished.get() {
            Polling::Done
        } else if underway {
            Polling::WhilePlaying
        } else if self.paused_before_the_end() {
            Polling::Done
        } else if self.is_paused_untrusted() {
            // Paused at the end of the file, by mpv itself as a rule, and the
            // end, which it reports after the pause, has not been read yet:
            // not polled again, the player would stay `Paused` (#3949).
            Polling::Needed
        } else {
            Polling::WhilePlaying
        }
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
