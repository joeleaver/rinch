//! The peer's task: works the signalling queue in order, one call at a time
//! (see the module docs of `wasm.rs`).

use std::task::Poll;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    RtcIceCandidateInit, RtcIceGatheringState, RtcOfferOptions, RtcPeerConnection, RtcSdpType,
    RtcSessionDescriptionInit,
};

use super::{GATHER_WAITS, GatherWait, Op, Queue, js_err, settle_gather};
use crate::registry::{self, Event};
use crate::{Description, RtcError, SdpKind};

async fn next_op(queue: &Queue) -> Option<Op> {
    std::future::poll_fn(|cx| {
        let mut q = queue.borrow_mut();
        if q.closed {
            return Poll::Ready(None);
        }
        match q.ops.pop_front() {
            Some(op) => Poll::Ready(Some(op)),
            None => {
                q.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    })
    .await
}

pub(super) async fn work(
    id: u64,
    pc: RtcPeerConnection,
    queue: Queue,
    trickle: bool,
    gather: GatherWait,
) {
    while let Some(op) = next_op(&queue).await {
        match op {
            Op::Offer { req, restart } => {
                let result = describe(&pc, SdpKind::Offer, restart, trickle, &gather).await;
                registry::dispatch(
                    id,
                    Event::Reply {
                        req,
                        result: result.map(Some),
                    },
                );
            }
            Op::Answer { req } => {
                let result = describe(&pc, SdpKind::Answer, false, trickle, &gather).await;
                registry::dispatch(
                    id,
                    Event::Reply {
                        req,
                        result: result.map(Some),
                    },
                );
            }
            Op::Remote { req, description } => {
                let rollback = description.kind == SdpKind::Rollback;
                let init = RtcSessionDescriptionInit::new(match description.kind {
                    SdpKind::Offer => RtcSdpType::Offer,
                    SdpKind::Answer => RtcSdpType::Answer,
                    _ => RtcSdpType::Rollback,
                });
                if !rollback {
                    init.set_sdp(&description.sdp);
                }
                // A rollback undoes whichever offer is pending: ours through
                // setLocalDescription, theirs through setRemoteDescription.
                let promise = if rollback
                    && pc.signaling_state() == web_sys::RtcSignalingState::HaveLocalOffer
                {
                    pc.set_local_description(&init)
                } else {
                    pc.set_remote_description(&init)
                };
                let result = JsFuture::from(promise)
                    .await
                    .map(|_| None)
                    .map_err(|e| RtcError::Sdp(js_err(&e)));
                registry::dispatch(id, Event::Reply { req, result });
            }
            Op::Candidate(c) => {
                let promise = match &c {
                    Some(c) => {
                        let init = RtcIceCandidateInit::new(&c.candidate);
                        init.set_sdp_mid(c.sdp_mid.as_deref());
                        init.set_sdp_m_line_index(c.sdp_m_line_index);
                        pc.add_ice_candidate_with_opt_rtc_ice_candidate_init(Some(&init))
                    }
                    None => pc.add_ice_candidate_with_opt_rtc_ice_candidate_init(None),
                };
                if let Err(e) = JsFuture::from(promise).await {
                    registry::dispatch(id, Event::Error(RtcError::Candidate(js_err(&e))));
                }
            }
        }
    }
}

/// createOffer/createAnswer + setLocalDescription; with Complete gathering,
/// wait for it to finish and return the SDP that carries the candidates.
async fn describe(
    pc: &RtcPeerConnection,
    kind: SdpKind,
    restart: bool,
    trickle: bool,
    gather: &GatherWait,
) -> Result<Description, RtcError> {
    let created = match kind {
        SdpKind::Offer => {
            let opts = RtcOfferOptions::new();
            opts.set_ice_restart(restart);
            pc.create_offer_with_rtc_offer_options(&opts)
        }
        _ => pc.create_answer(),
    };
    let desc = JsFuture::from(created)
        .await
        .map_err(|e| RtcError::InvalidState(js_err(&e)))?;
    let init: RtcSessionDescriptionInit = desc.unchecked_into();
    JsFuture::from(pc.set_local_description(&init))
        .await
        .map_err(|e| RtcError::Sdp(js_err(&e)))?;
    if !trickle {
        gathering_complete(pc, gather).await;
    }
    let sdp = pc
        .local_description()
        .map(|d| d.sdp())
        .or_else(|| init.get_sdp())
        .unwrap_or_default();
    Ok(Description { kind, sdp })
}

/// Resolve once `iceGatheringState` is `complete`, or once the peer closes
/// (`close` settles the wait).
async fn gathering_complete(pc: &RtcPeerConnection, gather: &GatherWait) {
    if pc.ice_gathering_state() == RtcIceGatheringState::Complete {
        return;
    }
    let (pc2, slot) = (pc.clone(), gather.clone());
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        let (pc3, slot3) = (pc2.clone(), slot.clone());
        let cb = Closure::<dyn FnMut(JsValue)>::new(move |_e: JsValue| {
            if pc3.ice_gathering_state() == RtcIceGatheringState::Complete {
                settle_gather(&pc3, &slot3);
            }
        });
        let _ = pc2.add_event_listener_with_callback(
            "icegatheringstatechange",
            cb.as_ref().unchecked_ref(),
        );
        // One wait per peer at a time: the peer's ops run in order.
        *slot.borrow_mut() = Some((resolve, cb));
        GATHER_WAITS.with(|n| n.set(n.get() + 1));
    });
    let _ = JsFuture::from(promise).await;
}
