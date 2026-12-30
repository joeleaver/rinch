//! Cross-platform WebRTC **data channels** for rinch, with the shape of
//! `rinch-ws`: callbacks on the thread that asked, bytes in and out, one API on web
//! and desktop. Design record: `docs/design/webrtc-data-channels.md`
//! (issue #1896).
//!
//! - **Native** (`cfg(not(target_arch = "wasm32"))`): webrtc-rs 0.21, all
//!   peers on one worker thread running a current-thread tokio runtime.
//!   STUN and TURN (UDP) gathering, trickle ICE, ICE restart.
//! - **Web** (`cfg(target_arch = "wasm32")`): the browser's
//!   `RTCPeerConnection` and `RTCDataChannel`, through web-sys.
//!
//! # Signalling is the app's
//!
//! rinch hands out and takes in plain values: [`Description`] (an SDP offer
//! or answer) and [`IceCandidate`]. Carry them over your own channel, a
//! `rinch-ws` socket or HTTP. A peer that offers:
//!
//! ```ignore
//! use rinch_rtc::*;
//!
//! let peer = Peer::new(RtcConfig {
//!     ice_servers: vec![IceServer::stun("stun:stun.example.org:3478")],
//!     ..Default::default()
//! })?;
//! // Pre-negotiated: the same id and options on both sides.
//! let control = peer.create_data_channel("control", ChannelOptions::negotiated(0, Reliability::Reliable))?;
//! let tick = peer.create_data_channel(
//!     "tick",
//!     ChannelOptions::negotiated(1, Reliability::Unreliable { max_retransmits: 0 }),
//! )?;
//! tick.on_message(move |bytes| world.update(|w| w.apply(&bytes)));
//! control.on_open(move || status.set("connected"));
//!
//! let ws2 = ws.clone();
//! peer.on_ice_candidate(move |c| ws2.send_text(encode_candidate(c)));
//! let (p, ws2) = (peer.clone(), ws.clone());
//! spawn_local(async move {
//!     if let Ok(offer) = p.create_offer().await {
//!         ws2.send_text(encode_offer(offer));
//!     }
//! });
//! // When the answer and the other side's candidates come back:
//! //     spawn_local(async move { let _ = peer.set_remote_description(answer).await; });
//! //     peer.add_ice_candidate(candidate);
//! ```
//!
//! The signalling calls are queued **when they are called**, in call order,
//! and the returned future only waits for the result. A candidate that
//! arrives before any remote description is held until one is set.
//!
//! # Threading
//!
//! A peer, its channels and its tracks belong to the thread that made the
//! peer, and answer there. The callbacks may be `!Send`, and run on that thread
//! in a reactive batch, under the document and context root that registered
//! them. It is an interface thread (the main one, or a `RinchContext`'s own) or,
//! on native, the thread of a `rinch::worker`, whose callbacks run between its
//! messages. On any other thread nothing would run them.
//!
//! - **Used on another thread**, a [`Channel`] (or a remote track, a sender)
//!   reads as closed, [`Channel::send`] answers [`SendError::NotOpen`], and a
//!   callback is dropped; a warning is logged once per peer.
//! - **When its thread ends**, a peer still open is closed: the far side sees
//!   it go, and its callbacks are dropped unrun.
//!
//! # Lifetime: cancel on unmount, with an opt-out
//!
//! A [`Peer`] created **while a component renders** is closed when that
//! component unmounts, silently: its callbacks belong to the component and are
//! gone with it. That releases its sockets and any TURN allocation. Each
//! callback is also pruned on its own registering component's unmount, as in
//! `rinch-ws` (#183).
//!
//! To keep a peer past its component (a lobby connection kept in a store
//! across route changes), create it outside any render or under
//! [`unowned`](rinch_core::reactive::unowned):
//!
//! ```ignore
//! let peer = rinch_core::reactive::unowned(|| Peer::new(config))?;
//! ```
//!
//! Such a peer lives until [`Peer::close`] or until its last clone drops.
//!
//! # Process exit
//!
//! On native, peers still open when the process exits are closed on the
//! way out (and those whose close was already under way are let finish), so
//! the far end sees them go at once rather than when its ICE checks time
//! out. That runs from an `atexit` handler, waiting at most about half a
//! second:
//!
//! - **Linux, macOS, Android:** returning from `main` and
//!   `std::process::exit` both run it.
//! - **Windows:** returning from `main` runs it; `std::process::exit` may not
//!   (it ends the process through `ExitProcess`). Call [`shutdown`] first.
//! - A process killed outright (SIGKILL, a crash) closes nothing.
//!
//! [`shutdown`] does it on demand, on every platform, and ends every track,
//! callback and pending call with the peers.
//!
//! # Without `App::run` (headless)
//!
//! Events reach the peer's thread through rinch-core's main-callback queue. A
//! rinch app's event loop drains it; a program that never runs one (a CLI
//! tool, a test) must drive it itself, on the thread that made the peers:
//!
//! ```ignore
//! rinch_core::register_main_thread();
//! let peer = Peer::new(config)?;
//! loop {
//!     rinch_core::drain_main_callbacks(); // runs callbacks, resolves replies
//!     // ...poll your futures, sleep a little...
//! }
//! ```
//!
//! Until something drains it the queue only grows, payloads included, and
//! the signalling futures do not resolve. (Or install a dispatcher of your
//! own with `rinch_core::set_cross_thread_dispatcher`, as the crate's tests
//! do.) A
//! callback that captures a clone of its own peer keeps it alive; capture a
//! [`WeakPeer`] (from [`Peer::downgrade`]) instead.

mod error;
mod registry;

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
use native as backend;

#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_arch = "wasm32")]
use wasm as backend;

// `media-vp8` adds VP8 to an H.264 choice; `media-core` alone (the gate both
// share) has no H.264 backend and does not build.
#[cfg(all(
    feature = "media-vp8",
    not(any(feature = "media", feature = "media-cisco-openh264"))
))]
compile_error!(
    "rinch-rtc: `media-vp8` adds VP8 to `media` or to `media-cisco-openh264`; turn one of them on \
     too (`features = [\"media\", \"media-vp8\"]` or `[\"media-cisco-openh264\", \"media-vp8\"]`)"
);

#[cfg(feature = "media-core")]
pub mod media;
#[cfg(all(feature = "media-core", not(target_arch = "wasm32")))]
mod native_codec;
#[cfg(all(feature = "media-core", not(target_arch = "wasm32")))]
mod native_media;
#[cfg(all(feature = "media-core", target_arch = "wasm32"))]
mod wasm_media;

pub use error::{RtcError, SendError};

mod channel;
mod config;
mod peer;
mod shutdown;
mod signalling;

pub use channel::{Channel, ChannelOptions, Reliability};
pub use config::{Gathering, IceServer, IceTransportPolicy, RtcConfig};
pub use peer::{Peer, WeakPeer};
pub use shutdown::shutdown;
pub use signalling::{ChannelState, Description, IceCandidate, PeerState, SdpKind, SignalingState};

use std::sync::atomic::{AtomicU64, Ordering};

/// RFC 8841's default when the remote SDP has no `a=max-message-size`.
pub const DEFAULT_MAX_MESSAGE_SIZE: usize = 65_536;

/// The largest message the native backend accepts, and so advertises:
/// 256 KiB, what Chrome advertises.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const NATIVE_MAX_MESSAGE_SIZE: usize = 262_144;

/// The largest [`ChannelOptions::send_buffer_limit`]: 16 MiB (Chromium's
/// send-queue cap). A larger limit is clamped to it. On native it is also
/// webrtc-rs's own per-channel backstop.
pub const MAX_SEND_BUFFER_LIMIT: usize = 16 << 20;

/// [`ChannelOptions::send_buffer_limit`]'s default: 1 MiB.
pub const DEFAULT_SEND_BUFFER_LIMIT: usize = 1 << 20;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// One counter for peer ids, channel keys and request ids, shared with the
/// native worker (which keys channels the remote side opens).
pub(crate) fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

#[doc(hidden)]
pub mod testing {
    //! Hooks for rinch-rtc's own tests. Not API.
    #[cfg(not(target_arch = "wasm32"))]
    pub use crate::native::testing::*;
    #[cfg(all(feature = "media-core", not(target_arch = "wasm32")))]
    pub use crate::native_media::testing::*;
    #[cfg(target_arch = "wasm32")]
    pub use crate::wasm::testing::*;
    #[cfg(all(feature = "media-core", target_arch = "wasm32"))]
    pub use crate::wasm_media::testing::*;
}

/// A channel's settings as the stack holds them (test hook,
/// `testing::channel_settings`).
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelSettings {
    pub ordered: bool,
    pub max_retransmits: Option<u16>,
    pub negotiated: bool,
}

#[cfg(all(test, feature = "media-vp8", target_os = "linux"))]
mod release_tier_tests;
#[cfg(test)]
mod tests;
