//! A decoder process the player is done with: ending it, reaping it, and
//! saying why it ended.
//!
//! One that closed its socket is given its grace to exit, and the reason the
//! player shows may be how it ended (a signal, the memory limit). The main
//! thread never waits for that (#3620): the process is kept in
//! `IsolatedPlayer::exiting`, a thread kills it past its grace
//! ([`Process::end`]), and its exit wakes the player
//! ([`watch`](crate::native::isolated::watch)), whose poll reaps it and says
//! why: so a player nothing polls learns it too. Each poll also asks once
//! whether it has exited. Only [`create`](super::create), which waits for its
//! process anyway, waits for the exit.
//!
//! Until then the player shows what the process last reported, such as
//! `playing`: for at most the grace, and a frame.

use std::process::ExitStatus;

use super::IsolatedPlayer;
use super::read::{Decoder, End};
use crate::error::VideoError;
use crate::native::isolated::process::{Ending, Process, describe};
use crate::native::isolated::wire::Failure;
use crate::player::PlaybackState;

/// A decoder process that has its grace to exit, and what to say when it has.
pub(super) struct Exiting {
    ending: Ending,
    why: Why,
}

/// What is said of a process once it has exited.
pub(super) enum Why {
    /// Nothing: it, or the app, already said why it ended.
    Said,
    /// It closed its socket, before it was ready or after.
    Closed { ready: bool },
    /// Its `Init` could not be sent: the error.
    Unreachable(String),
}

impl Exiting {
    /// Kill it now, reaped on a thread of its own: nothing is said.
    pub fn kill(self) {
        self.ending.kill();
    }
}

impl IsolatedPlayer {
    /// The decoder process is done with. Its error, if one is known now;
    /// otherwise it is said once the process has exited, which `exiting`
    /// waits for.
    pub(super) fn end(&self, decoder: Decoder, end: End) -> Option<VideoError> {
        let Decoder {
            process,
            failed,
            ready,
            ..
        } = decoder;
        let (why, error) = match end {
            End::Closed(last) => {
                let failed = failed
                    || last
                        .as_ref()
                        .is_some_and(|s| matches!(s.state, PlaybackState::Error(_)));
                let source = self.source.get();
                if let Some(snapshot) = last {
                    self.apply(snapshot);
                }
                // What `apply` woke gave the player another source: this
                // process is no longer the player's to report.
                if self.source.get() != source {
                    process.kill();
                    return None;
                }
                let why = match failed {
                    true => Why::Said,
                    false => Why::Closed { ready },
                };
                (why, None)
            }
            End::Refused(failure) => (Why::Said, Some(refusal(failure))),
            End::Hung => {
                process.kill();
                return Some(VideoError::DecoderProcess(format!(
                    "it {} {} s, and was ended",
                    match ready {
                        true => "did not answer for",
                        false => "was not ready within",
                    },
                    self.isolation.timeout.as_secs_f64()
                )));
            }
            End::Protocol(what) => {
                process.kill();
                return Some(VideoError::DecoderProcess(format!(
                    "it sent {what}, and was ended"
                )));
            }
        };
        self.exit(process, why);
        error
    }

    /// Close `process`'s socket and give it its grace to exit; `why` is
    /// said once it has.
    pub(super) fn exit(&self, process: Process, why: Why) {
        let exiting = Exiting {
            ending: process.end(),
            why,
        };
        // Never over another: one is there only once the decoder is gone,
        // and a new decoder comes only after `stop`.
        let old = self.exiting.borrow_mut().replace(exiting);
        debug_assert!(old.is_none(), "a decoder process left unreaped");
        if let Some(old) = old {
            old.kill();
        }
    }

    /// Reap the process that is exiting, if it has exited, and say why it
    /// ended. Never waits.
    pub(super) fn reap(&self) {
        let mut slot = self.exiting.borrow_mut();
        let Some(status) = slot.as_mut().and_then(|e| e.ending.status()) else {
            return;
        };
        let Some(Exiting { why, .. }) = slot.take() else {
            return;
        };
        // Released first: an effect the error wakes may call back into the
        // player.
        drop(slot);
        if let Some(error) = self.exit_error(why, status) {
            self.fail(error);
        }
    }

    /// For [`create`](super::create): wait for the process that is exiting,
    /// if there is one. The error is `error`, or else what is said of it.
    pub(super) fn wait_exit(&self, error: Option<VideoError>) -> VideoError {
        let exiting = self.exiting.borrow_mut().take();
        let said = exiting.and_then(|Exiting { ending, why }| {
            let status = ending.wait();
            self.exit_error(why, status)
        });
        error
            .or(said)
            .unwrap_or_else(|| VideoError::DecoderProcess("it ended before it was ready".into()))
    }

    fn exit_error(&self, why: Why, status: Option<ExitStatus>) -> Option<VideoError> {
        let how = describe(status);
        let note = || {
            format!(
                "its memory limit is {} MiB, and a file that needs more ends it",
                self.isolation.memory_limit / (1024 * 1024)
            )
        };
        let message = match why {
            Why::Said => return None,
            Why::Closed { ready: true } => format!("it {how}; {}", note()),
            Why::Closed { ready: false } => format!("it {how} before it was ready; {}", note()),
            Why::Unreachable(e) => format!("cannot reach it ({e}); it {how}"),
        };
        Some(VideoError::DecoderProcess(message))
    }
}

/// The error of a child that could not start its player.
fn refusal(failure: Failure) -> VideoError {
    match failure {
        Failure::RequiredOption { name, message } => {
            match crate::native::untrusted::option_name(&name) {
                Some(name) => VideoError::RequiredOption { name, message },
                None => VideoError::DecoderProcess(message),
            }
        }
        Failure::Other(message) => VideoError::DecoderProcess(message),
    }
}
