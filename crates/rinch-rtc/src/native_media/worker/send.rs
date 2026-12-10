//! A peer's senders on the worker: each sender's track, the forwarder
//! that packetizes a source's encoded frames and passes keyframe
//! requests back, and relabelling a sender to the negotiated codec.

use super::*;

/// A sender's track. It carries packets the forwarder packetizes
/// itself, for whichever codec negotiation picks; `video` labels a
/// video track (`video_label`). Audio is Opus.
pub(super) fn track_for(
    kind: MediaKind,
    track_id: &str,
    stream_id: &str,
    ssrc: u32,
    video: &RTCRtpCodec,
) -> Arc<TrackLocalStaticRTP> {
    let codec = match kind {
        MediaKind::Video => video.clone(),
        MediaKind::Audio => opus(),
    };
    Arc::new(TrackLocalStaticRTP::new(MediaStreamTrack::new(
        stream_id.to_owned(),
        track_id.to_owned(),
        track_id.to_owned(),
        codec_kind(kind),
        vec![RTCRtpEncodingParameters {
            rtp_coding_parameters: RTCRtpCodingParameters {
                ssrc: Some(ssrc),
                ..Default::default()
            },
            codec,
            ..Default::default()
        }],
    )))
}

pub(super) fn rand_ssrc() -> u32 {
    // Unique enough per process: a counter mixed with the clock.
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(crate::next_id());
    (h.finish() as u32) | 1
}

/// Packetize a source's encoded frames for the codec the sender
/// negotiated and write them to its track, until either goes away;
/// pass the far side's keyframe requests to the source.
pub(super) async fn forward(
    rtp: Arc<dyn RtpSender>,
    track: Arc<TrackLocalStaticRTP>,
    source: Arc<LocalSource>,
    mut rx: tokio::sync::mpsc::Receiver<Encoded>,
    shared: Arc<SendShared>,
) {
    // (mime, payload type, clock rate, packetizer) once negotiation has
    // chosen a codec; looked at again every 2 s (a renegotiation). It
    // is looked for on a timer too, not only when a frame comes: a
    // video source encodes nothing until a sender says which codec.
    let mut current: Option<(String, u8, u32, Box<dyn Packetizer>)> = None;
    let mut checked = Instant::now() - Duration::from_secs(10);
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    loop {
        let frame = tokio::select! {
            f = rx.recv() => match f {
                Some(f) => Some(f),
                None => break,
            },
            _ = tick.tick() => None,
            ev = poll_rtcp(&track) => {
                if let Some(TrackLocalEvent::OnRtcpPacket(_)) = ev {
                    source.far_keyframe_request();
                }
                None
            }
        };
        if current.is_none() || checked.elapsed() > Duration::from_secs(2) {
            checked = Instant::now();
            match rtp.get_parameters().await {
                Ok(p) => {
                    if let Some(c) = p.rtp_parameters.codecs.first()
                        && current.as_ref().is_none_or(|(m, pt, ..)| {
                            *m != c.rtp_codec.mime_type || *pt != c.payload_type
                        })
                        && let Ok(payloader) = c.rtp_codec.payloader()
                    {
                        let pk = new_packetizer(
                            Instant::now(),
                            MTU,
                            c.payload_type,
                            shared.ssrc,
                            payloader,
                            shared.sequencer.clone(),
                            c.rtp_codec.clock_rate,
                        );
                        if let Some(v) = VideoCodec::from_mime(&c.rtp_codec.mime_type) {
                            shared.codec.store(codec_id(v), Ordering::Release);
                        }
                        current = Some((
                            c.rtp_codec.mime_type.clone(),
                            c.payload_type,
                            c.rtp_codec.clock_rate,
                            Box::new(pk),
                        ));
                        source.request_keyframe();
                    }
                }
                // rtc has no sender while the transceiver's direction does
                // not send (`set_direction(RecvOnly)` before an offer,
                // #3276): wait for it to send again. Ending here stopped
                // the track for good. A sender that is gone (closed,
                // replaced, stopped) has this task ended by the worker.
                Err(_) => continue,
            }
        }
        let Some(f) = frame else { continue };
        let Some((mime, _, clock, pk)) = current.as_mut() else {
            continue;
        };
        if f.codec.is_some() && f.codec != VideoCodec::from_mime(mime) {
            continue;
        }
        // `duration` is the time since the previous frame: the
        // timestamp advances by it before this frame, not after
        // (`packetize`'s `samples` is added after the packets it makes,
        // which put every frame's timestamp one gap late).
        let samples = (f.duration.as_secs_f64() * f64::from(*clock)) as u32;
        pk.skip_samples(samples);
        let Ok(packets) = pk.packetize(Instant::now(), &f.data, 0) else {
            continue;
        };
        let mut at = tokio::time::Instant::now();
        for p in packets {
            if f.pace_bps > 0 {
                // Each packet waits its share of the pacing rate.
                let bits = (p.payload.len() + 40) as f64 * 8.0;
                tokio::time::sleep_until(at).await;
                at = at.max(tokio::time::Instant::now())
                    + Duration::from_secs_f64(bits / f64::from(f.pace_bps));
            }
            // Not bound yet: the frame is dropped.
            if track.write_rtp_with_extensions(p, &[]).await.is_err() {
                break;
            }
        }
    }
}

/// The track's next RTCP event; before the track is bound (no events
/// yet) wait a little and say nothing.
async fn poll_rtcp(track: &TrackLocalStaticRTP) -> Option<TrackLocalEvent> {
    match track.poll().await {
        Some(e) => Some(e),
        None => {
            tokio::time::sleep(Duration::from_millis(200)).await;
            None
        }
    }
}

impl PeerWorker {
    /// After a remote offer is applied: report through `on_error` a
    /// video m-line the answer will reject for want of a codec
    /// (`unanswerable_video`).
    pub(crate) fn check_remote_offer(&self, sdp: &str) {
        if let Some(msg) = unanswerable_video(sdp) {
            emit(self.peer, Event::Error(RtcError::Media(msg)));
        }
    }

    /// Label a sender's track `codec` for rtc, keeping its id, stream
    /// and SSRC (#1954). rtc's `replace_track` swaps only rtc's copy of
    /// the track: webrtc-rs leaves the track it bound in place, so the
    /// forwarder writes to it as before. Done before negotiation
    /// completes, the sender is then bound with the new label.
    async fn relabel(st: &mut SenderState, stream_id: &str, codec: RTCRtpCodec) {
        let Some(track) = &st.track else { return };
        let id = track.track().await.track_id().to_owned();
        let t = track_for(st.kind, &id, stream_id, st.shared.ssrc, &codec);
        match st.rtp.replace_track(t as Arc<dyn TrackLocal>).await {
            Ok(()) => st.label = codec.mime_type,
            Err(e) => tracing::warn!("rinch-rtc: relabelling a video sender: {e}"),
        }
    }

    /// After a remote offer is applied, before our answer: a video
    /// sender whose label the offer left out (its track was added
    /// before the offer came) is labelled with the codec the answer
    /// will use, the first one the offer and we share. rtc binds the
    /// sender when our answer is set, with that label (#1954).
    pub(crate) async fn relabel_for_offer(&mut self) {
        for st in self.senders.values_mut() {
            if st.settled || st.track.is_none() || st.kind != MediaKind::Video {
                continue;
            }
            let Ok(p) = st.rtp.get_parameters().await else {
                continue;
            };
            let codecs = &p.rtp_parameters.codecs;
            if let Some(first) = codecs.first()
                && !label_among(&st.label, codecs)
            {
                let codec = first.rtp_codec.clone();
                Self::relabel(st, &self.stream_id, codec).await;
            }
        }
    }

    /// Before a remote answer is applied (rtc binds our senders while
    /// applying it): a video sender whose label the answer's m-section
    /// leaves out is labelled with the answer's first codec we have
    /// (#1954). Our offer listed every codec, so an answer without our
    /// first one is an ordinary answer from a peer that lacks it.
    pub(crate) async fn relabel_for_answer(&mut self, pc: &Arc<dyn PeerConnection>, sdp: &str) {
        let ours = video_codecs();
        for t in pc.get_transceivers().await {
            let Some(&(_, key)) = self.tx_keys.get(&t.id()) else {
                continue;
            };
            let Some(st) = self.senders.get_mut(&key) else {
                continue;
            };
            if st.settled || st.track.is_none() || st.kind != MediaKind::Video {
                continue;
            }
            let Ok(Some(mid)) = t.mid().await else {
                continue;
            };
            let names = sdp_section_codecs(sdp, &mid);
            let named = |mime: &str, n: &str| {
                mime.rsplit('/')
                    .next()
                    .is_some_and(|m| m.eq_ignore_ascii_case(n))
            };
            if names.is_empty() || names.iter().any(|n| named(&st.label, n)) {
                continue;
            }
            if let Some((codec, _)) = names
                .iter()
                .find_map(|n| ours.iter().find(|(c, _)| named(&c.mime_type, n)))
            {
                Self::relabel(st, &self.stream_id, codec.clone()).await;
            }
        }
    }

    /// After a negotiation completes: each video sender negotiated for
    /// the first time is now bound to the interceptors, or never will
    /// be (rtc binds a sender once). Warn once for one whose label is
    /// still not among the negotiated codecs: it sends, but nothing it
    /// sends is retransmitted and it sends no sender reports.
    pub(crate) async fn check_labels(&mut self, pc: &Arc<dyn PeerConnection>) {
        for t in pc.get_transceivers().await {
            let Some(&(_, key)) = self.tx_keys.get(&t.id()) else {
                continue;
            };
            let Some(st) = self.senders.get_mut(&key) else {
                continue;
            };
            if st.settled || st.track.is_none() || st.kind != MediaKind::Video {
                continue;
            }
            if !matches!(t.mid().await, Ok(Some(_))) {
                continue;
            }
            let Ok(p) = st.rtp.get_parameters().await else {
                continue;
            };
            let codecs = &p.rtp_parameters.codecs;
            if codecs.is_empty() {
                continue;
            }
            st.settled = true;
            if !label_among(&st.label, codecs) {
                let negotiated: Vec<&str> = codecs
                    .iter()
                    .map(|c| c.rtp_codec.mime_type.as_str())
                    .collect();
                tracing::warn!(
                    "rinch-rtc: a video sender labelled {:?} was negotiated {negotiated:?}: \
                     it sends, but without retransmission or sender reports",
                    st.label
                );
            }
        }
    }
}
