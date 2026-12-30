//! Senders and transceivers.

use super::*;

/// Sends one transceiver's media (`RTCRtpSender`).
#[derive(Clone, Debug)]
pub struct Sender {
    pub(crate) peer: u64,
    pub(crate) key: u64,
}

impl Sender {
    /// Swap what is sent, without renegotiating (same kind), or `None` to
    /// send nothing. `RTCRtpSender.replaceTrack`.
    pub fn replace_track(
        &self,
        track: Option<&LocalTrack>,
    ) -> impl Future<Output = Result<(), RtcError>> + 'static {
        let (peer, key) = (self.peer, self.key);
        let weak = track.map(|t| Rc::downgrade(&t.inner));
        // The browser may leave the promise of a closed connection's sender open.
        let replaced = or_shut(
            next_id(),
            backend::replace_track(peer, key, track.map(LocalTrack::key)),
        );
        async move {
            replaced.await.unwrap_or(Err(RtcError::Closed))?;
            with_peer(peer, |e| match weak {
                Some(w) => e.media.sending.insert(key, w),
                None => e.media.sending.remove(&key),
            });
            Ok(())
        }
    }

    /// The track this sender carries: the one `add_track` or the last
    /// successful `replace_track` gave it, while that track is alive.
    pub fn track(&self) -> Option<LocalTrack> {
        with_peer(self.peer, |e| e.media.sending.get(&self.key)?.upgrade())
            .flatten()
            .map(|inner| LocalTrack { inner })
    }

    /// Cap the bitrate (`encodings[0].maxBitrate`), or `None` for no cap.
    pub fn set_max_bitrate(&self, bps: Option<u32>) {
        backend::set_max_bitrate(self.peer, self.key, bps);
    }
}

/// One m-line: a sender and a receiver (`RTCRtpTransceiver`).
#[derive(Clone, Debug)]
pub struct Transceiver {
    pub(super) peer: u64,
    pub(super) key: u64,
    pub(super) sender: u64,
    pub(super) kind: MediaKind,
}

impl Transceiver {
    pub fn kind(&self) -> MediaKind {
        self.kind
    }

    /// The negotiated `mid`, once there is one.
    pub fn mid(&self) -> Option<String> {
        backend::transceiver_mid(self.peer, self.key)
    }

    pub fn sender(&self) -> Sender {
        Sender {
            peer: self.peer,
            key: self.sender,
        }
    }

    /// The direction asked for.
    pub fn direction(&self) -> Direction {
        backend::transceiver_direction(self.peer, self.key)
    }

    /// Takes effect at the next negotiation (on_negotiation_needed fires).
    pub fn set_direction(&self, direction: Direction) {
        backend::set_transceiver_direction(self.peer, self.key, direction);
    }

    /// What was last negotiated.
    pub fn current_direction(&self) -> Option<Direction> {
        backend::transceiver_current_direction(self.peer, self.key)
    }

    /// Stop it for good (takes effect at the next negotiation).
    pub fn stop(&self) {
        backend::stop_transceiver(self.peer, self.key);
    }
}
