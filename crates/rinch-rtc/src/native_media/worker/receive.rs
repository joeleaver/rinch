//! Reading a remote track on the worker: video depacketized and gated
//! for its decoder thread (`Assembler`, `KeyGate`), audio through the
//! jitter buffer into the mixer (`read_remote`).

use super::*;

/// Video depacketizing, for the codec the stream turned out to carry.
enum Assembler {
    H264(SampleBuilder<H264Packet>),
    #[cfg(feature = "media-vp8")]
    Vp8(SampleBuilder<Vp8Packet>),
}

impl Assembler {
    fn new(codec: VideoCodec) -> Self {
        // A frame missing a packet is given up after 500 ms instead of
        // blocking every later one (the builder has no limit otherwise);
        // 512 packets is a frame of about 600 KB.
        let delay = Duration::from_millis(500);
        match codec {
            VideoCodec::H264 => Self::H264(
                SampleBuilder::new(512, H264Packet::default(), 90_000).with_max_time_delay(delay),
            ),
            #[cfg(feature = "media-vp8")]
            VideoCodec::Vp8 => Self::Vp8(
                SampleBuilder::new(512, Vp8Packet::default(), 90_000).with_max_time_delay(delay),
            ),
        }
    }

    fn push(&mut self, p: rtc::rtp::Packet) {
        match self {
            Self::H264(b) => b.push(Instant::now(), p),
            #[cfg(feature = "media-vp8")]
            Self::Vp8(b) => b.push(Instant::now(), p),
        }
    }

    /// The next whole frame, and whether packets were lost before it.
    fn pop(&mut self) -> Option<(bytes::Bytes, bool)> {
        let s = match self {
            Self::H264(b) => b.pop(Instant::now()),
            #[cfg(feature = "media-vp8")]
            Self::Vp8(b) => b.pop(Instant::now()),
        }?;
        Some((s.data, s.prev_dropped_packets > 0))
    }
}

/// Which received video frames go to the decoder, and when to ask for
/// a keyframe. A gap in the sequence numbers is a lost packet, which
/// the far side retransmits on our NACK (the interceptors send it):
/// the assembler holds the frame meanwhile, so nothing corrupt is
/// decoded. A gap not repaired within `REPAIR` is given up on at once
/// (a PLI, and frames held back until the keyframe) rather than when
/// the assembler drops the frame 500 ms later. Frames also wait for a
/// keyframe at the start, after a codec change, and after the
/// assembler reports a frame lost.
pub(crate) struct KeyGate {
    pub(crate) awaiting: bool,
    last_seq: Option<u16>,
    /// Sequence numbers in a gap not yet filled, and when the oldest
    /// such gap opened.
    missing: Vec<u16>,
    gap_at: Option<Instant>,
}

/// How long a gap may wait for a retransmission: a few round trips.
pub(crate) const REPAIR: Duration = Duration::from_millis(200);

impl Default for KeyGate {
    fn default() -> Self {
        Self {
            awaiting: true,
            last_seq: None,
            missing: Vec::new(),
            gap_at: None,
        }
    }
}

impl KeyGate {
    /// A packet arrived (before the assembler): note a gap, or the
    /// filling of one.
    pub(crate) fn packet(&mut self, seq: u16, now: Instant) {
        match self.last_seq {
            Some(last) => {
                let d = seq.wrapping_sub(last);
                if d < 0x8000 {
                    // Newer (by up to half the space).
                    if d > 256 {
                        // A jump no retransmission will fill.
                        self.give_up();
                    } else if d > 1 {
                        self.missing.extend((1..d).map(|k| last.wrapping_add(k)));
                        self.gap_at.get_or_insert(now);
                    }
                    self.last_seq = Some(seq);
                } else {
                    // Older: a retransmission (or reordering) filling a
                    // gap.
                    self.missing.retain(|m| *m != seq);
                }
            }
            None => self.last_seq = Some(seq),
        }
        if self.missing.is_empty() {
            self.gap_at = None;
        } else if self.gap_at.is_some_and(|t| now.duration_since(t) >= REPAIR) {
            self.give_up();
        }
    }

    fn give_up(&mut self) {
        self.awaiting = true;
        self.missing.clear();
        self.gap_at = None;
    }

    /// Whether an assembled frame goes to the decoder (`lost`: the
    /// assembler dropped packets before it).
    pub(crate) fn admit(&mut self, codec: VideoCodec, frame: &[u8], lost: bool) -> bool {
        if lost {
            self.awaiting = true;
        }
        if self.awaiting {
            if !codec.is_keyframe(frame) {
                return false;
            }
            self.awaiting = false;
        }
        true
    }
}

/// The video payload types a receiver negotiated, and their codecs.
async fn video_payload_types(receiver: &dyn RtpReceiver) -> HashMap<u8, VideoCodec> {
    let mut m = HashMap::new();
    if let Ok(p) = receiver.get_parameters().await {
        for c in p.rtp_parameters.codecs {
            if let Some(v) = VideoCodec::from_mime(&c.rtp_codec.mime_type) {
                m.insert(c.payload_type, v);
            }
        }
    }
    m
}

/// Read one remote track until it ends: video to its decoder thread,
/// audio through Opus into the mixer, mute and end to the peer's thread.
/// It ends `key` alone.
pub(super) async fn read_remote(
    peer: u64,
    key: u64,
    kind: MediaKind,
    track: Arc<dyn TrackRemote>,
    receiver: Arc<dyn RtpReceiver>,
    sink: Arc<RemoteSink>,
    muted: Arc<std::sync::atomic::AtomicBool>,
) {
    let (pli_tx, mut pli_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    // Video: the decoder and depacketizer for the codec the packets
    // carry, by payload type. A renegotiation can change the codec
    // mid-stream (VP8 to H.264): a packet of another codec replaces
    // both.
    let mut video: Option<(
        VideoCodec,
        Option<std::sync::mpsc::SyncSender<bytes::Bytes>>,
        Assembler,
    )> = None;
    let mut pt_codecs: HashMap<u8, VideoCodec> = HashMap::new();
    let mut gate = KeyGate::default();
    let mut jitter = match kind {
        MediaKind::Audio => OpusJitter::new(),
        MediaKind::Video => None,
    };
    let mut pcm: Vec<f32> = Vec::new();
    let mut ssrc = 0u32;
    let mut last_pli = Instant::now() - Duration::from_secs(2);
    loop {
        tokio::select! {
            ev = track.poll() => {
                let Some(ev) = ev else { break };
                match ev {
                    TrackRemoteEvent::OnRtpPacket(p) => {
                        ssrc = p.header.ssrc;
                        if muted.swap(false, Ordering::AcqRel) {
                            emit(peer, Event::Media(MediaEvent::Muted { key, muted: false }));
                        }
                        match kind {
                            MediaKind::Video => {
                                if drop_video_packet() {
                                    continue;
                                }
                                if p.header.marker
                                    && let Ok(mut t) = sink.frame_times.lock()
                                {
                                    if t.len() >= 512 {
                                        t.pop_front();
                                    }
                                    t.push_back((Instant::now(), p.header.timestamp));
                                }
                                let pt = p.header.payload_type;
                                if !pt_codecs.contains_key(&pt) {
                                    pt_codecs = video_payload_types(&*receiver).await;
                                    if pt_codecs.is_empty() {
                                        // No parameters to read: the
                                        // stream's first codec.
                                        let mime = track.codec(ssrc).await.map(|c| c.mime_type).unwrap_or_default();
                                        if let Some(c) = VideoCodec::from_mime(&mime) {
                                            pt_codecs.insert(pt, c);
                                        }
                                    }
                                }
                                let Some(&codec) = pt_codecs.get(&pt) else { continue };
                                if video.as_ref().is_none_or(|(c, ..)| *c != codec) {
                                    // The old decoder thread ends with
                                    // its channel. The new one starts
                                    // from a keyframe.
                                    gate.awaiting = true;
                                    video = Some((
                                        codec,
                                        start_video_decoder(
                                            (peer, key),
                                            track.track_id().await,
                                            codec,
                                            sink.clone(),
                                            pli_tx.clone(),
                                        ),
                                        Assembler::new(codec),
                                    ));
                                }
                                let Some((codec, decoder, asm)) = video.as_mut() else { continue };
                                gate.packet(p.header.sequence_number, Instant::now());
                                asm.push(p);
                                while let Some((frame, lost)) = asm.pop() {
                                    if gate.admit(*codec, &frame, lost)
                                        && let Some(d) = decoder
                                    {
                                        let _ = d.try_send(frame);
                                    }
                                }
                                if gate.awaiting && last_pli.elapsed() > Duration::from_millis(500) {
                                    last_pli = Instant::now();
                                    let _ = pli_tx.send(());
                                }
                            }
                            MediaKind::Audio => {
                                if drop_audio_packet() {
                                    continue;
                                }
                                if let Some(j) = jitter.as_mut() {
                                    pcm.clear();
                                    j.push(p.header.sequence_number, p.payload, &mut pcm);
                                    if !pcm.is_empty() {
                                        sink.level.feed(&pcm, 2, 48_000);
                                        mixer_push(peer, key, &sink, &pcm);
                                    }
                                }
                            }
                        }
                    }
                    TrackRemoteEvent::OnMute => {
                        muted.store(true, Ordering::Release);
                        emit(peer, Event::Media(MediaEvent::Muted { key, muted: true }));
                    }
                    TrackRemoteEvent::OnUnmute => {
                        muted.store(false, Ordering::Release);
                        emit(peer, Event::Media(MediaEvent::Muted { key, muted: false }));
                    }
                    TrackRemoteEvent::OnEnded => break,
                    _ => {}
                }
            }
            Some(()) = pli_rx.recv() => {
                if ssrc != 0 {
                    let _ = track
                        .write_rtcp(vec![Box::new(PictureLossIndication { sender_ssrc: 0, media_ssrc: ssrc })])
                        .await;
                }
            }
        }
    }
    remote_ended(peer, key, &sink);
}

/// Remote track `key` ended (its reader saw the end, negotiation rejected its
/// m-section, or its receiver has another track): out of the mix, and `Ended`
/// to the peer's thread once.
pub(super) fn remote_ended(peer: u64, key: u64, sink: &RemoteSink) {
    if !sink.ended.swap(true, Ordering::AcqRel) {
        mixer_remove(peer, key);
        emit(peer, Event::Media(MediaEvent::Ended { key }));
    }
}

#[cfg(test)]
mod gate_tests {
    use super::{KeyGate, REPAIR};
    use crate::native_codec::VideoCodec;

    /// H.264 access units: an IDR slice (NAL type 5) is a keyframe, a
    /// non-IDR slice (type 1) is not. In H.264 so that every `media`
    /// build runs this (VP8 is `media-vp8`'s).
    const KEY: &[u8] = &[0, 0, 0, 1, 0x65, 9];
    const DELTA: &[u8] = &[0, 0, 0, 1, 0x41, 9];

    /// VP8 frame tags: bit 0 clear is a key frame.
    #[cfg(feature = "media-vp8")]
    #[test]
    fn vp8_key_frames_are_told_by_the_frame_tag() {
        let v = VideoCodec::Vp8;
        assert!(v.is_keyframe(&[0x10, 0, 0]));
        assert!(!v.is_keyframe(&[0x11, 0, 0]));
        assert!(!v.is_keyframe(&[]));
        let mut g = KeyGate::default();
        g.packet(10, std::time::Instant::now());
        assert!(!g.admit(v, &[0x11, 0, 0], false));
        assert!(g.admit(v, &[0x10, 0, 0], false));
    }

    #[test]
    fn frames_wait_for_a_keyframe_after_a_gap() {
        let t0 = std::time::Instant::now();
        let at = |ms: u64| t0 + std::time::Duration::from_millis(ms);
        let mut g = KeyGate::default();
        let v = VideoCodec::H264;
        // From the start: deltas wait for the first keyframe.
        g.packet(10, at(0));
        assert!(!g.admit(v, DELTA, false));
        assert!(g.admit(v, KEY, false));
        g.packet(11, at(10));
        assert!(g.admit(v, DELTA, false));
        // A gap (12 lost) waits for the retransmission...
        g.packet(13, at(20));
        assert!(!g.awaiting, "a gap is not given up on at once");
        // ...which comes: nothing to give up.
        g.packet(12, at(60));
        g.packet(14, at(400));
        assert!(!g.awaiting, "a repaired gap");
        assert!(g.admit(v, DELTA, false));
        // A gap that stays open past REPAIR is given up on: the next
        // packet after that sees it, and deltas wait for a keyframe.
        g.packet(16, at(410));
        g.packet(17, at(500));
        assert!(!g.awaiting);
        g.packet(18, at(410 + REPAIR.as_millis() as u64));
        assert!(g.awaiting, "an unrepaired gap past REPAIR");
        assert!(!g.admit(v, DELTA, false));
        assert!(g.admit(v, KEY, false));
        assert!(g.admit(v, DELTA, false));
        // Wrapping is no gap; a big jump is given up on at once.
        let mut w = KeyGate::default();
        w.packet(65_535, at(0));
        w.packet(0, at(10));
        assert!(w.admit(v, KEY, false));
        w.packet(1, at(20));
        assert!(w.admit(v, DELTA, false));
        w.packet(2000, at(30));
        assert!(w.awaiting);
        // The assembler's own loss report counts too.
        let mut a = KeyGate::default();
        assert!(a.admit(v, KEY, false));
        assert!(!a.admit(v, DELTA, true));
        // H.264: an IDR slice (NAL type 5) is the keyframe.
        let mut h = KeyGate::default();
        assert!(!h.admit(VideoCodec::H264, &[0, 0, 0, 1, 0x41, 9], false));
        assert!(h.admit(
            VideoCodec::H264,
            &[0, 0, 0, 1, 0x67, 9, 0, 0, 1, 0x65, 9],
            false
        ));
    }
}
