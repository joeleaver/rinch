//! Remote tracks' outputs: the map of sinks, level metering, volume and
//! playing, frame callbacks, and a remote video track's decoder thread.

use super::*;

type RemoteMap = HashMap<(u64, u64), Arc<RemoteSink>>;

static REMOTES: Mutex<Option<RemoteMap>> = Mutex::new(None);

/// Adds a remote track's outputs. Of the peer's ended tracks the newest stay
/// (`ENDED_KEPT`).
pub(crate) fn insert_remote(peer: u64, key: u64, sink: Arc<RemoteSink>) {
    let mut r = REMOTES.lock().unwrap_or_else(|e| e.into_inner());
    let m = r.get_or_insert_with(HashMap::new);
    let ended = m
        .iter()
        .filter(|((p, _), s)| *p == peer && s.ended.load(Ordering::Acquire));
    let past = media::past_ended(ended.map(|((_, key), _)| *key).collect());
    let gone: Vec<_> = past.iter().filter_map(|k| m.remove(&(peer, *k))).collect();
    m.insert((peer, key), sink);
    drop(r);
    // The app's callbacks in them drop outside the lock.
    drop(gone);
}

/// `None` too for a peer that is shut.
pub(crate) fn remote(peer: u64, key: u64) -> Option<Arc<RemoteSink>> {
    if is_shut(peer) {
        return None;
    }
    let r = REMOTES.lock().unwrap_or_else(|e| e.into_inner());
    r.as_ref().and_then(|m| m.get(&(peer, key)).cloned())
}

/// The worker's part of a peer closing: its remote tracks' outputs go.
pub(crate) fn drop_remotes(peer: u64) {
    let gone: Vec<Arc<RemoteSink>> = {
        let mut r = REMOTES.lock().unwrap_or_else(|e| e.into_inner());
        let Some(m) = r.as_mut() else { return };
        let keys: Vec<(u64, u64)> = m.keys().filter(|(p, _)| *p == peer).copied().collect();
        keys.into_iter().filter_map(|k| m.remove(&k)).collect()
    };
    for s in &gone {
        s.ended.store(true, Ordering::Release);
    }
    mixer_remove_peer(peer);
    // The sinks (and the app's on_frame callback in them) drop here, off
    // the app's thread: a callback is Send.
    drop(gone);
}

/// Start (or stop) measuring a track's level for `media::level`.
pub(crate) fn meter_level(target: media::Target, on: bool) {
    let set = on.then_some(target);
    match target {
        media::Target::Local(key) => {
            if let Some(s) = local_source(key) {
                s.level.set(set);
            }
        }
        media::Target::Remote { peer, key } => {
            if let Some(s) = remote(peer, key) {
                s.level.set(set);
            }
        }
    }
}

pub(crate) fn set_remote_volume(p: u64, k: u64, v: f32) {
    if let Some(s) = remote(p, k) {
        s.volume.store(v.to_bits(), Ordering::Release);
    }
}

pub(crate) fn set_remote_playing(p: u64, k: u64, playing: bool) {
    if let Some(s) = remote(p, k) {
        s.playing.store(playing, Ordering::Release);
    }
}

/// The app's `on_track` has run for remote track (`p`, `k`): the mixer may
/// play it now, if it is playing.
pub(crate) fn remote_announced(p: u64, k: u64) {
    if let Some(s) = remote(p, k) {
        s.announced.store(true, Ordering::Release);
    }
}

pub(crate) fn on_remote_frame(p: u64, k: u64, cb: media::FrameCallback) {
    if let Some(s) = remote(p, k)
        && let Ok(mut c) = s.frame_cb.lock()
    {
        *c = Some(cb);
    }
}

/// The decoder thread for remote video track `key` of `peer`, whose sender
/// calls it `track_id`: access units of `codec` in, RGBA out to the sink. A
/// decoder that cannot be made is reported to the peer's `on_error` as
/// `RtcError::Media` naming the track (#3280); the track stays live, as a
/// browser's does, and shows no new frames until a codec change brings a
/// decoder that works. A frame that fails to decode is not reported: loss
/// does that, and asking for a keyframe through `pli` (at most once a second)
/// recovers it.
pub(crate) fn start_video_decoder(
    (peer, key): (u64, u64),
    track_id: String,
    codec: VideoCodec,
    sink: Arc<RemoteSink>,
    pli: tokio::sync::mpsc::UnboundedSender<()>,
) -> Option<std::sync::mpsc::SyncSender<bytes::Bytes>> {
    let (tx, rx) = std::sync::mpsc::sync_channel::<bytes::Bytes>(64);
    let started = std::thread::Builder::new()
        .name(format!("rinch-rtc-dec-{key}"))
        .spawn(move || {
            let mut dec = match crate::native_codec::new_decoder(codec) {
                Ok(d) => d,
                Err(e) => {
                    tracing::error!("rinch-rtc: no {codec:?} decoder: {e}");
                    let msg = format!(
                        "remote video track {track_id}: the {codec:?} decoder failed: {e}; it shows no video in {codec:?}"
                    );
                    crate::native::emit(
                        peer,
                        crate::registry::Event::Error(crate::RtcError::Media(msg)),
                    );
                    return;
                }
            };
            let mut rgba: Vec<u8> = Vec::new();
            let mut last_pli = Instant::now() - Duration::from_secs(2);
            while let Ok(au) = rx.recv() {
                if sink.ended.load(Ordering::Acquire) {
                    break;
                }
                match dec.decode(&au, &mut rgba) {
                    Ok(Some((w, h))) => sink.deliver(&rgba, w, h),
                    Ok(None) => {}
                    Err(_) => {
                        if last_pli.elapsed() > Duration::from_secs(1) {
                            last_pli = Instant::now();
                            let _ = pli.send(());
                        }
                    }
                }
            }
        });
    started.ok().map(|_| tx)
}
