//! Codec registration for a media peer: the codecs offered and their
//! order, the media engine and its interceptors, a video track's label,
//! and the SDP helpers that read codecs out of an offer or answer.

use super::*;

fn video_feedback() -> Vec<RTCPFeedback> {
    vec![
        RTCPFeedback {
            typ: "nack".to_owned(),
            parameter: String::new(),
        },
        RTCPFeedback {
            typ: "nack".to_owned(),
            parameter: "pli".to_owned(),
        },
        RTCPFeedback {
            typ: "ccm".to_owned(),
            parameter: "fir".to_owned(),
        },
    ]
}

#[cfg(feature = "media-vp8")]
fn vp8() -> RTCRtpCodec {
    RTCRtpCodec {
        mime_type: MIME_TYPE_VP8.to_owned(),
        clock_rate: 90_000,
        channels: 0,
        sdp_fmtp_line: String::new(),
        rtcp_feedback: video_feedback(),
    }
}

fn h264() -> RTCRtpCodec {
    RTCRtpCodec {
        mime_type: MIME_TYPE_H264.to_owned(),
        clock_rate: 90_000,
        channels: 0,
        sdp_fmtp_line: "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f"
            .to_owned(),
        rtcp_feedback: video_feedback(),
    }
}

pub(super) fn opus() -> RTCRtpCodec {
    RTCRtpCodec {
        mime_type: MIME_TYPE_OPUS.to_owned(),
        clock_rate: 48_000,
        channels: 2,
        sdp_fmtp_line: "minptime=10;useinbandfec=1".to_owned(),
        rtcp_feedback: vec![],
    }
}

/// The codecs a media peer offers and accepts, in preference order:
/// with `media-vp8`, VP8 first, then H.264 constrained baseline; without
/// it, H.264 alone; and Opus (M2, decided 2026-10-27, VP8 made opt-in
/// 2026-10-28). No RTX (see `media_engine`).
///
/// VP8 first because every browser encodes it, while a Firefox without
/// Cisco's OpenH264 plugin still *lists* H.264 in its SDP and then
/// sends nothing: preferring H.264 would pick a codec that side cannot
/// send. An answer follows the offer's order, so H.264 is used where
/// the other side offers it first (Safari does). Without VP8, a
/// browser's VP8-first offer is answered with H.264, the one codec in
/// common: Chrome and Safari send it, such a Firefox sends no video.
/// H.264 is left out altogether until it is available
/// (`media-cisco-openh264` before `load_openh264`). The testing flags
/// reorder or drop VP8.
pub(super) fn video_codecs() -> Vec<(RTCRtpCodec, u8)> {
    #[allow(unused_mut)]
    let mut video: Vec<(RTCRtpCodec, u8)> = Vec::new();
    #[cfg(feature = "media-vp8")]
    if !super::super::H264_ONLY.load(Ordering::Relaxed) {
        video.push((vp8(), VP8_PT));
    }
    if super::super::h264_available() {
        if super::super::PREFER_H264.load(Ordering::Relaxed) {
            video.insert(0, (h264(), H264_PT));
        } else {
            video.push((h264(), H264_PT));
        }
    }
    video
}

/// The codec a new video track is labelled with, and the codec
/// preferences its transceiver gets (that codec first, then ours).
///
/// The label matters to webrtc-rs 0.21 twice over. A track's codec
/// becomes its transceiver's only codec preference, which is why the
/// preferences are set again to every codec. And a sender is bound to
/// the interceptors (the NACK responder that retransmits, the sender
/// reports) only if its label is among the negotiated codecs
/// (`interceptor_local_streams_op`); an unlabelled track never was, so
/// nothing was retransmitted (#1947's third review). So the label is
/// the codec negotiation will most likely pick: the far side's first
/// one we support when its offer is already here, our first otherwise.
/// A negotiation that leaves the label out would send unbound (no
/// retransmission or sender reports), so the worker relabels the
/// sender to a negotiated codec before the binding runs (#1954); a
/// sender still unmatched afterwards gets one warning.
pub(super) async fn video_label(
    pc: &Arc<dyn PeerConnection>,
) -> (RTCRtpCodec, Vec<RTCRtpCodecParameters>) {
    let ours = video_codecs();
    let mut first = 0;
    if let Some(d) = pc.remote_description().await {
        for name in sdp_video_codecs(&d.sdp) {
            if let Some(i) = ours.iter().position(|(c, _)| {
                c.mime_type
                    .rsplit('/')
                    .next()
                    .is_some_and(|n| n.eq_ignore_ascii_case(&name))
            }) {
                first = i;
                break;
            }
        }
    }
    let mut prefs: Vec<RTCRtpCodecParameters> = ours
        .iter()
        .map(|(c, pt)| RTCRtpCodecParameters {
            rtp_codec: c.clone(),
            payload_type: *pt,
        })
        .collect();
    if prefs.is_empty() {
        return (RTCRtpCodec::default(), prefs);
    }
    let label = prefs.remove(first);
    prefs.insert(0, label.clone());
    (label.rtp_codec, prefs)
}

/// The encoding names of an SDP's first video m-line, in its order.
fn sdp_video_codecs(sdp: &str) -> Vec<String> {
    let mut pts: Vec<&str> = Vec::new();
    let mut names: HashMap<&str, &str> = HashMap::new();
    let mut in_video = false;
    for l in sdp.lines() {
        if let Some(m) = l.strip_prefix("m=") {
            if !pts.is_empty() {
                break;
            }
            in_video = m.starts_with("video");
            if in_video {
                pts = m.split(' ').skip(3).collect();
            }
        } else if in_video
            && let Some(r) = l.strip_prefix("a=rtpmap:")
            && let Some((pt, rest)) = r.split_once(' ')
        {
            names.insert(pt, rest.split('/').next().unwrap_or(""));
        }
    }
    pts.iter()
        .filter_map(|p| names.get(p).map(|n| n.to_string()))
        .collect()
}

/// What to tell the app when a remote offer's video cannot be answered:
/// `Some(message)` when some video m-line (port not 0) lists codecs and
/// none of them is one this build offers, so the answer rejects it and
/// the call goes on without that video. webrtc-rs reports nothing then
/// (a VP8-only offer to a build without `media-vp8` connected on audio
/// alone, silently: #1975's review). The message names the codecs on
/// each side and, where it is the cause, the feature or call that adds
/// the missing one.
pub(crate) fn unanswerable_video(sdp: &str) -> Option<String> {
    let ours: Vec<String> = video_codecs()
        .iter()
        .filter_map(|(c, _)| c.mime_type.rsplit('/').next().map(str::to_ascii_uppercase))
        .collect();
    let mut theirs: Vec<String> = Vec::new();
    let mut rejected = false;
    // One m-section at a time: (is live video, its payload types, names).
    let mut flush = |live: bool, pts: &[&str], names: &HashMap<&str, &str>| {
        if !live {
            return;
        }
        let listed: Vec<String> = pts
            .iter()
            .filter_map(|p| names.get(p).map(|n| n.to_ascii_uppercase()))
            .collect();
        if listed.is_empty() || listed.iter().any(|n| ours.contains(n)) {
            return;
        }
        rejected = true;
        for n in listed {
            if !theirs.contains(&n) {
                theirs.push(n);
            }
        }
    };
    let mut live = false;
    let mut pts: Vec<&str> = Vec::new();
    let mut names: HashMap<&str, &str> = HashMap::new();
    for l in sdp.lines() {
        if let Some(m) = l.strip_prefix("m=") {
            flush(live, &pts, &names);
            let f: Vec<&str> = m.split(' ').collect();
            live = f.first() == Some(&"video") && f.get(1).is_some_and(|p| *p != "0");
            pts = f.iter().skip(3).copied().collect();
            names.clear();
        } else if live
            && let Some(r) = l.strip_prefix("a=rtpmap:")
            && let Some((pt, rest)) = r.split_once(' ')
        {
            names.insert(pt, rest.split('/').next().unwrap_or(""));
        }
    }
    flush(live, &pts, &names);
    if !rejected {
        return None;
    }
    let have = if ours.is_empty() {
        "none".to_string()
    } else {
        ours.join(", ")
    };
    let mut msg = format!(
        "the remote offer's video lists {} and this build offers {have}: \
         no codec in common, so that video is rejected and the call goes on without it",
        theirs.join(", ")
    );
    if cfg!(not(feature = "media-vp8")) && theirs.iter().any(|n| n == "VP8") {
        msg.push_str(
            ". VP8 needs rinch-rtc's `media-vp8` feature \
             (features = [\"media\", \"media-vp8\"])",
        );
    }
    if theirs.iter().any(|n| n == "H264") && !super::super::h264_available() {
        msg.push_str(". H.264 needs `rinch_rtc::media::load_openh264` first");
    }
    Some(msg)
}

/// Give the transceiver carrying `rtp` our video codec preferences.
pub(super) async fn set_video_prefs(
    pc: &Arc<dyn PeerConnection>,
    rtp: &Arc<dyn RtpSender>,
    prefs: Vec<RTCRtpCodecParameters>,
) {
    for t in pc.get_transceivers().await {
        if let Ok(Some(s)) = t.sender().await
            && s.id() == rtp.id()
            && let Err(e) = t.set_codec_preferences(prefs.clone()).await
        {
            tracing::warn!("rinch-rtc: video codec preferences: {e}");
        }
    }
}

pub(crate) fn media_engine() -> Result<(MediaEngine, Registry), RtcError> {
    let mut me = MediaEngine::default();
    let err = |e: rtc::shared::error::Error| RtcError::Internal(format!("media engine: {e}"));
    me.register_codec(
        RTCRtpCodecParameters {
            rtp_codec: opus(),
            payload_type: OPUS_PT,
        },
        RtpCodecKind::Audio,
    )
    .map_err(err)?;
    // No RTX (RFC 4588): a NACKed packet is resent as itself, same SSRC
    // and sequence number. webrtc-rs's NACK generator tracks arrivals
    // by SSRC before RTX is resolved, so a repair sent as RTX never
    // counted as received: it NACKed the same packet every 100 ms
    // (79 NACKs and 261 RTX packets for 5 losses in 10 s); resent as
    // itself, one NACK and one retransmission each. A browser offering
    // RTX is answered without it and retransmits the same way.
    for (codec, pt) in video_codecs() {
        me.register_codec(
            RTCRtpCodecParameters {
                rtp_codec: codec,
                payload_type: pt,
            },
            RtpCodecKind::Video,
        )
        .map_err(err)?;
    }
    let registry = register_default_interceptors(Registry::new(), &mut me).map_err(err)?;
    // webrtc-rs asks for the MID only on video. Browsers send it on audio too
    // when asked, and it alone says which of two audio sections a stream with
    // no `a=ssrc` is on (RFC 8843 9.2, #3989).
    me.register_header_extension(
        RTCRtpHeaderExtensionCapability {
            uri: MID_EXTENSION.into(),
        },
        RtpCodecKind::Audio,
        None,
    )
    .map_err(err)?;
    // Last in the chain: pass the far side's keyframe requests (PLI,
    // FIR) to the sender, which the default chain stops.
    let registry = registry.with(Slot::from(14_000), KeyframeRequests::default());
    Ok((me, registry))
}

/// The RTP header extension that names a packet's section (RFC 8843 15).
const MID_EXTENSION: &str = "urn:ietf:params:rtp-hdrext:sdes:mid";

/// Marks inbound PLI and FIR for the application (webrtc-rs's
/// `rtcp-processing` example); everything else inbound stops here, as
/// it would at the end of the default chain.
#[derive(Default)]
struct KeyframeRequests {
    read: VecDeque<TaggedPacket>,
    write: VecDeque<TaggedPacket>,
}

impl Protocol<TaggedPacket, TaggedPacket, ()> for KeyframeRequests {
    type Rout = TaggedPacket;
    type Wout = TaggedPacket;
    type Eout = ();
    type Error = rtc::shared::error::Error;
    type Time = Instant;

    fn handle_read(&mut self, mut msg: TaggedPacket) -> Result<(), Self::Error> {
        if let Packet::Rtcp(packets) = &msg.message.packet {
            let requests: Vec<Box<dyn rtc::rtcp::Packet>> = packets
                .iter()
                .filter(|p| {
                    let a = p.as_any();
                    a.is::<PictureLossIndication>() || a.is::<FullIntraRequest>()
                })
                .cloned()
                .collect();
            if requests.is_empty() {
                return Ok(());
            }
            msg.message.packet = Packet::Rtcp(requests);
            msg.message.add(Attribute::DeliverToApplication);
        }
        self.read.push_back(msg);
        Ok(())
    }

    fn poll_read(&mut self) -> Option<Self::Rout> {
        self.read.pop_front()
    }

    fn handle_write(&mut self, msg: TaggedPacket) -> Result<(), Self::Error> {
        self.write.push_back(msg);
        Ok(())
    }

    fn poll_write(&mut self) -> Option<Self::Wout> {
        self.write.pop_front()
    }
}

impl Interceptor for KeyframeRequests {
    fn bind_local_stream(&mut self, _info: &StreamInfo) {}
    fn unbind_local_stream(&mut self, _info: &StreamInfo) {}
    fn bind_remote_stream(&mut self, _info: &StreamInfo) {}
    fn unbind_remote_stream(&mut self, _info: &StreamInfo) {}
}

pub(super) fn codec_kind(k: MediaKind) -> RtpCodecKind {
    match k {
        MediaKind::Audio => RtpCodecKind::Audio,
        MediaKind::Video => RtpCodecKind::Video,
    }
}

pub(super) fn to_dir(d: Direction) -> RTCRtpTransceiverDirection {
    match d {
        Direction::SendRecv => RTCRtpTransceiverDirection::Sendrecv,
        Direction::SendOnly => RTCRtpTransceiverDirection::Sendonly,
        Direction::RecvOnly => RTCRtpTransceiverDirection::Recvonly,
        Direction::Inactive => RTCRtpTransceiverDirection::Inactive,
    }
}

pub(super) fn from_dir(d: RTCRtpTransceiverDirection) -> Option<Direction> {
    match d {
        RTCRtpTransceiverDirection::Sendrecv => Some(Direction::SendRecv),
        RTCRtpTransceiverDirection::Sendonly => Some(Direction::SendOnly),
        RTCRtpTransceiverDirection::Recvonly => Some(Direction::RecvOnly),
        RTCRtpTransceiverDirection::Inactive => Some(Direction::Inactive),
        _ => None,
    }
}

/// The mime type a track of `kind` labelled `video` carries as a
/// video label (`SenderState::label`); empty for audio.
pub(super) fn video_mime(kind: MediaKind, video: &RTCRtpCodec) -> String {
    match kind {
        MediaKind::Video => video.mime_type.clone(),
        MediaKind::Audio => String::new(),
    }
}

/// Whether a label (a mime type) is among `codecs`, as rtc's binding
/// looks for it (`codec_parameters_fuzzy_search` falls back to the mime
/// type alone, case-insensitively).
pub(super) fn label_among(label: &str, codecs: &[RTCRtpCodecParameters]) -> bool {
    codecs
        .iter()
        .any(|c| c.rtp_codec.mime_type.eq_ignore_ascii_case(label))
}

/// The encoding names of the m-section whose `a=mid` is `mid`, in its
/// order; empty when there is none or it is rejected (port 0).
pub(super) fn sdp_section_codecs(sdp: &str, mid: &str) -> Vec<String> {
    let mut sections: Vec<Vec<&str>> = Vec::new();
    for l in sdp.lines() {
        if l.starts_with("m=") {
            sections.push(vec![l]);
        } else if let Some(s) = sections.last_mut() {
            s.push(l);
        }
    }
    let Some(section) = sections
        .iter()
        .find(|s| s.iter().any(|l| l.strip_prefix("a=mid:") == Some(mid)))
    else {
        return Vec::new();
    };
    let m: Vec<&str> = section[0].split(' ').collect();
    if m.get(1) == Some(&"0") {
        return Vec::new();
    }
    let names: HashMap<&str, &str> = section
        .iter()
        .filter_map(|l| l.strip_prefix("a=rtpmap:"))
        .filter_map(|r| r.split_once(' '))
        .map(|(pt, rest)| (pt, rest.split('/').next().unwrap_or("")))
        .collect();
    m.iter()
        .skip(3)
        .filter_map(|p| names.get(p).map(|n| n.to_string()))
        .collect()
}

#[cfg(all(test, feature = "media"))]
mod unanswerable_tests {
    use super::unanswerable_video;

    const AUDIO: &str = "m=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=rtpmap:111 opus/48000/2\r\n";

    fn video(port: &str, codecs: &[(&str, &str)]) -> String {
        let pts: Vec<&str> = codecs.iter().map(|(p, _)| *p).collect();
        let mut s = format!("m=video {port} UDP/TLS/RTP/SAVPF {}\r\n", pts.join(" "));
        for (p, n) in codecs {
            s.push_str(&format!("a=rtpmap:{p} {n}/90000\r\n"));
        }
        s
    }

    /// Only a live video m-line with no codec in common is reported, on
    /// any m-line (not the first video one alone), naming what each side
    /// has. Every `media` build has H.264 (`load_openh264` aside).
    #[test]
    fn only_a_live_video_line_with_no_common_codec_is_reported() {
        let h264 = video("9", &[("102", "H264")]);
        let vp9 = video("9", &[("98", "VP9"), ("99", "AV1")]);
        assert_eq!(unanswerable_video(&format!("{AUDIO}{h264}")), None);
        // Lower case is the same codec.
        assert_eq!(unanswerable_video(&video("9", &[("102", "h264")])), None);
        // A rejected (port 0) m-line is not ours to report.
        assert_eq!(unanswerable_video(&video("0", &[("98", "VP9")])), None);
        assert_eq!(unanswerable_video(AUDIO), None);
        // The second video m-line, after a fine first one.
        let m = unanswerable_video(&format!("{AUDIO}{h264}{vp9}")).expect("reported");
        assert!(m.contains("VP9, AV1") && m.contains("H264"), "{m}");
        assert!(!m.contains("media-vp8"), "no VP8 in the offer: {m}");
        let m = unanswerable_video(&video("9", &[("96", "VP8")]));
        if cfg!(feature = "media-vp8") {
            assert_eq!(m, None);
        } else {
            let m = m.expect("reported");
            assert!(m.contains("VP8") && m.contains("`media-vp8`"), "{m}");
        }
    }
}
