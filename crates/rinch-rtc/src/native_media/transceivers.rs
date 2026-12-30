//! The app's mirror of each peer's transceivers, and the track
//! and transceiver calls answered from it.

use super::*;

/// What the app's side knows of a peer's transceivers. The worker fills
/// in what negotiation decides (mid, current direction); the app's calls
/// are answered from here without a round trip.
#[derive(Debug, Clone)]
pub(crate) struct TxMirror {
    pub(crate) key: u64,
    pub(crate) sender: u64,
    pub(crate) kind: MediaKind,
    pub(crate) direction: Direction,
    pub(crate) current: Option<Direction>,
    pub(crate) mid: Option<String>,
    pub(crate) stopped: bool,
}

static MIRRORS: Mutex<Option<HashMap<u64, Vec<TxMirror>>>> = Mutex::new(None);

/// Read or change `peer`'s mirror; `None` for a peer that is closed or shut.
pub(crate) fn with_mirror<R>(peer: u64, f: impl FnOnce(&mut Vec<TxMirror>) -> R) -> Option<R> {
    if is_shut(peer) {
        return None;
    }
    let mut m = MIRRORS.lock().unwrap_or_else(|e| e.into_inner());
    m.as_mut()?.get_mut(&peer).map(f)
}

/// The app side's part of a peer being made: its mirror, from now until
/// [`peer_closed_here`]. Made nowhere else, so nothing that comes after the
/// close (a call on a handle, the worker's last look) brings it back.
pub(crate) fn peer_made_here(peer: u64) {
    let mut m = MIRRORS.lock().unwrap_or_else(|e| e.into_inner());
    m.get_or_insert_with(HashMap::new).insert(peer, Vec::new());
}

fn drop_mirror(peer: u64) {
    let mut m = MIRRORS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(map) = m.as_mut() {
        map.remove(&peer);
    }
}

thread_local! {
    /// (peer, sender key) → the local track it carries (for set_max_bitrate).
    static SENDING: RefCell<HashMap<(u64, u64), u64>> = RefCell::new(HashMap::new());
}

pub(crate) fn add_track(p: u64, l: u64, s: u64, t: u64) -> Result<(), RtcError> {
    let source =
        local_source(l).ok_or_else(|| RtcError::InvalidState("the track is not open".into()))?;
    let kind = source.kind;
    let open = with_mirror(p, |m| {
        m.push(TxMirror {
            key: t,
            sender: s,
            kind,
            direction: Direction::SendRecv,
            current: None,
            mid: None,
            stopped: false,
        })
    });
    if open.is_some() {
        SENDING.with(|m| m.borrow_mut().insert((p, s), l));
    }
    crate::native::post_media(
        p,
        MediaCmd::AddTrack {
            sender: s,
            tx: t,
            source,
        },
    );
    Ok(())
}

pub(crate) fn add_transceiver(
    p: u64,
    k: MediaKind,
    d: Direction,
    s: u64,
    t: u64,
) -> Result<(), RtcError> {
    with_mirror(p, |m| {
        m.push(TxMirror {
            key: t,
            sender: s,
            kind: k,
            direction: d,
            current: None,
            mid: None,
            stopped: false,
        })
    });
    crate::native::post_media(
        p,
        MediaCmd::AddTransceiver {
            kind: k,
            direction: d,
            sender: s,
            tx: t,
        },
    );
    Ok(())
}

pub(crate) fn transceivers(p: u64) -> Vec<(u64, u64, MediaKind)> {
    with_mirror(p, |m| m.iter().map(|t| (t.key, t.sender, t.kind)).collect()).unwrap_or_default()
}

pub(crate) fn replace_track(
    p: u64,
    s: u64,
    l: Option<u64>,
) -> impl std::future::Future<Output = Result<(), RtcError>> + 'static {
    let started = (|| {
        // On a thread that does not have the peer nothing could answer: refused
        // before the worker is told anything.
        crate::registry::with_peer(p, |_| ()).ok_or(RtcError::Closed)?;
        let source = match l {
            Some(l) => Some(
                local_source(l)
                    .ok_or_else(|| RtcError::InvalidState("the track is not open".into()))?,
            ),
            None => None,
        };
        let req = crate::registry::new_request(p);
        // Not for a peer that is closing: `peer_closed_here` has been.
        if with_mirror(p, |_| ()).is_some() {
            match l {
                Some(l) => SENDING.with(|m| m.borrow_mut().insert((p, s), l)),
                None => SENDING.with(|m| m.borrow_mut().remove(&(p, s))),
            };
        }
        crate::native::post_media(
            p,
            MediaCmd::ReplaceTrack {
                req,
                sender: s,
                source,
            },
        );
        Ok(req)
    })();
    async move {
        let req = started?;
        crate::registry::reply(p, req).await.map(|_| ())
    }
}

pub(crate) fn set_max_bitrate(p: u64, s: u64, bps: Option<u32>) {
    let Some(l) = SENDING.with(|m| m.borrow().get(&(p, s)).copied()) else {
        return;
    };
    if let Some(src) = local_source(l)
        && let Ok(mut c) = src.caps.lock()
        // The local track outlives a `shutdown()`, and nothing would take a
        // shut peer's cap off it again. Asked under the lock: the worker
        // takes a peer's caps off under it once the peer is shut.
        && !is_shut(p)
    {
        match bps {
            Some(b) => c.insert((p, s), b.max(30_000)),
            None => c.remove(&(p, s)),
        };
    }
}

pub(crate) fn transceiver_mid(p: u64, t: u64) -> Option<String> {
    with_mirror(p, |m| {
        m.iter().find(|x| x.key == t).and_then(|x| x.mid.clone())
    })
    .flatten()
}

pub(crate) fn transceiver_direction(p: u64, t: u64) -> Direction {
    with_mirror(p, |m| {
        m.iter()
            .find(|x| x.key == t && !x.stopped)
            .map(|x| x.direction)
    })
    .flatten()
    .unwrap_or(Direction::Inactive)
}

pub(crate) fn set_transceiver_direction(p: u64, t: u64, d: Direction) {
    let ok = with_mirror(p, |m| {
        m.iter_mut()
            .find(|x| x.key == t && !x.stopped)
            .map(|x| x.direction = d)
    })
    .flatten();
    if ok.is_some() {
        crate::native::post_media(
            p,
            MediaCmd::SetDirection {
                tx: t,
                direction: d,
            },
        );
    }
}

pub(crate) fn transceiver_current_direction(p: u64, t: u64) -> Option<Direction> {
    with_mirror(p, |m| m.iter().find(|x| x.key == t).and_then(|x| x.current)).flatten()
}

pub(crate) fn stop_transceiver(p: u64, t: u64) {
    with_mirror(p, |m| {
        if let Some(x) = m.iter_mut().find(|x| x.key == t) {
            x.stopped = true;
        }
    });
    crate::native::post_media(p, MediaCmd::StopTransceiver { tx: t });
}

pub(crate) fn transceiver_sender(p: u64, t: u64) -> Option<u64> {
    with_mirror(p, |m| m.iter().find(|x| x.key == t).map(|x| x.sender)).flatten()
}

/// The app side's part of a peer closing (on the peer's thread).
pub(crate) fn peer_closed_here(p: u64) {
    drop_mirror(p);
    let _ = SENDING.try_with(|m| m.borrow_mut().retain(|(peer, _), _| *peer != p));
}
