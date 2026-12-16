//! How a peer connects: [`RtcConfig`] and its ICE servers, and the check
//! [`Peer::new`](crate::Peer::new) makes of them.

use crate::RtcError;

// ------------------------------------------------------------------ config

/// How a peer connects: which STUN/TURN servers, which candidates, and
/// whether candidates trickle.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RtcConfig {
    /// STUN and TURN servers. Empty: host candidates only, which is enough
    /// to reach a peer with a public address (an ICE-lite server).
    pub ice_servers: Vec<IceServer>,
    /// [`IceTransportPolicy::Relay`] uses TURN candidates only.
    pub ice_transport_policy: IceTransportPolicy,
    /// Trickle candidates, or wait for gathering to finish.
    pub gathering: Gathering,
}

/// A STUN or TURN server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IceServer {
    /// `stun:host[:port]` or `turn:host[:port][?transport=udp]`. On native,
    /// `turns:` and TCP TURN are skipped (design record D11).
    pub urls: Vec<String>,
    /// The TURN username.
    pub username: Option<String>,
    /// The TURN credential.
    pub credential: Option<String>,
}

impl IceServer {
    /// A STUN server.
    pub fn stun(url: impl Into<String>) -> Self {
        Self {
            urls: vec![url.into()],
            username: None,
            credential: None,
        }
    }

    /// A TURN server with long-term credentials.
    pub fn turn(
        url: impl Into<String>,
        username: impl Into<String>,
        credential: impl Into<String>,
    ) -> Self {
        Self {
            urls: vec![url.into()],
            username: Some(username.into()),
            credential: Some(credential.into()),
        }
    }
}

/// Which local candidates a peer uses (`RTCIceTransportPolicy`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IceTransportPolicy {
    /// Host, server-reflexive and relay candidates.
    #[default]
    All,
    /// Relay (TURN) candidates only.
    Relay,
}

/// How local candidates reach the other side.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Gathering {
    /// `create_offer`/`create_answer` return at once, and candidates arrive
    /// through [`Peer::on_ice_candidate`](crate::Peer::on_ice_candidate), ending with `None`.
    #[default]
    Trickle,
    /// `create_offer`/`create_answer` return once gathering has finished,
    /// with every candidate inside the SDP; `on_ice_candidate` is not called.
    Complete,
}

pub(crate) fn validate(config: &RtcConfig) -> Result<(), RtcError> {
    for server in &config.ice_servers {
        if server.urls.is_empty() {
            return Err(RtcError::InvalidState("an ICE server has no URL".into()));
        }
        for url in &server.urls {
            let scheme = url.split(':').next().unwrap_or("");
            if !matches!(scheme, "stun" | "stuns" | "turn" | "turns") || !url.contains(':') {
                return Err(RtcError::InvalidState(format!(
                    "ICE server URL {url:?} is not stun:, stuns:, turn: or turns:"
                )));
            }
            if scheme.starts_with("turn")
                && (server.username.is_none() || server.credential.is_none())
            {
                return Err(RtcError::InvalidState(format!(
                    "TURN server {url:?} needs a username and a credential"
                )));
            }
        }
    }
    Ok(())
}
