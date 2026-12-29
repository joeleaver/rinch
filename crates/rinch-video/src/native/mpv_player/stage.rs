//! How far the player's source is, which decides what a poll does and whether
//! there is to be another.
//!
//! [`Stage::Ended`] and [`Stage::Failed`] are outcomes: nothing more comes of
//! the source by itself, so a player that shows its outcome is not polled. The
//! others lead to one of them, or to a pause somewhere in the file, which mpv
//! is asked about. While an outcome is still to be read the player is polled.

use std::sync::PoisonError;
use std::sync::atomic::Ordering;
use std::sync::mpsc::TryRecvError;

use super::MpvPlayer;
use crate::native::events::MpvUpdate;
use crate::player::{PlaybackState, Polling};

/// See the module.
#[derive(Debug, Default)]
pub(super) enum Stage {
    /// No source, or mpv has not opened it yet. Until then what mpv says of
    /// sizes and of the end may be about the last one.
    #[default]
    Waiting,
    /// mpv has it open, before its end as far as was read.
    Open,
    /// Its end was read. mpv keeps it open, paused on the last picture.
    Ended,
    /// It could not be played, or was refused, and why.
    Failed(String),
}

impl MpvPlayer {
    pub(super) fn set_stage(&self, stage: Stage) {
        self.stage.replace(stage);
    }

    pub(super) fn is_waiting(&self) -> bool {
        matches!(*self.stage.borrow(), Stage::Waiting)
    }

    pub(super) fn has_ended(&self) -> bool {
        matches!(*self.stage.borrow(), Stage::Ended)
    }

    pub(super) fn has_failed(&self) -> bool {
        matches!(*self.stage.borrow(), Stage::Failed(_))
    }

    /// Take the source's failure as its outcome.
    pub(super) fn fail(&self, reason: String) {
        self.forget_seek();
        self.set_stage(Stage::Failed(reason));
        self.show_outcome();
    }

    /// The end of the file was reached.
    pub(super) fn end(&self) {
        self.forget_seek();
        if let Some(untrusted) = &self.untrusted {
            untrusted.settled.set(true);
        }
        // Before the signals: an effect they wake may play it again.
        self.set_stage(Stage::Ended);
        self.show_outcome();
        self.refuse_undecoded();
    }

    /// Whether the source has its outcome. If so, show it, whatever `play()`
    /// or a late report made of the state.
    pub(super) fn show_outcome(&self) -> bool {
        if !self.has_ended() && !self.has_failed() {
            return false;
        }
        self.signals.playing.set_if_changed(false);
        let state = match &*self.stage.borrow() {
            // What that woke gave the player something else to do.
            Stage::Waiting | Stage::Open => return true,
            Stage::Ended => PlaybackState::Ended,
            Stage::Failed(reason) => PlaybackState::Error(reason.clone()),
        };
        self.signals.state.set_if_changed(state);
        true
    }

    /// Discard what is still reported of a source that failed. False once mpv
    /// opens another by itself: the next of a trusted player's playlist.
    pub(super) fn discard_reports(&self) -> bool {
        loop {
            match self.update_rx.try_recv() {
                Ok(update @ MpvUpdate::FileLoaded { .. }) if self.untrusted.is_none() => {
                    self.apply(update);
                    return false;
                }
                Ok(_) => {}
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => {
                    self.running.store(false, Ordering::Release);
                    return true;
                }
            }
        }
    }

    /// The event thread is gone: the player was cleaned up, the core shut
    /// down, or its lock was poisoned. Nothing will report the end of a seek,
    /// or the source's outcome, any more: nor that of a source set later, which
    /// fails here too.
    pub(super) fn reports_are_over(&self) {
        self.forget_seek();
        self.running.store(false, Ordering::Release);
        if self.cleaned_up.get() {
            return;
        }
        if self.is_at_unread_end() {
            self.end();
        } else {
            tracing::error!("rinch-video: mpv has stopped");
            match &self.untrusted {
                Some(_) => self.reject("mpv has stopped".into()),
                None => self.fail("mpv has stopped".into()),
            }
        }
    }

    /// Whether mpv is at the end of the source, which was not read yet. Asked
    /// of mpv: the event that says so is late.
    pub(super) fn is_at_unread_end(&self) -> bool {
        matches!(*self.stage.borrow(), Stage::Open) && self.says_yes("eof-reached")
    }

    /// Whether mpv says yes to `property` now.
    pub(super) fn says_yes(&self, property: &str) -> bool {
        self.says(property, "yes")
    }

    /// Whether mpv says that `property` is `value` now.
    fn says(&self, property: &str, value: &str) -> bool {
        let core = self.core.lock().unwrap_or_else(PoisonError::into_inner);
        core.get_str(property).as_deref() == Some(value)
    }

    /// When this player is to be polled.
    pub(super) fn stage_polling(&self) -> Polling {
        let state = self.signals.state.try_get();
        match &*self.stage.borrow() {
            Stage::Ended if state == Some(PlaybackState::Ended) => return Polling::Done,
            Stage::Failed(_) if matches!(state, Some(PlaybackState::Error(_))) => {
                // A trusted player's playlist may have more in it, unless mpv is
                // idle. (One that has shut down still says it is not.)
                let goes_on = self.untrusted.is_none()
                    && self.running.load(Ordering::Acquire)
                    && self.says("idle-active", "no");
                return match goes_on {
                    true => Polling::WhilePlaying,
                    false => Polling::Done,
                };
            }
            // `play()` says it plays: the next poll shows the outcome again.
            Stage::Ended | Stage::Failed(_) => return Polling::Needed,
            Stage::Waiting | Stage::Open => {}
        }
        if self.seeking() {
            // Until the picture the seek lands on is rendered, paused or not.
            return Polling::Needed;
        }
        if self.untrusted.as_ref().is_some_and(|u| !u.settled.get()) {
            // Until it is known whether the source is refused, paused or not.
            return Polling::Needed;
        }
        if matches!(state, Some(PlaybackState::Playing | PlaybackState::Loading)) {
            // Playing, or about to say whether it is: mpv is not asked, which
            // would lock the core on every frame of a load (#3136). `Loading`
            // is never a paused player's: it is the state before FILE_LOADED,
            // or a stall for the cache, which mpv only makes of one that plays.
            return Polling::WhilePlaying;
        }
        // Asked of mpv: the events that say so are late.
        if !self.says_yes("pause") {
            Polling::WhilePlaying
        } else if self.is_at_unread_end() {
            // mpv pauses itself at the end, and reports the end after the
            // pause: not polled again, the player would stay `Paused` (#3949).
            Polling::Needed
        } else {
            Polling::Done
        }
    }
}
