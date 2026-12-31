//! Native backend: webrtc-rs 0.21 on one worker thread.
//!
//! The first [`new_peer`] starts a thread, `rinch-rtc`, that runs a
//! current-thread tokio runtime for the life of the process. Every peer
//! lives there as one task that owns its webrtc-rs `PeerConnection` and
//! works through its own command queue in order, so a peer's calls keep the
//! order the app made them in, and a slow one (an offer waiting for
//! gathering) holds up only that peer. Each channel has a task forwarding its
//! events.
//!
//! Everything reaches the thread that made the peer as a
//! [`registry::Event`](crate::registry::Event), through [`route`]; only ids and
//! `Send` payloads cross. The design (and the spike it rests on) is in
//! `docs/design/webrtc-data-channels.md`, section 3.3.
//!
//! This module holds the worker thread, its commands and the surface the
//! peers' threads call; a peer's own task is in `peer`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use tokio::sync::mpsc;
use webrtc::data_channel::DataChannel;

mod peer;
mod route;

use peer::peer_task;

pub(crate) use route::{Route, emit, misplaced};

use crate::registry::Event;
use crate::shutdown::is_shut;
use crate::{ChannelOptions, Description, IceCandidate, RtcConfig, RtcError};

/// Commands from the threads that have peers.
enum Cmd {
    New {
        id: u64,
        config: RtcConfig,
    },
    Peer {
        id: u64,
        cmd: PeerCmd,
    },
    /// `shutdown()`, or the process is exiting (an `atexit` handler): close
    /// every peer that is shut, so the far ends see the association end rather
    /// than waiting for ICE to time out, and TURN allocations are released.
    /// `ack` once done.
    Shutdown {
        ack: std::sync::mpsc::Sender<()>,
    },
}

/// One peer's commands, handled in order by its task.
enum PeerCmd {
    Channel {
        key: u64,
        label: String,
        options: ChannelOptions,
    },
    Offer {
        req: u64,
        restart: bool,
    },
    Answer {
        req: u64,
    },
    Remote {
        req: u64,
        description: Description,
    },
    Candidate(Option<IceCandidate>),
    Send {
        key: u64,
        bytes: Vec<u8>,
    },
    LowThreshold {
        key: u64,
        bytes: usize,
    },
    CloseChannel {
        key: u64,
    },
    /// From the peer's own handler: a channel the remote side opened.
    Adopt {
        key: u64,
        dc: Arc<dyn DataChannel>,
    },
    Close {
        notify: bool,
        done: Option<tokio::sync::oneshot::Sender<()>>,
    },
    /// Test hook: the channel's settings as webrtc-rs holds them.
    Inspect {
        key: u64,
        reply: std::sync::mpsc::Sender<Option<ChannelSettings>>,
    },
    /// Test hook: whether a local / remote description is pending (an
    /// offer made or taken and not yet answered), as webrtc-rs holds it.
    Pending {
        reply: std::sync::mpsc::Sender<(bool, bool)>,
    },
    /// Audio and video (the `media` feature).
    #[cfg(feature = "media-core")]
    Media(crate::native_media::MediaCmd),
    /// From the peer's own handler: a remote track arrived.
    #[cfg(feature = "media-core")]
    RemoteTrack(Arc<dyn webrtc::media_stream::track_remote::TrackRemote>),
}

use crate::ChannelSettings;

static WORKER: OnceLock<mpsc::UnboundedSender<Cmd>> = OnceLock::new();

fn worker() -> Result<&'static mpsc::UnboundedSender<Cmd>, RtcError> {
    if let Some(tx) = WORKER.get() {
        return Ok(tx);
    }
    // Peers may be made on several threads at once: one of them starts it.
    static STARTING: Mutex<()> = Mutex::new(());
    let _starting = STARTING.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(tx) = WORKER.get() {
        return Ok(tx);
    }
    let (tx, rx) = mpsc::unbounded_channel();
    let spawned = std::thread::Builder::new()
        .name("rinch-rtc".into())
        .spawn(move || run(rx));
    match spawned {
        Ok(_) => {
            let tx = WORKER.get_or_init(|| tx);
            // SAFETY: registering a plain `extern "C" fn` with no captures.
            unsafe {
                libc::atexit(shut_down_at_exit);
            }
            Ok(tx)
        }
        Err(e) => Err(RtcError::Internal(format!(
            "could not start the rinch-rtc worker: {e}"
        ))),
    }
}

fn post(id: u64, cmd: PeerCmd) {
    let sent = WORKER
        .get()
        .is_some_and(|tx| tx.send(Cmd::Peer { id, cmd }).is_ok());
    if !sent {
        // The worker is gone (it does not exit, so it panicked): say so
        // rather than hang. Deferred, so no callback runs inside the call
        // that posted.
        emit(
            id,
            Event::Error(RtcError::Internal(
                "the rinch-rtc worker has stopped".into(),
            )),
        );
        emit(id, Event::Closed);
    }
}

/// Post a media command to peer `id`'s task.
#[cfg(feature = "media-core")]
pub(crate) fn post_media(id: u64, cmd: crate::native_media::MediaCmd) {
    post(id, PeerCmd::Media(cmd));
}

/// How long process exit waits for the worker to close every peer.
const EXIT_GRACE: Duration = Duration::from_millis(500);

/// `atexit`: close every peer before the process goes (design record 1.5).
/// Without it the far end of a peer still open at exit hears nothing until
/// its ICE consent checks time out. A process killed outright (SIGKILL, a
/// crash) still closes nothing.
extern "C" fn shut_down_at_exit() {
    crate::shutdown::raise();
    close_shut_peers();
    #[cfg(feature = "media-core")]
    crate::native_media::close_output_at_exit();
}

/// Have the worker close every peer that is shut, and wait until it has sent
/// the closes, those already on their way included (at most [`EXIT_GRACE`] plus
/// a little). The worker waits for none of the app's threads. A no-op when no
/// peer was ever made.
pub(crate) fn close_shut_peers() {
    if let Some(tx) = WORKER.get() {
        let (ack, done) = std::sync::mpsc::channel();
        if tx.send(Cmd::Shutdown { ack }).is_ok() {
            let _ = done.recv_timeout(EXIT_GRACE + Duration::from_millis(100));
        }
    }
}

// --------------------------------------------- what the peers' threads call

pub(crate) fn new_peer(id: u64, config: &RtcConfig) -> Result<(), RtcError> {
    let worker = worker()?;
    // Before the worker hears of the peer, and dropped by `close`. A peer that
    // was never made is not closed, so a failure here leaves none.
    #[cfg(feature = "media-core")]
    crate::native_media::peer_made_here(id);
    worker
        .send(Cmd::New {
            id,
            config: config.clone(),
        })
        .map_err(|_| {
            #[cfg(feature = "media-core")]
            crate::native_media::peer_closed_here(id);
            RtcError::Internal("the rinch-rtc worker has stopped".into())
        })
}

/// Returns the stream id when it is known now: a negotiated channel's
/// (webrtc-rs 0.21 never reports an in-band one's).
pub(crate) fn create_channel(
    id: u64,
    key: u64,
    label: String,
    options: ChannelOptions,
) -> Option<u16> {
    let sid = options.negotiated;
    post(
        id,
        PeerCmd::Channel {
            key,
            label,
            options,
        },
    );
    sid
}

pub(crate) fn create_offer(id: u64, req: u64, restart: bool) {
    post(id, PeerCmd::Offer { req, restart });
}

pub(crate) fn create_answer(id: u64, req: u64) {
    post(id, PeerCmd::Answer { req });
}

pub(crate) fn set_remote(id: u64, req: u64, description: Description) {
    post(id, PeerCmd::Remote { req, description });
}

pub(crate) fn add_candidate(id: u64, candidate: Option<IceCandidate>) {
    post(id, PeerCmd::Candidate(candidate));
}

pub(crate) fn send(id: u64, key: u64, bytes: Vec<u8>) {
    post(id, PeerCmd::Send { key, bytes });
}

pub(crate) fn set_low_threshold(id: u64, key: u64, bytes: usize) {
    post(id, PeerCmd::LowThreshold { key, bytes });
}

pub(crate) fn close_channel(id: u64, key: u64) {
    post(id, PeerCmd::CloseChannel { key });
}

/// Close peer `id`. `notify`: report the final [`Event::Closed`] (an
/// explicit `close()`); otherwise the peer's registry entry is already gone
/// (a drop, an unmount) and nothing is reported.
pub(crate) fn close(id: u64, notify: bool) {
    #[cfg(feature = "media-core")]
    crate::native_media::peer_closed_here(id);
    if let Some(tx) = WORKER.get() {
        let _ = tx.send(Cmd::Peer {
            id,
            cmd: PeerCmd::Close { notify, done: None },
        });
    }
}

// ------------------------------------------------------------ test hooks

/// What rinch-rtc's tests change about every peer created after the call.
#[derive(Debug, Clone, Default)]
struct Overrides {
    bind: Option<Vec<String>>,
    ice_timeouts: Option<(Duration, Duration, Duration)>,
}

static OVERRIDES: Mutex<Overrides> = Mutex::new(Overrides {
    bind: None,
    ice_timeouts: None,
});

pub mod testing {
    //! Hooks for rinch-rtc's own tests (`#[doc(hidden)]`, not API).
    use std::time::Duration;

    /// Bind new peers' sockets to these addresses (default `0.0.0.0:0`).
    /// Tests bind `127.0.0.1:0`: webrtc-rs leaves loopback out of the
    /// candidates it gathers from a wildcard bind.
    pub fn set_bind_addrs(addrs: &[&str]) {
        super::OVERRIDES.lock().unwrap().bind = Some(addrs.iter().map(|s| s.to_string()).collect());
    }

    /// Shorten new peers' ICE timers, so a test of `Disconnected`/`Failed`
    /// takes seconds.
    pub fn set_ice_timeouts(disconnected: Duration, failed: Duration, keepalive: Duration) {
        super::OVERRIDES.lock().unwrap().ice_timeouts = Some((disconnected, failed, keepalive));
    }

    /// Put back what [`set_bind_addrs`] and [`set_ice_timeouts`] changed:
    /// new peers bind and time out as an app's do. The hooks are
    /// process-wide, and several tests share a process.
    pub fn clear_overrides() {
        *super::OVERRIDES.lock().unwrap() = super::Overrides::default();
    }

    pub use crate::ChannelSettings;

    /// Whether webrtc-rs holds a pending local / remote description for
    /// `peer` (blocks up to 5 s).
    pub fn pending_descriptions(peer: &crate::Peer) -> Option<(bool, bool)> {
        let (reply, rx) = std::sync::mpsc::channel();
        super::post(peer.id(), super::PeerCmd::Pending { reply });
        rx.recv_timeout(Duration::from_secs(5)).ok()
    }

    /// The channel's settings as webrtc-rs holds them, asked of the worker
    /// directly (blocks up to 5 s; no pumping needed).
    pub fn channel_settings(channel: &crate::Channel) -> Option<ChannelSettings> {
        let (reply, rx) = std::sync::mpsc::channel();
        super::post(
            channel.peer,
            super::PeerCmd::Inspect {
                key: channel.key,
                reply,
            },
        );
        rx.recv_timeout(Duration::from_secs(5)).ok().flatten()
    }
}

// --------------------------------------------------------------- worker

fn run(mut rx: mpsc::UnboundedReceiver<Cmd>) {
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            tracing::error!("rinch-rtc: could not build the worker runtime: {e}");
            return;
        }
    };
    rt.block_on(async move {
        let mut peers: HashMap<u64, mpsc::UnboundedSender<PeerCmd>> = HashMap::new();
        // Closes already on their way (close(), a drop, an unmount): a
        // Shutdown must wait for these too, or a `close(); exit()` dies
        // before the close is sent.
        let mut closing: Vec<tokio::sync::oneshot::Receiver<()>> = Vec::new();
        while let Some(cmd) = rx.recv().await {
            match cmd {
                // Its thread was still making it as `shutdown()` was called.
                Cmd::New { id, .. } if is_shut(id) => {}
                Cmd::New { id, config } => {
                    let (tx, prx) = mpsc::unbounded_channel();
                    let task = tokio::spawn(peer_task(id, config, prx, tx.clone()));
                    // A panic in the stack ends only this peer, audibly.
                    tokio::spawn(async move {
                        if let Err(e) = task.await
                            && e.is_panic()
                        {
                            emit(
                                id,
                                Event::Error(RtcError::Internal(
                                    "the peer's task panicked in the WebRTC stack".into(),
                                )),
                            );
                            emit(id, Event::Closed);
                        }
                    });
                    peers.insert(id, tx);
                }
                Cmd::Shutdown { ack } => {
                    let mut waits = std::mem::take(&mut closing);
                    for (_, tx) in peers.extract_if(|id, _| is_shut(*id)) {
                        let (done, wait) = tokio::sync::oneshot::channel();
                        if tx
                            .send(PeerCmd::Close {
                                notify: false,
                                done: Some(done),
                            })
                            .is_ok()
                        {
                            waits.push(wait);
                        }
                    }
                    let all = async {
                        for w in waits {
                            let _ = w.await;
                        }
                    };
                    let _ = tokio::time::timeout(EXIT_GRACE, all).await;
                    let _ = ack.send(());
                }
                Cmd::Peer { id, cmd } => {
                    let cmd = match cmd {
                        PeerCmd::Close { notify, done: None } => {
                            let (done, wait) = tokio::sync::oneshot::channel();
                            closing.retain_mut(|w| {
                                matches!(
                                    w.try_recv(),
                                    Err(tokio::sync::oneshot::error::TryRecvError::Empty)
                                )
                            });
                            closing.push(wait);
                            PeerCmd::Close {
                                notify,
                                done: Some(done),
                            }
                        }
                        other => other,
                    };
                    let last = matches!(cmd, PeerCmd::Close { .. });
                    if let Some(tx) = peers.get(&id) {
                        let _ = tx.send(cmd);
                    }
                    if last {
                        peers.remove(&id);
                    }
                }
            }
        }
    });
}
