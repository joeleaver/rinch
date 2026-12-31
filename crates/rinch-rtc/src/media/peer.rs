//! What a peer holds for media, and the backend's events.

use super::*;

/// What a peer holds for media (inside its registry entry).
#[derive(Default)]
pub(crate) struct PeerMedia {
    pub(crate) remotes: HashMap<u64, RemoteEntry>,
    /// What each of our senders carries (`Sender::track`). Weak: a sender
    /// does not keep a track alive.
    pub(crate) sending: HashMap<u64, Weak<LocalInner>>,
    pub(crate) on_track: Option<Slot<RemoteTrack>>,
    pub(crate) on_negotiation_needed: Option<Slot<()>>,
}

/// How many ended remote tracks a peer keeps, the newest. An older one answers
/// as it does once its peer is closed.
pub(crate) const ENDED_KEPT: usize = 64;

/// Those of a peer's ended tracks that go. A track's key is greater than those
/// before it.
pub(crate) fn past_ended(mut ended: Vec<u64>) -> Vec<u64> {
    ended.sort_unstable();
    ended.truncate(ended.len().saturating_sub(ENDED_KEPT));
    ended
}

pub(crate) struct RemoteEntry {
    pub(super) kind: MediaKind,
    pub(super) id: String,
    pub(super) stream_ids: Vec<String>,
    pub(super) transceiver: u64,
    pub(super) muted: bool,
    pub(super) ended: bool,
    pub(crate) on_mute: Option<Slot<()>>,
    pub(crate) on_unmute: Option<Slot<()>>,
    pub(crate) on_ended: Option<Slot<()>>,
}

/// What a backend reports about media on a peer. (Only the web backend
/// reports anything until the native one lands.)
#[derive(Debug)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) enum MediaEvent {
    /// A remote track arrived on transceiver `transceiver`.
    Track {
        key: u64,
        kind: MediaKind,
        id: String,
        stream_ids: Vec<String>,
        transceiver: u64,
        /// Whether the track starts muted (a browser's remote track does,
        /// until media arrives).
        muted: bool,
    },
    Muted {
        key: u64,
        muted: bool,
    },
    Ended {
        key: u64,
    },
    NegotiationNeeded,
}

pub(crate) fn dispatch(id: u64, event: MediaEvent) {
    match event {
        MediaEvent::Track {
            key,
            kind,
            id: track_id,
            stream_ids,
            transceiver,
            muted,
        } => {
            let added = with_peer(id, |e| {
                let remotes = &mut e.media.remotes;
                let ended = remotes.iter().filter(|(_, r)| r.ended);
                let past = past_ended(ended.map(|(key, _)| *key).collect());
                let past: Vec<_> = past.iter().filter_map(|key| remotes.remove(key)).collect();
                remotes.insert(
                    key,
                    RemoteEntry {
                        kind,
                        id: track_id,
                        stream_ids,
                        transceiver,
                        muted,
                        ended: false,
                        on_mute: None,
                        on_unmute: None,
                        on_ended: None,
                    },
                );
                // The app's callbacks in them drop outside the registry.
                past
            });
            if added.is_some() {
                let t = RemoteTrack { peer: id, key };
                registry::invoke(id, t, |e| Some(&mut e.media.on_track));
                // Only now may its audio be heard: a `set_playing(false)`
                // in on_track then pauses it before the first sample.
                backend::remote_announced(id, key);
            }
        }
        MediaEvent::Muted { key, muted } => {
            let changed = with_peer(id, |e| {
                e.media
                    .remotes
                    .get_mut(&key)
                    .is_some_and(|r| !r.ended && std::mem::replace(&mut r.muted, muted) != muted)
            });
            if changed == Some(true) {
                if muted {
                    registry::invoke(id, (), move |e| {
                        e.media.remotes.get_mut(&key).map(|r| &mut r.on_mute)
                    });
                } else {
                    registry::invoke(id, (), move |e| {
                        e.media.remotes.get_mut(&key).map(|r| &mut r.on_unmute)
                    });
                }
            }
        }
        MediaEvent::Ended { key } => remote_ended(id, key),
        MediaEvent::NegotiationNeeded => {
            registry::invoke(id, (), |e| Some(&mut e.media.on_negotiation_needed))
        }
    }
}

/// Whether remote track `key` of peer `id` is known and has not ended.
pub(crate) fn remote_live(id: u64, key: u64) -> bool {
    with_peer(id, |e| e.media.remotes.get(&key).is_some_and(|r| !r.ended)).unwrap_or(false)
}

fn remote_ended(id: u64, key: u64) {
    level::forget(level::Target::Remote { peer: id, key });
    let fire = with_peer(id, |e| {
        e.media
            .remotes
            .get_mut(&key)
            .is_some_and(|r| !std::mem::replace(&mut r.ended, true))
    });
    if fire == Some(true) {
        registry::invoke(id, (), move |e| {
            e.media.remotes.get_mut(&key).map(|r| &mut r.on_ended)
        });
    }
}

/// The peer is closing: every remote track ends.
pub(crate) fn peer_closed(id: u64) {
    let keys: Vec<u64> =
        with_peer(id, |e| e.media.remotes.keys().copied().collect()).unwrap_or_default();
    for key in keys {
        remote_ended(id, key);
    }
}

/// Dead-owner sweep for the peer's media slots (see registry::sweep_dead).
pub(crate) fn sweep_dead(media: &mut PeerMedia, dead: &mut Vec<Box<dyn std::any::Any>>) {
    registry::take_dead(&mut media.on_track, dead);
    registry::take_dead(&mut media.on_negotiation_needed, dead);
    for r in media.remotes.values_mut() {
        registry::take_dead(&mut r.on_mute, dead);
        registry::take_dead(&mut r.on_unmute, dead);
        registry::take_dead(&mut r.on_ended, dead);
    }
}
