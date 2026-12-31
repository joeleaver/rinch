//! Remote tracks: what the other side sends.

use super::*;

/// A track the other side sends. Its callbacks and state are its peer's
/// thread's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteTrack {
    pub(crate) peer: u64,
    pub(crate) key: u64,
}

impl RemoteTrack {
    fn with<R>(&self, f: impl FnOnce(&mut RemoteEntry) -> R) -> Option<R> {
        with_peer(self.peer, |e| e.media.remotes.get_mut(&self.key).map(f)).flatten()
    }

    pub fn kind(&self) -> MediaKind {
        self.with(|r| r.kind).unwrap_or(MediaKind::Video)
    }

    /// The sender's track id. On desktop, one made up here when the sender names
    /// none, or names two of its tracks the same; a browser follows its own rules.
    pub fn id(&self) -> String {
        self.with(|r| r.id.clone()).unwrap_or_default()
    }

    /// The stream ids the sender grouped it in (one person's audio and
    /// video share one).
    pub fn stream_ids(&self) -> Vec<String> {
        self.with(|r| r.stream_ids.clone()).unwrap_or_default()
    }

    pub fn transceiver(&self) -> Option<Transceiver> {
        let t = self.with(|r| r.transceiver)?;
        Some(Transceiver {
            peer: self.peer,
            key: t,
            sender: backend::transceiver_sender(self.peer, t).unwrap_or(0),
            kind: self.kind(),
        })
    }

    pub fn muted(&self) -> bool {
        self.with(|r| r.muted).unwrap_or(true)
    }

    pub fn ended(&self) -> bool {
        self.with(|r| r.ended).unwrap_or(true)
    }

    fn install(
        &self,
        pick: fn(&mut RemoteEntry) -> &mut Option<Slot<()>>,
        mut cb: impl FnMut() + 'static,
    ) {
        let key = self.key;
        registry::install(
            self.peer,
            move |e| e.media.remotes.get_mut(&key).map(pick),
            Box::new(move |()| cb()),
        );
    }

    pub fn on_mute(&self, cb: impl FnMut() + 'static) -> &Self {
        self.install(|r| &mut r.on_mute, cb);
        self
    }

    pub fn on_unmute(&self, cb: impl FnMut() + 'static) -> &Self {
        self.install(|r| &mut r.on_unmute, cb);
        self
    }

    pub fn on_ended(&self, cb: impl FnMut() + 'static) -> &Self {
        self.install(|r| &mut r.on_ended, cb);
        self
    }

    /// Audio: the playback volume, 0.0 (silent) to 1.0.
    pub fn set_volume(&self, volume: f32) {
        backend::set_remote_volume(self.peer, self.key, volume.clamp(0.0, 1.0));
    }

    /// Audio: `cb` gets the track's level about 20 times a second
    /// ([`LEVEL_INTERVAL_MS`]), measured after decode and before
    /// [`set_volume`](Self::set_volume) and pause, with voice activity
    /// ([`set_vad`](Self::set_vad)). Kept until the component that
    /// registered it unmounts or the track ends; measuring runs only while
    /// a callback is kept.
    pub fn on_level(&self, cb: impl FnMut(AudioLevel) + 'static) -> &Self {
        level::listen(self.level_target(), Box::new(cb));
        self
    }

    /// Audio: the voice-activity detector for [`on_level`](Self::on_level)
    /// (default [`VadOptions::default`]).
    pub fn set_vad(&self, vad: VadOptions) -> &Self {
        level::set_vad(self.level_target(), vad);
        self
    }

    fn level_target(&self) -> level::Target {
        level::Target::Remote {
            peer: self.peer,
            key: self.key,
        }
    }

    /// Audio: play or pause it. Remote audio plays as soon as it arrives,
    /// but not before [`Peer::on_track`](crate::Peer::on_track) has
    /// returned for it, so pausing it there pauses it before anything is
    /// heard.
    pub fn set_playing(&self, playing: bool) {
        backend::set_remote_playing(self.peer, self.key, playing);
    }

    /// Video: each decoded frame as RGBA8. For analysis, recording or
    /// tests; showing a track is [`MediaView`], which does not go through
    /// this. On the web it reads the frames back from a hidden `<video>`
    /// (costly); on desktop it runs on a decoder thread.
    pub fn on_frame(&self, cb: impl FnMut(&[u8], u32, u32) + Send + 'static) -> &Self {
        backend::on_remote_frame(self.peer, self.key, Box::new(cb));
        self
    }
}
