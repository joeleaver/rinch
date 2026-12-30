//! [`Peer`]: one peer connection, its signalling calls and its callbacks.

use std::future::Future;
use std::rc::{Rc, Weak};

use crate::registry::{self, ChannelEntry, with_peer};
use crate::{
    Channel, ChannelOptions, ChannelState, Description, IceCandidate, MAX_SEND_BUFFER_LIMIT,
    PeerState, RtcConfig, RtcError, SdpKind, SignalingState, backend, config::validate, next_id,
};

// -------------------------------------------------------------------- Peer

pub(crate) struct PeerInner {
    pub(crate) id: u64,
}

impl Drop for PeerInner {
    fn drop(&mut self) {
        backend::close(self.id, false);
        registry::remove_peer(self.id);
    }
}

/// One peer connection (`RTCPeerConnection`): one per remote party, any
/// number per app.
///
/// `!Send`: it lives on the thread that made it, with its callbacks (see the
/// [crate docs](crate#threading)). Cheap to clone;
/// it closes when [`close`](Self::close) is called, when the last clone
/// drops, or, for a peer created during a render, when that component
/// unmounts (see the [crate docs](crate#lifetime-cancel-on-unmount-with-an-opt-out)).
#[derive(Clone)]
pub struct Peer {
    pub(crate) inner: Rc<PeerInner>,
}

/// A [`Peer`] that does not keep it alive; for callbacks that need their own
/// peer.
#[derive(Clone)]
pub struct WeakPeer(Weak<PeerInner>);

impl WeakPeer {
    /// The peer, if it is still alive.
    pub fn upgrade(&self) -> Option<Peer> {
        self.0.upgrade().map(|inner| Peer { inner })
    }
}

impl std::fmt::Debug for Peer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Peer")
            .field("id", &self.inner.id)
            .field("state", &self.state())
            .finish()
    }
}

impl Peer {
    /// A new peer. Fails for a malformed ICE server URL, or when the
    /// platform refuses (on native: the worker could not start).
    pub fn new(config: RtcConfig) -> Result<Peer, RtcError> {
        validate(&config)?;
        let id = next_id();
        registry::insert_peer(id);
        if let Err(e) = backend::new_peer(id, &config) {
            registry::remove_peer(id);
            return Err(e);
        }
        // Cancel on unmount (design record 1.5). One cleanup per peer: peers
        // are made once per connection, not per keystroke.
        rinch_core::reactive::on_cleanup(move || {
            backend::close(id, false);
            registry::remove_peer(id);
        });
        Ok(Peer {
            inner: Rc::new(PeerInner { id }),
        })
    }

    pub(crate) fn id(&self) -> u64 {
        self.inner.id
    }

    /// A handle that does not keep the peer alive.
    pub fn downgrade(&self) -> WeakPeer {
        WeakPeer(Rc::downgrade(&self.inner))
    }

    /// Where the offer/answer exchange stands. An offer still being made
    /// (`create_offer` called, not yet resolved) already counts as
    /// `HaveLocalOffer`, so in perfect negotiation an incoming offer
    /// collides exactly when this is not `Stable`; no "making an offer"
    /// flag of the app's own is needed (see the guide's "Glare").
    pub fn signaling_state(&self) -> SignalingState {
        registry::signaling_state(self.id())
    }

    /// The connection state. `Closed` once [`close`](Self::close) was called.
    pub fn state(&self) -> PeerState {
        with_peer(self.id(), |e| {
            if e.closing {
                PeerState::Closed
            } else {
                e.state
            }
        })
        .unwrap_or(PeerState::Closed)
    }

    fn live(&self) -> Result<(), RtcError> {
        match with_peer(self.id(), |e| e.closing) {
            Some(false) => Ok(()),
            _ => Err(RtcError::Closed),
        }
    }

    /// Create an offer and set it as the local description; resolves to the
    /// SDP to send. Queued now; the future waits for the result.
    ///
    /// After [`restart_ice`](Self::restart_ice), this offer restarts ICE.
    pub fn create_offer(&self) -> impl Future<Output = Result<Description, RtcError>> + 'static {
        let id = self.id();
        let queued = self.live().map(|()| {
            let restart = with_peer(id, |e| std::mem::take(&mut e.restart)).unwrap_or(false);
            let req = registry::new_request(id);
            registry::signaling_request(id, req, registry::SignalingOp::Offer);
            backend::create_offer(id, req, restart);
            req
        });
        async move {
            let req = queued?;
            expect_description(registry::reply(id, req).await)
        }
    }

    /// Create an answer to the remote offer and set it as the local
    /// description; resolves to the SDP to send.
    pub fn create_answer(&self) -> impl Future<Output = Result<Description, RtcError>> + 'static {
        let id = self.id();
        let queued = self.live().map(|()| {
            let req = registry::new_request(id);
            registry::signaling_request(id, req, registry::SignalingOp::Answer);
            backend::create_answer(id, req);
            req
        });
        async move {
            let req = queued?;
            expect_description(registry::reply(id, req).await)
        }
    }

    /// Set the other side's offer or answer. Once it has been applied,
    /// the remote candidates held so far are added, in the order they
    /// arrived; if it fails, they stay held for the next one.
    pub fn set_remote_description(
        &self,
        description: Description,
    ) -> impl Future<Output = Result<(), RtcError>> + 'static {
        let id = self.id();
        let queued = self.live().map(|()| {
            let req = registry::new_request(id);
            registry::signaling_request(id, req, registry::SignalingOp::Remote(description.kind));
            // Held candidates go out when this succeeds (registry::dispatch,
            // on its reply), whether or not the caller awaits the future. A
            // rollback applies no remote description.
            if description.kind != SdpKind::Rollback {
                let advertised = advertised_max_message_size(&description.sdp);
                with_peer(id, |e| e.remote_pending.push((req, advertised)));
            }
            backend::set_remote(id, req, description);
            req
        });
        async move {
            let req = queued?;
            registry::reply(id, req).await.map(|_| ())
        }
    }

    /// Add a remote candidate, or `None` for the remote end-of-candidates.
    /// Held until a remote description is set. A candidate the stack refuses
    /// is reported through [`on_error`](Self::on_error).
    pub fn add_ice_candidate(&self, candidate: Option<IceCandidate>) {
        let id = self.id();
        let forward = with_peer(id, |e| {
            if e.closing {
                None
            } else if e.has_remote {
                Some(candidate)
            } else {
                e.early.push(candidate);
                None
            }
        })
        .flatten();
        if let Some(c) = forward {
            backend::add_candidate(id, c);
        }
    }

    /// Make the next [`create_offer`](Self::create_offer) an ICE restart
    /// (new credentials, candidates regathered). Send that offer to the
    /// other side as usual; the channels survive a restart that succeeds.
    pub fn restart_ice(&self) {
        with_peer(self.id(), |e| e.restart = true);
    }

    /// Create a data channel. An in-band one (`negotiated: None`) is
    /// announced to the other side; declare at least one channel before
    /// [`create_offer`](Self::create_offer) so the offer carries the data
    /// section.
    pub fn create_data_channel(
        &self,
        label: &str,
        options: ChannelOptions,
    ) -> Result<Channel, RtcError> {
        self.live()?;
        let id = self.id();
        if let Some(sid) = options.negotiated {
            let taken = with_peer(id, |e| {
                e.channels
                    .values()
                    .any(|c| c.id == Some(sid) && c.state != ChannelState::Closed)
            });
            if taken == Some(true) {
                return Err(RtcError::InvalidState(format!(
                    "stream id {sid} is already used by another open channel on this peer"
                )));
            }
        }
        let key = next_id();
        with_peer(id, |e| {
            e.channels.insert(
                key,
                ChannelEntry::new(
                    label.to_string(),
                    options.negotiated,
                    options.send_buffer_limit.min(MAX_SEND_BUFFER_LIMIT),
                ),
            )
        });
        // The id the stack gave it, if it says at once (the web assigns an
        // in-band channel's as soon as the DTLS role is known), so the
        // duplicate check above sees it before the channel opens.
        if let Some(sid) = backend::create_channel(id, key, label.to_string(), options) {
            with_peer(id, |e| {
                if let Some(c) = e.channels.get_mut(&key)
                    && c.id.is_none()
                {
                    c.id = Some(sid);
                }
            });
        }
        Ok(Channel { peer: id, key })
    }

    /// Close the peer and every channel. Each open channel's `on_close` and
    /// then `on_connection_state(Closed)` fire once the stack has closed;
    /// TURN allocations are released.
    pub fn close(&self) {
        let id = self.id();
        let first = with_peer(id, |e| !std::mem::replace(&mut e.closing, true));
        if first == Some(true) {
            backend::close(id, true);
        }
    }

    /// A local candidate to send to the other side; `None` once gathering is
    /// complete (end-of-candidates). Not called with [`Gathering::Complete`](crate::Gathering::Complete).
    pub fn on_ice_candidate(&self, cb: impl FnMut(Option<IceCandidate>) + 'static) -> &Self {
        registry::install(self.id(), |e| Some(&mut e.cbs.ice_candidate), Box::new(cb));
        self
    }

    /// The connection state changed.
    pub fn on_connection_state(&self, cb: impl FnMut(PeerState) + 'static) -> &Self {
        registry::install(
            self.id(),
            |e| Some(&mut e.cbs.connection_state),
            Box::new(cb),
        );
        self
    }

    /// The other side opened an in-band channel. Keep the [`Channel`] to use
    /// it; dropping the handle does not close the channel.
    pub fn on_data_channel(&self, cb: impl FnMut(Channel) + 'static) -> &Self {
        registry::install(self.id(), |e| Some(&mut e.cbs.data_channel), Box::new(cb));
        self
    }

    /// ICE candidate errors (an unreachable STUN server, a TURN server
    /// refusing the credentials) and remote candidates the stack refused.
    /// Informational: [`on_connection_state`](Self::on_connection_state)
    /// says whether the peer still connects.
    pub fn on_error(&self, cb: impl FnMut(RtcError) + 'static) -> &Self {
        registry::install(self.id(), |e| Some(&mut e.cbs.error), Box::new(cb));
        self
    }
}

/// Close every peer now, on every thread, and wait (at most about half a second) until the
/// far ends have been told, closes already under way included. On the web
/// it closes every peer at once (the browser sends the closes; there is
/// nothing to wait for). Done
/// automatically at normal process exit on native (see the [crate
/// docs](crate#process-exit)); call it before `std::process::exit` on
/// Windows, or whenever the program is about to stop without returning
/// from `main`. Every peer then reads as `Closed`, silently (no callbacks
/// run for these closes), and a peer used after it does nothing. Another
/// thread's peers read so once that thread next runs its queued callbacks.
pub fn shutdown() {
    // Every peer reads as Closed from here, as after a drop: no callbacks.
    backend::shutdown_all();
}

fn expect_description(r: Result<Option<Description>, RtcError>) -> Result<Description, RtcError> {
    r?.ok_or_else(|| RtcError::Internal("the backend answered no description".into()))
}

/// The `a=max-message-size:` value in an SDP, if it has one.
pub(crate) fn advertised_max_message_size(sdp: &str) -> Option<usize> {
    sdp.lines()
        .find_map(|l| l.trim().strip_prefix("a=max-message-size:"))
        .and_then(|v| v.trim().parse().ok())
}
