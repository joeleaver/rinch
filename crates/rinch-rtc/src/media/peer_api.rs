//! The media methods on `Peer`, and the device lists.

use super::*;

impl Peer {
    /// Send `track`: a sendrecv transceiver of its kind. Renegotiate after
    /// (see [`on_negotiation_needed`](Self::on_negotiation_needed)) unless it
    /// was added before the first offer.
    pub fn add_track(&self, track: &LocalTrack) -> Result<Sender, RtcError> {
        if track.ended() {
            return Err(RtcError::InvalidState("the track has ended".into()));
        }
        let (sender, transceiver) = (next_id(), next_id());
        backend::add_track(self.id(), track.key(), sender, transceiver)?;
        with_peer(self.id(), |e| {
            e.media.sending.insert(sender, Rc::downgrade(&track.inner))
        });
        Ok(Sender {
            peer: self.id(),
            key: sender,
        })
    }

    /// A transceiver with nothing to send yet, e.g. `RecvOnly` to receive
    /// video without a camera.
    pub fn add_transceiver(
        &self,
        kind: MediaKind,
        direction: Direction,
    ) -> Result<Transceiver, RtcError> {
        let (sender, transceiver) = (next_id(), next_id());
        backend::add_transceiver(self.id(), kind, direction, sender, transceiver)?;
        Ok(Transceiver {
            peer: self.id(),
            key: transceiver,
            sender,
            kind,
        })
    }

    /// Every transceiver on the peer, in m-line order.
    pub fn transceivers(&self) -> Vec<Transceiver> {
        backend::transceivers(self.id())
            .into_iter()
            .map(|(key, sender, kind)| Transceiver {
                peer: self.id(),
                key,
                sender,
                kind,
            })
            .collect()
    }

    /// A remote track arrived.
    pub fn on_track(&self, cb: impl FnMut(RemoteTrack) + 'static) -> &Self {
        registry::install(self.id(), |e| Some(&mut e.media.on_track), Box::new(cb));
        self
    }

    /// Something changed that needs a new offer/answer (a track added, a
    /// direction changed). The browser's `negotiationneeded`.
    pub fn on_negotiation_needed(&self, mut cb: impl FnMut() + 'static) -> &Self {
        registry::install(
            self.id(),
            |e| Some(&mut e.media.on_negotiation_needed),
            Box::new(move |()| cb()),
        );
        self
    }
}

/// Cameras, for a picker (`enumerateDevices` on the web; rinch-av on desktop).
pub fn video_inputs() -> impl Future<Output = Vec<DeviceInfo>> {
    backend::devices(MediaKind::Video)
}

/// Microphones, for a picker.
pub fn audio_inputs() -> impl Future<Output = Vec<DeviceInfo>> {
    backend::devices(MediaKind::Audio)
}
