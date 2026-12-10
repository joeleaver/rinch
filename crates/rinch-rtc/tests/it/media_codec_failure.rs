//! A video codec that fails reaches the app (#3280): the sending peer's
//! `on_error` hears `RtcError::Media` naming the local track when its
//! encoder cannot be made or its encodes fail, and the receiving peer's
//! names the remote track when its decoder cannot be made. Each failure is
//! told once, and the track stays live, as a browser's does. The failures
//! are injected (`testing::fail_video_codecs`); the source is synthetic.

use crate::common;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use common::init;
use common::media::{Pair, moving_box};
use rinch_rtc::media::{LocalTrack, VideoSourceOptions};
use rinch_rtc::testing::{self, CodecFailure};
use rinch_rtc::{Peer, PeerState};

type Errors = Rc<RefCell<Vec<String>>>;

fn errors(p: &Peer) -> Errors {
    let errors: Errors = Rc::default();
    let e = errors.clone();
    p.on_error(move |err| e.borrow_mut().push(err.to_string()));
    errors
}

fn video(run: &Arc<AtomicBool>) -> LocalTrack {
    let (track, writer) = LocalTrack::video_source(VideoSourceOptions {
        width: 320,
        height: 240,
        fps: 30,
    })
    .unwrap();
    moving_box(writer, 320, 240, 64, run.clone());
    track
}

fn connected(pair: &Pair) {
    pair.negotiate();
    pair.until("connected", || {
        pair.a.state() == PeerState::Connected && pair.b.state() == PeerState::Connected
    });
}

/// One sender-side failure: told once, naming the track; the track stays
/// live; and once the codec works again, it is encoding.
fn sender_side(failure: CodecFailure, says: &str) {
    testing::fail_video_codecs(failure);
    let run = Arc::new(AtomicBool::new(true));
    let track = video(&run);
    let pair = Pair::new();
    let (at_a, at_b) = (errors(&pair.a), errors(&pair.b));
    pair.a.add_track(&track).unwrap();
    connected(&pair);
    pair.until("the sender hears of the failure", || {
        !at_a.borrow().is_empty()
    });
    // Frames keep failing for a second: still one report.
    pair.wait(1000);
    let got = at_a.borrow().clone();
    assert_eq!(got.len(), 1, "{failure:?}: told once: {got:?}");
    assert!(
        got[0].starts_with("media: ") && got[0].contains(&track.id()) && got[0].contains(says),
        "{failure:?}: names the track and what failed: {got:?}"
    );
    assert!(
        at_b.borrow().is_empty(),
        "{failure:?}: the receiver's own codec is fine"
    );
    assert!(!track.ended(), "{failure:?}: the track stays live");
    assert_eq!(
        testing::encoded_bytes(&track),
        0,
        "{failure:?}: nothing was encoded"
    );

    if failure == CodecFailure::CreateEncoder {
        // Retried each frame: once one can be made, video flows.
        testing::fail_video_codecs(CodecFailure::None);
        pair.until("encoding once the codec works", || {
            testing::encoded_bytes(&track) > 0
        });
        assert_eq!(at_a.borrow().len(), 1, "recovery is not an error");
    }
    run.store(false, Ordering::Relaxed);
    pair.close();
    testing::fail_video_codecs(CodecFailure::None);
}

#[test]
fn an_encoder_that_cannot_be_made_is_reported() {
    let _main = init();
    sender_side(
        CodecFailure::CreateEncoder,
        "encoder failed: injected encoder failure",
    );
}

#[test]
fn an_encoder_whose_frames_fail_is_reported() {
    let _main = init();
    sender_side(
        CodecFailure::Encode,
        "encoder failed: injected encode failure",
    );
}

#[test]
fn a_decoder_that_cannot_be_made_is_reported() {
    let _main = init();
    // Only decoders fail: the sender's encoder is made as usual.
    testing::fail_video_codecs(CodecFailure::CreateDecoder);
    let run = Arc::new(AtomicBool::new(true));
    let track = video(&run);
    let pair = Pair::new();
    let (at_a, at_b) = (errors(&pair.a), errors(&pair.b));
    pair.a.add_track(&track).unwrap();
    connected(&pair);
    pair.until("encoding", || testing::encoded_bytes(&track) > 0);
    pair.until("the remote track", || !pair.remotes.borrow().is_empty());
    pair.until("the receiver hears of the failure", || {
        !at_b.borrow().is_empty()
    });
    pair.wait(500);
    let remote = pair.remotes.borrow()[0].clone();
    let got = at_b.borrow().clone();
    assert_eq!(got.len(), 1, "told once: {got:?}");
    assert!(
        got[0].starts_with("media: remote video track ")
            && got[0].contains(&remote.id())
            && got[0].contains("decoder failed: injected decoder failure"),
        "names the remote track and what failed: {got:?}"
    );
    assert!(
        at_a.borrow().is_empty(),
        "the sender's own codec is fine: {:?}",
        at_a.borrow()
    );
    assert!(!remote.ended(), "the remote track stays live");
    run.store(false, Ordering::Relaxed);
    pair.close();
    testing::fail_video_codecs(CodecFailure::None);
}
