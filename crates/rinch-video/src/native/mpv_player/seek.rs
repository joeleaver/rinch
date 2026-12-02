//! Seeking (#3133). A seek is in progress from `seek()` until mpv has shown
//! where it landed (PLAYBACK_RESTART) or refused it. Meanwhile the position
//! `VideoPlayer::seek` set stands: what mpv reports of the position until then
//! may be from before the seek. A paused player is polled until then, so that
//! the picture it landed on is rendered.

use std::cell::Cell;
use std::sync::PoisonError;

use super::MpvPlayer;
use crate::native::events;
use crate::player::PlaybackState;

/// The seeks of one player.
#[derive(Default)]
pub(super) struct Seeks {
    /// The number of the last seek asked for. They are counted from 1.
    last: Cell<u64>,
    /// The seek in progress, if any.
    pending: Cell<Option<u64>>,
}

impl MpvPlayer {
    /// Seek to `seconds` from the start.
    pub(super) fn start_seek(&self, seconds: f64) {
        let seek = self.seeks.last.get() + 1;
        self.seeks.last.set(seek);
        let asked = {
            let core = self.core.lock().unwrap_or_else(PoisonError::into_inner);
            events::seek(&core, seek, seconds)
        };
        if let Err(e) = asked {
            tracing::error!("mpv seek error: {e}");
            return;
        }
        self.seeks.pending.set(Some(seek));
        self.signals.seeking.set_if_changed(true);
        if self.finished.get() {
            // mpv stays open, paused, at the end of a file, and a seek leaves
            // it paused where it lands. Polled from here as any paused player.
            self.finished.set(false);
            self.signals.playing.set_if_changed(false);
            self.signals.state.set(PlaybackState::Paused);
        }
    }

    /// Whether a seek is in progress.
    pub(super) fn seeking(&self) -> bool {
        self.seeks.pending.get().is_some()
    }

    /// No seek is in progress any more: the file it was in has ended, failed
    /// or been replaced.
    pub(super) fn forget_seek(&self) {
        self.seeks.pending.set(None);
        self.signals.seeking.set_if_changed(false);
    }

    /// mpv is done with the seek numbered `seek`.
    pub(super) fn seek_done(&self, seek: u64) {
        if self.seeks.pending.get() != Some(seek) {
            return; // one asked for before the seek in progress
        }
        self.forget_seek();
        // Where it landed, which reports dropped during the seek may have
        // said; and a seek mpv refused at the end of a file leaves it there.
        let (position, ended) = {
            let core = self.core.lock().unwrap_or_else(PoisonError::into_inner);
            (
                core.get_double("time-pos"),
                core.get_str("eof-reached").as_deref() == Some("yes"),
            )
        };
        if let Some(position) = position {
            self.signals.position.set(position);
        }
        if ended {
            self.end();
        }
    }

    /// Whether mpv is paused somewhere other than at the end of the file,
    /// where it pauses itself before it reports the end. Asked of mpv: the
    /// events that say so are late.
    pub(super) fn paused_before_the_end(&self) -> bool {
        let core = self.core.lock().unwrap_or_else(PoisonError::into_inner);
        core.get_str("pause").as_deref() == Some("yes")
            && core.get_str("eof-reached").as_deref() != Some("yes")
    }
}
