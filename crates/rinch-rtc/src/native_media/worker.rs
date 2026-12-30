//! A peer's media on the rinch-rtc worker: its senders' tracks, the
//! transceiver keys, and the remote tracks' readers.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use rtc::interceptor::{Attribute, Interceptor, Packet, Registry, Slot, StreamInfo, TaggedPacket};
use rtc::media::io::sample_builder::SampleBuilder;
use rtc::media_stream::MediaStreamTrack;
use rtc::peer_connection::configuration::interceptor_registry::register_default_interceptors;
#[cfg(feature = "media-vp8")]
use rtc::peer_connection::configuration::media_engine::MIME_TYPE_VP8;
use rtc::peer_connection::configuration::media_engine::{
    MIME_TYPE_H264, MIME_TYPE_OPUS, MediaEngine,
};
use rtc::rtcp::payload_feedbacks::full_intra_request::FullIntraRequest;
use rtc::rtcp::payload_feedbacks::picture_loss_indication::PictureLossIndication;
use rtc::rtp::codec::h264::H264Packet;
#[cfg(feature = "media-vp8")]
use rtc::rtp::codec::vp8::Vp8Packet;
use rtc::rtp::packetizer::{Packetizer, new_packetizer};
use rtc::rtp::sequence::{Sequencer, new_random_sequencer};
use rtc::rtp_transceiver::rtp_sender::{
    RTCPFeedback, RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters,
    RTCRtpEncodingParameters, RtpCodecKind,
};
use rtc::rtp_transceiver::{
    RTCRtpTransceiverDirection, RTCRtpTransceiverId, RTCRtpTransceiverInit,
};
use rtc::sansio::Protocol;
use webrtc::media_stream::track_local::static_rtp::TrackLocalStaticRTP;
use webrtc::media_stream::track_local::{TrackLocal, TrackLocalEvent};
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};
use webrtc::peer_connection::PeerConnection;
use webrtc::rtp_transceiver::{RtpReceiver, RtpSender, RtpTransceiver};

use super::{
    Encoded, LocalSource, MediaCmd, RemoteSink, TxMirror, codec_id, drop_audio_packet,
    drop_remotes, drop_video_packet, insert_remote, mixer_push, mixer_remove, remote,
    start_video_decoder, with_mirror,
};
use crate::RtcError;
use crate::media::{Direction, MediaEvent, MediaKind};
use crate::native::emit;
use crate::native_codec::VideoCodec;
use crate::registry::Event;

const H264_PT: u8 = 102;
#[cfg(feature = "media-vp8")]
const VP8_PT: u8 = 96;
const OPUS_PT: u8 = 111;
/// The packetizer's MTU (as webrtc-rs's own sample track uses).
const MTU: usize = 1200;

mod codecs;
mod jitter;
mod receive;
mod rejected;
mod send;
pub(crate) use codecs::*;
pub(crate) use jitter::*;
pub(crate) use receive::*;
use rejected::rejected_mids;
use send::*;

struct SenderState {
    rtp: Arc<dyn RtpSender>,
    /// The one track this sender writes, for its whole life: a
    /// `replace_track` re-points the forwarder from one source to
    /// another (the SSRC and sequence numbers run on, as a browser's
    /// replaceTrack does). webrtc-rs's own `replace_track` would leave
    /// the new track unbound, and its writes fail.
    track: Option<Arc<TrackLocalStaticRTP>>,
    /// What outlives one forwarder: the SSRC, the sequence numbers, and
    /// the codec the sender negotiated.
    shared: Arc<SendShared>,
    kind: MediaKind,
    source: Option<Arc<LocalSource>>,
    forward: Option<tokio::task::JoinHandle<()>>,
    /// The mime type `track` is labelled with as rtc sees it (empty:
    /// audio, or no track yet). `relabel` changes it until the sender
    /// is bound (#1954).
    label: String,
    /// A negotiation has completed with this sender in it: rtc bound
    /// it to the interceptors then, or never will (`check_labels`).
    settled: bool,
}

pub(crate) struct PeerWorker {
    peer: u64,
    stream_id: String,
    senders: HashMap<u64, SenderState>,
    tx_keys: HashMap<RTCRtpTransceiverId, (u64, u64)>,
    /// Senders whose transceiver stopped (`stop_sending`): rtc has no
    /// sender for them any more, and `replace_track` is refused.
    stopped_senders: HashSet<u64>,
    /// Remote tracks by the stack's track id: a track that comes back
    /// (its transceiver inactive, then active) is the same RemoteTrack.
    remote_keys: HashMap<String, u64>,
    /// Each remote track's transceiver and whether it is muted: webrtc-rs
    /// reports no mute when negotiation stops a track's media, so the
    /// worker does, as browsers do (and unmutes on the next packet).
    remote_state: HashMap<u64, (RTCRtpTransceiverId, Arc<std::sync::atomic::AtomicBool>)>,
    /// Each remote track's reader task, by remote track key.
    readers: Vec<(u64, tokio::task::JoinHandle<()>)>,
}

/// One sender's lasting state.
pub(crate) struct SendShared {
    ssrc: u32,
    sequencer: Box<dyn Sequencer>,
    /// The video codec negotiated (`codec_id`; 0 not known yet), shared
    /// with the source so it encodes in that codec.
    codec: Arc<std::sync::atomic::AtomicU8>,
}

impl SendShared {
    fn new(ssrc: u32) -> Arc<Self> {
        Arc::new(Self {
            ssrc,
            sequencer: Box::new(new_random_sequencer()),
            codec: Arc::default(),
        })
    }
}

impl PeerWorker {
    pub(crate) fn new(peer: u64) -> Self {
        Self {
            peer,
            stream_id: format!("rinch-{peer}"),
            senders: HashMap::new(),
            tx_keys: HashMap::new(),
            remote_keys: HashMap::new(),
            stopped_senders: HashSet::new(),
            remote_state: HashMap::new(),
            readers: Vec::new(),
        }
    }

    fn start_forward(
        &mut self,
        sender: u64,
        rtp: Arc<dyn RtpSender>,
        track: Arc<TrackLocalStaticRTP>,
        source: Arc<LocalSource>,
        shared: Arc<SendShared>,
    ) -> tokio::task::JoinHandle<()> {
        let rx = source.subscribe((self.peer, sender), shared.codec.clone());
        tokio::spawn(forward(rtp, track, source, rx, shared))
    }

    pub(crate) async fn handle(&mut self, pc: &Arc<dyn PeerConnection>, cmd: MediaCmd) {
        match cmd {
            MediaCmd::AddTrack { sender, tx, source } => {
                let kind = source.kind();
                let shared = SendShared::new(rand_ssrc());
                let (label, prefs) = video_label(pc).await;
                let track = track_for(kind, source.id(), &self.stream_id, shared.ssrc, &label);
                match pc.add_track(track.clone() as Arc<dyn TrackLocal>).await {
                    Ok(rtp) => {
                        if kind == MediaKind::Video {
                            set_video_prefs(pc, &rtp, prefs).await;
                        }
                        for t in pc.get_transceivers().await {
                            if let Ok(Some(s)) = t.sender().await
                                && s.id() == rtp.id()
                            {
                                self.tx_keys.insert(t.id(), (tx, sender));
                            }
                        }
                        let forward = self.start_forward(
                            sender,
                            rtp.clone(),
                            track.clone(),
                            source.clone(),
                            shared.clone(),
                        );
                        self.senders.insert(
                            sender,
                            SenderState {
                                rtp,
                                track: Some(track),
                                shared,
                                kind,
                                source: Some(source),
                                forward: Some(forward),
                                label: video_mime(kind, &label),
                                settled: false,
                            },
                        );
                    }
                    Err(e) => emit(
                        self.peer,
                        Event::Error(RtcError::Media(format!("add_track: {e}"))),
                    ),
                }
                self.refresh(pc).await;
            }
            MediaCmd::AddTransceiver {
                kind,
                direction,
                sender,
                tx,
            } => {
                let init = RTCRtpTransceiverInit {
                    direction: to_dir(direction),
                    streams: vec![self.stream_id.clone()],
                    send_encodings: vec![],
                };
                // With a track of our own from the start, so a later
                // replace_track has one to write.
                let id = format!("rinch-none-{sender}");
                let shared = SendShared::new(rand_ssrc());
                let (label, prefs) = video_label(pc).await;
                let track = track_for(kind, &id, &self.stream_id, shared.ssrc, &label);
                match pc
                    .add_transceiver_from_track(track.clone() as Arc<dyn TrackLocal>, Some(init))
                    .await
                {
                    Ok(t) => {
                        if kind == MediaKind::Video
                            && let Err(e) = t.set_codec_preferences(prefs).await
                        {
                            tracing::warn!("rinch-rtc: video codec preferences: {e}");
                        }
                        self.tx_keys.insert(t.id(), (tx, sender));
                        if let Ok(Some(rtp)) = t.sender().await {
                            self.senders.insert(
                                sender,
                                SenderState {
                                    rtp,
                                    track: Some(track),
                                    shared,
                                    kind,
                                    source: None,
                                    forward: None,
                                    label: video_mime(kind, &label),
                                    settled: false,
                                },
                            );
                        }
                    }
                    Err(e) => emit(
                        self.peer,
                        Event::Error(RtcError::Media(format!("add_transceiver: {e}"))),
                    ),
                }
                self.refresh(pc).await;
            }
            MediaCmd::ReplaceTrack {
                req,
                sender,
                source,
            } => {
                let result = self.replace(sender, source).await;
                emit(
                    self.peer,
                    Event::Reply {
                        req,
                        result: result.map(|()| None),
                    },
                );
            }
            MediaCmd::SetDirection { tx, direction } => {
                if let Some(t) = self.transceiver(pc, tx).await
                    && let Err(e) = t.set_direction(to_dir(direction)).await
                {
                    emit(
                        self.peer,
                        Event::Error(RtcError::Media(format!("set_direction: {e}"))),
                    );
                }
            }
            MediaCmd::StopTransceiver { tx } => {
                if let Some(t) = self.transceiver(pc, tx).await {
                    let _ = t.stop().await;
                    self.stop_sending(t.id());
                }
            }
        }
    }

    async fn replace(
        &mut self,
        sender: u64,
        source: Option<Arc<LocalSource>>,
    ) -> Result<(), RtcError> {
        let peer = self.peer;
        let stream_id = self.stream_id.clone();
        // A stopped transceiver's sender sends nothing again (W3C
        // `replaceTrack`: InvalidStateError); a forwarder started for it
        // would wait, and its source encode, until the peer closed.
        if self.stopped_senders.contains(&sender) {
            return Err(RtcError::InvalidState("the transceiver is stopped".into()));
        }
        let st = self
            .senders
            .get_mut(&sender)
            .ok_or_else(|| RtcError::InvalidState("no such sender".into()))?;
        if let Some(src) = &source
            && src.kind() != st.kind
        {
            return Err(RtcError::InvalidState(
                "replace_track: a track of another kind".into(),
            ));
        }
        let track = match &st.track {
            Some(t) => t.clone(),
            None => {
                // A transceiver the far side's offer made: give its
                // sender a track of ours (webrtc-rs binds it at the
                // next negotiation).
                let id = format!("rinch-none-{sender}");
                // Labelled with the codec the offer already chose
                // (`video_label` says why a label matters).
                let label = st
                    .rtp
                    .get_parameters()
                    .await
                    .ok()
                    .and_then(|p| p.rtp_parameters.codecs.first().map(|c| c.rtp_codec.clone()))
                    .unwrap_or_default();
                let t = track_for(st.kind, &id, &stream_id, st.shared.ssrc, &label);
                st.rtp
                    .replace_track(t.clone() as Arc<dyn TrackLocal>)
                    .await
                    .map_err(|e| RtcError::InvalidState(format!("replace_track: {e}")))?;
                st.track = Some(t.clone());
                st.label = video_mime(st.kind, &label);
                t
            }
        };
        if let Some(f) = st.forward.take() {
            f.abort();
        }
        if let Some(old) = st.source.take() {
            old.unsubscribe((peer, sender));
        }
        if let Some(src) = source {
            let rx = src.subscribe((peer, sender), st.shared.codec.clone());
            st.forward = Some(tokio::spawn(forward(
                st.rtp.clone(),
                track,
                src.clone(),
                rx,
                st.shared.clone(),
            )));
            st.source = Some(src);
        }
        Ok(())
    }

    async fn transceiver(
        &self,
        pc: &Arc<dyn PeerConnection>,
        key: u64,
    ) -> Option<Arc<dyn RtpTransceiver>> {
        let id = self
            .tx_keys
            .iter()
            .find(|(_, (k, _))| *k == key)
            .map(|(id, _)| *id)?;
        pc.get_transceivers()
            .await
            .into_iter()
            .find(|t| t.id() == id)
    }

    /// The transceiver's own kind (webrtc-fork's `RtpTransceiver::kind`). Its
    /// receiver's or sender's track cannot stand in: one a remote offer made
    /// has neither before media flows, and read that way the answerer's audio
    /// transceiver for a receive-only offer was reported as video (#3276).
    async fn kind_of(t: &Arc<dyn RtpTransceiver>) -> MediaKind {
        match t.kind().await {
            Ok(RtpCodecKind::Audio) => MediaKind::Audio,
            _ => MediaKind::Video,
        }
    }

    /// Bring the app's mirror up to date: new transceivers (a
    /// remote offer's), mids, negotiated directions. The direction
    /// asked for is the app's own and is left alone.
    pub(crate) async fn refresh(&mut self, pc: &Arc<dyn PeerConnection>) {
        let mut fresh: Vec<TxMirror> = Vec::new();
        for t in pc.get_transceivers().await {
            let (key, sender) = *self
                .tx_keys
                .entry(t.id())
                .or_insert_with(|| (crate::next_id(), crate::next_id()));
            if !self.senders.contains_key(&sender)
                && let Ok(Some(rtp)) = t.sender().await
            {
                let kind = Self::kind_of(&t).await;
                self.senders.insert(
                    sender,
                    SenderState {
                        rtp,
                        track: None,
                        shared: SendShared::new(rand_ssrc()),
                        kind,
                        source: None,
                        forward: None,
                        label: String::new(),
                        settled: false,
                    },
                );
            }
            fresh.push(TxMirror {
                key,
                sender,
                kind: Self::kind_of(&t).await,
                direction: t
                    .direction()
                    .await
                    .ok()
                    .and_then(from_dir)
                    .unwrap_or(Direction::Inactive),
                current: t.current_direction().await.ok().and_then(from_dir),
                mid: t.mid().await.ok().flatten(),
                stopped: false,
            });
        }
        // Remote tracks whose m-section the negotiation rejected (a
        // transceiver stopped, on either side): ended, as a browser's are.
        // webrtc-rs stops the transceiver but its track reports no end.
        let rejected = rejected_mids(pc).await;
        if !rejected.is_empty() {
            for t in pc.get_transceivers().await {
                if !t
                    .mid()
                    .await
                    .ok()
                    .flatten()
                    .is_some_and(|m| rejected.contains(&m))
                {
                    continue;
                }
                self.stop_sending(t.id());
                let gone: Vec<u64> = self
                    .remote_state
                    .iter()
                    .filter(|(_, (tid, _))| *tid == t.id())
                    .map(|(k, _)| *k)
                    .collect();
                for key in gone {
                    self.remote_state.remove(&key);
                    self.end_remote(key);
                }
            }
        }
        // Remote tracks whose media negotiation stopped: muted.
        for t in pc.get_transceivers().await {
            let receiving = matches!(
                t.current_direction().await.ok().and_then(from_dir),
                Some(Direction::SendRecv) | Some(Direction::RecvOnly)
            );
            for (key, (tid, muted)) in &self.remote_state {
                if *tid == t.id() && !receiving && !muted.swap(true, Ordering::AcqRel) {
                    emit(
                        self.peer,
                        Event::Media(MediaEvent::Muted {
                            key: *key,
                            muted: true,
                        }),
                    );
                }
            }
        }
        with_mirror(self.peer, |m| {
            for f in fresh {
                match m.iter_mut().find(|x| x.key == f.key) {
                    Some(x) => {
                        x.current = if x.stopped {
                            Some(Direction::Inactive)
                        } else {
                            f.current
                        };
                        x.mid = f.mid;
                    }
                    None => m.push(f),
                }
            }
        });
    }

    /// What a remote track is. The stack gives a track no kind when the far
    /// side's description names none for its section (no `a=msid`, no
    /// `a=ssrc`): its transceiver's kind, which is the section's, then says.
    /// `None` when that does not either: never a guess, which showed an app an
    /// empty video for someone's microphone (#3974).
    async fn remote_kind(
        pc: &Arc<dyn PeerConnection>,
        track: &Arc<dyn TrackRemote>,
        track_id: &str,
    ) -> Option<MediaKind> {
        let known = |kind| match kind {
            RtpCodecKind::Audio => Some(MediaKind::Audio),
            RtpCodecKind::Video => Some(MediaKind::Video),
            _ => None,
        };
        if let Some(kind) = known(track.kind().await) {
            return Some(kind);
        }
        for t in pc.get_transceivers().await {
            if let Ok(Some(r)) = t.receiver().await
                && r.track().track_id().await == track_id
            {
                return t.kind().await.ok().and_then(known);
            }
        }
        None
    }

    /// A remote track arrived (webrtc-rs's `on_track`).
    pub(crate) async fn remote_track(
        &mut self,
        pc: &Arc<dyn PeerConnection>,
        track: Arc<dyn TrackRemote>,
    ) {
        let peer = self.peer;
        let track_id = track.track_id().await;
        let Some(kind) = Self::remote_kind(pc, &track, &track_id).await else {
            emit(
                peer,
                Event::Error(RtcError::Media(format!(
                    "remote track {track_id:?} is neither audio nor video; it is not handed over"
                ))),
            );
            return;
        };
        // The same track again: one RemoteTrack (B1's rule, keyed here
        // on the stack's track id). A new reader takes over.
        let known = self
            .remote_keys
            .get(&track_id)
            .copied()
            .filter(|k| remote(peer, *k).is_some_and(|s| !s.ended.load(Ordering::Acquire)));
        let key = match known {
            Some(k) => k,
            None => {
                let key = crate::next_id();
                self.remote_keys.insert(track_id.clone(), key);
                let mut tx_key = 0;
                self.refresh(pc).await;
                for t in pc.get_transceivers().await {
                    if let Ok(Some(r)) = t.receiver().await
                        && r.track().track_id().await == track_id
                    {
                        tx_key = self.tx_keys.get(&t.id()).map(|(k, _)| *k).unwrap_or(0);
                        self.remote_state.insert(key, (t.id(), Arc::default()));
                    }
                }
                let sink = RemoteSink::new(peer);
                insert_remote(peer, key, sink);
                emit(
                    peer,
                    Event::Media(MediaEvent::Track {
                        key,
                        kind,
                        id: track_id.clone(),
                        stream_ids: vec![track.stream_id().await],
                        transceiver: tx_key,
                        muted: false,
                    }),
                );
                key
            }
        };
        let Some(sink) = remote(peer, key) else {
            return;
        };
        let muted = self
            .remote_state
            .get(&key)
            .map(|(_, m)| m.clone())
            .unwrap_or_default();
        // The receiver, for the payload types negotiation gave it (the
        // reader picks its decoder by each packet's).
        let mut receiver = None;
        for t in pc.get_transceivers().await {
            if let Ok(Some(r)) = t.receiver().await
                && r.track().track_id().await == track_id
            {
                receiver = Some(r);
            }
        }
        self.readers.retain(|(_, r)| !r.is_finished());
        self.readers.push((
            key,
            tokio::spawn(read_remote(peer, key, kind, track, receiver, sink, muted)),
        ));
    }

    /// Remote track `key` ends for good: its reader stops, and the main
    /// thread hears `Ended` (once, whoever ends it first).
    fn end_remote(&mut self, key: u64) {
        self.readers.retain(|(k, r)| {
            if *k == key {
                r.abort();
            }
            *k != key
        });
        if let Some(sink) = remote(self.peer, key) {
            remote_ended(self.peer, key, &sink);
        }
    }

    /// Transceiver `id` stopped, here or by the far side: its sender's
    /// forwarder ends and its source stops encoding for it. (The forwarder
    /// cannot tell this itself: rtc has no sender for a transceiver whose
    /// direction does not send, stopped or not.)
    fn stop_sending(&mut self, id: RTCRtpTransceiverId) {
        let Some(&(_, sender)) = self.tx_keys.get(&id) else {
            return;
        };
        self.stopped_senders.insert(sender);
        if let Some(st) = self.senders.get_mut(&sender) {
            if let Some(f) = st.forward.take() {
                f.abort();
            }
            if let Some(src) = st.source.take() {
                src.unsubscribe((self.peer, sender));
            }
        }
    }

    /// The peer is closing: stop sending and reading.
    pub(crate) fn close(&mut self) {
        for (sender, st) in self.senders.drain() {
            if let Some(f) = st.forward {
                f.abort();
            }
            if let Some(src) = st.source {
                src.unsubscribe((self.peer, sender));
            }
        }
        for (_, r) in self.readers.drain(..) {
            r.abort();
        }
        drop_remotes(self.peer);
    }
}
