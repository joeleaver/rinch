//! The values signalling carries ([`Description`], [`IceCandidate`]) and the
//! states a peer and a channel report.

// ------------------------------------------------------------- signalling

/// Whether a [`Description`] is an offer, an answer or a rollback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
#[non_exhaustive]
pub enum SdpKind {
    Offer,
    Answer,
    /// Undo the pending offer, ours or theirs, back to `Stable`
    /// ([`Description::rollback`], given to `set_remote_description`).
    /// Perfect negotiation rarely needs it: a polite peer's
    /// `set_remote_description(their_offer)` rolls its own offer back by
    /// itself. Web now; desktop returns an error until the native media PR.
    Rollback,
}

/// Where the offer/answer exchange stands (`RTCSignalingState`), as
/// [`Peer::signaling_state`](crate::Peer::signaling_state) reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SignalingState {
    /// No exchange in progress.
    Stable,
    /// We are making an offer, or made one and wait for the answer.
    HaveLocalOffer,
    /// Their offer is set; we owe an answer.
    HaveRemoteOffer,
    Closed,
}

/// An SDP offer or answer, to carry to the other side.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Description {
    pub kind: SdpKind,
    pub sdp: String,
}

impl Description {
    /// An offer.
    pub fn offer(sdp: impl Into<String>) -> Self {
        Self {
            kind: SdpKind::Offer,
            sdp: sdp.into(),
        }
    }

    /// An answer.
    pub fn answer(sdp: impl Into<String>) -> Self {
        Self {
            kind: SdpKind::Answer,
            sdp: sdp.into(),
        }
    }
    /// A rollback (no SDP).
    pub fn rollback() -> Self {
        Self {
            kind: SdpKind::Rollback,
            sdp: String::new(),
        }
    }
}

/// An ICE candidate: the browser's `RTCIceCandidateInit`, which is what
/// signalling channels carry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct IceCandidate {
    /// The `candidate:` attribute string.
    pub candidate: String,
    pub sdp_mid: Option<String>,
    pub sdp_m_line_index: Option<u16>,
}

/// A peer's connection state (`RTCPeerConnectionState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerState {
    New,
    Connecting,
    Connected,
    /// Transient: connectivity checks are failing, and the stack keeps
    /// trying. It may return to `Connected` by itself.
    Disconnected,
    /// ICE gave up. Only an ICE restart ([`Peer::restart_ice`](crate::Peer::restart_ice)) or a new
    /// peer recovers.
    Failed,
    /// Final.
    Closed,
}

/// A channel's state (`RTCDataChannelState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelState {
    Connecting,
    Open,
    Closing,
    Closed,
}
