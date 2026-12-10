//! A peer's media on the web: attaching to its `RTCPeerConnection`,
//! remote tracks arriving, and the track, transceiver and sender calls.

use super::*;

fn kind_of(tx: &RtcRtpTransceiver) -> MediaKind {
    if tx.receiver().track().kind() == "audio" {
        MediaKind::Audio
    } else {
        MediaKind::Video
    }
}

/// The keys of `tx` on peer `p`, registering it when it is new (one the far
/// side's offer created).
fn tx_keys(p: &mut MediaPeer, tx: &RtcRtpTransceiver) -> (u64, u64) {
    if let Some(t) = p.txs.iter().find(|t| Object::is(&t.tx, tx)) {
        return (t.key, t.sender);
    }
    let (key, sender) = (crate::next_id(), crate::next_id());
    p.senders.insert(sender, tx.sender());
    p.txs.push(Tx {
        key,
        sender,
        tx: tx.clone(),
    });
    (key, sender)
}

pub(super) fn with_peer<R>(id: u64, f: impl FnOnce(&mut MediaPeer) -> R) -> Option<R> {
    PEERS.with(|p| p.borrow_mut().get_mut(&id).map(f))
}

fn to_js_direction(d: Direction) -> RtcRtpTransceiverDirection {
    match d {
        Direction::SendRecv => RtcRtpTransceiverDirection::Sendrecv,
        Direction::SendOnly => RtcRtpTransceiverDirection::Sendonly,
        Direction::RecvOnly => RtcRtpTransceiverDirection::Recvonly,
        Direction::Inactive => RtcRtpTransceiverDirection::Inactive,
    }
}

fn from_js_direction(d: RtcRtpTransceiverDirection) -> Option<Direction> {
    match d {
        RtcRtpTransceiverDirection::Sendrecv => Some(Direction::SendRecv),
        RtcRtpTransceiverDirection::Sendonly => Some(Direction::SendOnly),
        RtcRtpTransceiverDirection::Recvonly => Some(Direction::RecvOnly),
        RtcRtpTransceiverDirection::Inactive => Some(Direction::Inactive),
        // "stopped"
        _ => None,
    }
}

/// Called by `wasm.rs` when peer `id` is created: hook `ontrack` and
/// `negotiationneeded`.
pub(crate) fn attach(id: u64, pc: &RtcPeerConnection) {
    let on_track = Closure::<dyn FnMut(JsValue)>::new(move |e: JsValue| {
        if let Ok(e) = e.dyn_into::<RtcTrackEvent>() {
            remote_track(id, e);
        }
    });
    pc.set_ontrack(Some(on_track.as_ref().unchecked_ref()));
    let on_negotiation = Closure::<dyn FnMut(JsValue)>::new(move |_e: JsValue| {
        registry::dispatch(id, Event::Media(MediaEvent::NegotiationNeeded));
    });
    pc.set_onnegotiationneeded(Some(on_negotiation.as_ref().unchecked_ref()));
    let stream = MediaStream::new().unwrap_or_else(|_| Object::new().unchecked_into());
    PEERS.with(|p| {
        p.borrow_mut().insert(
            id,
            MediaPeer {
                pc: pc.clone(),
                stream,
                txs: Vec::new(),
                senders: HashMap::new(),
                remotes: HashMap::new(),
                _closures: vec![on_track, on_negotiation],
            },
        )
    });
}

/// Called by `wasm.rs` as peer `id` closes: detach everything, remove the
/// remote audio elements.
pub(crate) fn detach(id: u64) {
    // `try_with`: see `wasm::close` (a peer dropped at thread-local teardown).
    let peer = PEERS
        .try_with(|p| p.borrow_mut().remove(&id))
        .ok()
        .flatten();
    let Some(peer) = peer else { return };
    peer.pc.set_ontrack(None);
    peer.pc.set_onnegotiationneeded(None);
    for r in peer.remotes.values() {
        r.detach();
    }
    // Dropped after the current call, which may be one of its closures.
    wasm_bindgen_futures::spawn_local(async move { drop(peer) });
}

fn remote_track(id: u64, e: RtcTrackEvent) {
    let track = e.track();
    let streams = e.streams();
    let stream_ids: Vec<String> = streams
        .iter()
        .filter_map(|s| s.dyn_into::<MediaStream>().ok())
        .map(|s| s.id())
        .collect();
    let kind = if track.kind() == "audio" {
        MediaKind::Audio
    } else {
        MediaKind::Video
    };
    // The same browser track again: a transceiver that went inactive and
    // came back fires `track` once more. It is one remote track, already
    // handed over (its unmute reports the return), with one `<audio>`.
    let known = with_peer(id, |p| {
        p.remotes.values().any(|r| Object::is(&r.track, &track))
    });
    if known != Some(false) {
        return;
    }
    let key = crate::next_id();
    let Some(tx_key) = with_peer(id, |p| tx_keys(p, &e.transceiver()).0) else {
        return;
    };
    // A stream with only this track, for the elements that play it.
    let own: Array = [JsValue::from(Clone::clone(&track))].into_iter().collect();
    let Ok(stream) = MediaStream::new_with_tracks(&own) else {
        return;
    };

    let mk = |ev: fn(u64) -> MediaEvent| {
        Closure::<dyn FnMut(JsValue)>::new(move |_e: JsValue| {
            registry::dispatch(id, Event::Media(ev(key)));
        })
    };
    let on_mute = mk(|key| MediaEvent::Muted { key, muted: true });
    let on_unmute = mk(|key| MediaEvent::Muted { key, muted: false });
    let on_ended = Closure::<dyn FnMut(JsValue)>::new(move |_e: JsValue| {
        let gone = with_peer(id, |p| {
            p.remotes
                .get_mut(&key)
                .map(|r| (r.audio.take(), r.frames.take()))
        });
        if let Some(Some((audio, frames))) = gone {
            if let Some(a) = audio {
                a.set_src_object(None);
                a.remove();
            }
            if let Some(f) = frames {
                f.stop();
            }
        }
        registry::dispatch(id, Event::Media(MediaEvent::Ended { key }));
    });
    track.set_onmute(Some(on_mute.as_ref().unchecked_ref()));
    track.set_onunmute(Some(on_unmute.as_ref().unchecked_ref()));
    track.set_onended(Some(on_ended.as_ref().unchecked_ref()));

    let audio = (kind == MediaKind::Audio)
        .then(|| play_audio(id, &stream))
        .flatten();
    let muted = track.muted();
    let track_id = track.id();
    with_peer(id, |p| {
        p.remotes.insert(
            key,
            RemoteWeb {
                track,
                stream,
                audio,
                frames: None,
                _closures: vec![on_mute, on_unmute, on_ended],
            },
        )
    });
    registry::dispatch(
        id,
        Event::Media(MediaEvent::Track {
            key,
            kind,
            id: track_id,
            stream_ids,
            transceiver: tx_key,
            muted,
        }),
    );
}

/// A hidden `<audio autoplay>` in the body, playing `stream`. A refused
/// `play()` (the autoplay policy) is reported through `Peer::on_error`.
fn play_audio(id: u64, stream: &MediaStream) -> Option<HtmlAudioElement> {
    let doc = document()?;
    let audio: HtmlAudioElement = doc.create_element("audio").ok()?.unchecked_into();
    audio.set_autoplay(true);
    let _ = audio.set_attribute("data-rinch-rtc-audio", "");
    let _ = audio.set_attribute("style", "display: none");
    audio.set_src_object(Some(stream));
    devices::sink_new(&audio);
    doc.body()?.append_child(&audio).ok()?;
    start_playing(id, &audio);
    Some(audio)
}

pub(super) fn start_playing(id: u64, audio: &HtmlAudioElement) {
    if let Ok(p) = audio.play() {
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(e) = JsFuture::from(p).await {
                registry::dispatch(
                    id,
                    Event::Error(RtcError::Media(format!(
                        "remote audio did not play (autoplay policy?): {}; \
                         call RemoteTrack::set_playing(true) from a click",
                        js_err(&e)
                    ))),
                );
            }
        });
    }
}

pub(crate) fn add_track(p: u64, l: u64, s: u64, t: u64) -> Result<(), RtcError> {
    let track =
        local_track(l).ok_or_else(|| RtcError::InvalidState("the track is not open".into()))?;
    with_peer(p, |peer| {
        let sender = call(&peer.pc, "addTrack", &[&track, &peer.stream])
            .map_err(|e| RtcError::InvalidState(js_err(&e)))?;
        let sender: RtcRtpSender = sender.unchecked_into();
        peer.senders.insert(s, sender.clone());
        let tx = peer
            .pc
            .get_transceivers()
            .iter()
            .filter_map(|t| t.dyn_into::<RtcRtpTransceiver>().ok())
            .find(|t| Object::is(&t.sender(), &sender));
        if let Some(tx) = tx
            && !peer.txs.iter().any(|x| Object::is(&x.tx, &tx))
        {
            peer.txs.push(Tx {
                key: t,
                sender: s,
                tx,
            });
        }
        Ok(())
    })
    .unwrap_or(Err(RtcError::Closed))
}

pub(crate) fn add_transceiver(
    p: u64,
    k: MediaKind,
    d: Direction,
    s: u64,
    t: u64,
) -> Result<(), RtcError> {
    with_peer(p, |peer| {
        let init = RtcRtpTransceiverInit::new();
        init.set_direction(to_js_direction(d));
        let streams: Array = [JsValue::from(Clone::clone(&peer.stream))]
            .into_iter()
            .collect();
        init.set_streams(&streams);
        let kind = JsValue::from_str(match k {
            MediaKind::Audio => "audio",
            MediaKind::Video => "video",
        });
        let tx = call(&peer.pc, "addTransceiver", &[&kind, &init])
            .map_err(|e| RtcError::InvalidState(js_err(&e)))?;
        let tx: RtcRtpTransceiver = tx.unchecked_into();
        peer.senders.insert(s, tx.sender());
        peer.txs.push(Tx {
            key: t,
            sender: s,
            tx,
        });
        Ok(())
    })
    .unwrap_or(Err(RtcError::Closed))
}

pub(crate) fn transceivers(p: u64) -> Vec<(u64, u64, MediaKind)> {
    with_peer(p, |peer| {
        let all: Vec<RtcRtpTransceiver> = peer
            .pc
            .get_transceivers()
            .iter()
            .filter_map(|t| t.dyn_into().ok())
            .collect();
        all.iter()
            .map(|tx| {
                let (key, sender) = tx_keys(peer, tx);
                (key, sender, kind_of(tx))
            })
            .collect()
    })
    .unwrap_or_default()
}

fn with_tx<R>(p: u64, t: u64, f: impl FnOnce(&RtcRtpTransceiver) -> R) -> Option<R> {
    with_peer(p, |peer| {
        peer.txs.iter().find(|x| x.key == t).map(|x| f(&x.tx))
    })
    .flatten()
}

pub(super) fn sender(p: u64, s: u64) -> Option<RtcRtpSender> {
    with_peer(p, |peer| peer.senders.get(&s).cloned()).flatten()
}

pub(crate) fn replace_track(
    p: u64,
    s: u64,
    l: Option<u64>,
) -> impl Future<Output = Result<(), RtcError>> + 'static {
    let started = (|| {
        let sender = sender(p, s).ok_or(RtcError::Closed)?;
        let track = match l {
            Some(l) => Some(
                local_track(l)
                    .ok_or_else(|| RtcError::InvalidState("the track is not open".into()))?,
            ),
            None => None,
        };
        Ok(sender.replace_track(track.as_ref()))
    })();
    async move {
        let promise = started?;
        JsFuture::from(promise)
            .await
            .map(|_| ())
            .map_err(|e| RtcError::InvalidState(js_err(&e)))
    }
}

pub(crate) fn set_max_bitrate(p: u64, s: u64, bps: Option<u32>) {
    let Some(sender) = sender(p, s) else { return };
    let params: JsValue = sender.get_parameters().into();
    let encodings = Reflect::get(&params, &"encodings".into())
        .ok()
        .and_then(|e| e.dyn_into::<Array>().ok());
    let Some(encodings) = encodings.filter(|e| e.length() > 0) else {
        // Before negotiation an engine may list no encodings, and adding
        // one is refused; the cap applies from the next call.
        tracing::debug!("rinch-rtc: set_max_bitrate before the sender has encodings; ignored");
        return;
    };
    for enc in encodings.iter() {
        match bps {
            Some(b) => {
                let _ = Reflect::set(&enc, &"maxBitrate".into(), &b.into());
            }
            None => {
                let _ =
                    Reflect::delete_property(enc.unchecked_ref::<Object>(), &"maxBitrate".into());
            }
        }
    }
    match call(&sender, "setParameters", &[&params]) {
        Ok(promise) => wasm_bindgen_futures::spawn_local(async move {
            if let Ok(p) = promise.dyn_into::<js_sys::Promise>()
                && let Err(e) = JsFuture::from(p).await
            {
                tracing::warn!("rinch-rtc: setParameters refused: {}", js_err(&e));
            }
        }),
        Err(e) => tracing::warn!("rinch-rtc: setParameters refused: {}", js_err(&e)),
    }
}

pub(crate) fn transceiver_mid(p: u64, t: u64) -> Option<String> {
    with_tx(p, t, |tx| tx.mid()).flatten()
}

pub(crate) fn transceiver_direction(p: u64, t: u64) -> Direction {
    with_tx(p, t, |tx| from_js_direction(tx.direction()))
        .flatten()
        .unwrap_or(Direction::Inactive)
}

pub(crate) fn set_transceiver_direction(p: u64, t: u64, d: Direction) {
    with_tx(p, t, |tx| {
        if !tx.stopped() {
            tx.set_direction(to_js_direction(d))
        }
    });
}

pub(crate) fn transceiver_current_direction(p: u64, t: u64) -> Option<Direction> {
    with_tx(p, t, |tx| {
        tx.current_direction().and_then(from_js_direction)
    })
    .flatten()
}

pub(crate) fn stop_transceiver(p: u64, t: u64) {
    with_tx(p, t, |tx| {
        let _ = call(tx, "stop", &[]);
    });
}

pub(crate) fn transceiver_sender(p: u64, t: u64) -> Option<u64> {
    with_peer(p, |peer| {
        peer.txs.iter().find(|x| x.key == t).map(|x| x.sender)
    })
    .flatten()
}
