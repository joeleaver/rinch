//! A section the answerer had no transceiver for (#3276).
//!
//! The offerer's audio section goes out receive-only, so the answerer has
//! nothing to match it with and its stack makes a transceiver while
//! answering. Later the offerer starts sending on that section and the two
//! renegotiate: the answerer must then get the offerer's track through
//! `on_track`, as a browser does. Synthetic sources only.
//!
//! Three things kept it from arriving: rtc made that transceiver without a
//! receiver (rtc-fork#3); the answerer read its kind from tracks it did not
//! have yet, calling it video; and the offerer's forwarder ended for good
//! when rtc, which has no sender while the direction does not send,
//! answered its first look for the codec with an error.

use crate::common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use common::media::{Pair, moving_box, tone};
use common::{T, drive, init};
use rinch_rtc::media::{AudioSourceOptions, Direction, LocalTrack, MediaKind, VideoSourceOptions};
use rinch_rtc::testing;

#[test]
fn a_track_arrives_on_a_section_the_answerer_made() {
    let _main = init();
    let run = Arc::new(AtomicBool::new(true));
    let (track, writer) = LocalTrack::audio_source(AudioSourceOptions::default()).unwrap();
    tone(writer, 48000, run.clone());
    let pair = Pair::new();
    // As Postrinch does (#1992): a sending section, set receive-only just
    // before the first offer.
    pair.a.add_track(&track).unwrap();
    let t = pair.a.transceivers();
    assert_eq!(t.len(), 1);
    t[0].set_direction(Direction::RecvOnly);
    pair.negotiate();
    pair.until("connected", || {
        pair.a.state() == rinch_rtc::PeerState::Connected
            && pair.b.state() == rinch_rtc::PeerState::Connected
    });
    assert!(pair.remotes.borrow().is_empty(), "nothing is sent yet");
    let made = pair.b.transceivers();
    assert_eq!(made.len(), 1, "the answerer made the section's transceiver");
    // Nothing has been sent or received on it, yet it knows its kind.
    assert_eq!(made[0].kind(), MediaKind::Audio);

    // The offerer starts sending on it.
    t[0].set_direction(Direction::SendRecv);
    pair.negotiate();
    pair.until("the offerer's audio arrives on the answerer", || {
        pair.remotes.borrow().len() == 1
    });
    let remote = pair.remotes.borrow()[0].clone();
    assert_eq!(remote.kind(), MediaKind::Audio);
    // Audio that beat the answer must not hand over a track with no id (#3974).
    assert_eq!(remote.id(), track.id());
    assert_eq!(
        remote.transceiver().and_then(|t| t.mid()),
        made[0].mid(),
        "on the transceiver the answerer made"
    );
    assert!(made[0].mid().is_some());
    run.store(false, Ordering::Relaxed);
    pair.close();
}

/// The forwarder now waits out a direction that does not send, so a sender
/// that is gone must be ended by the worker: when its transceiver stops,
/// the source stops encoding for it, and a track put on it is refused.
#[test]
fn a_stopped_transceiver_stops_its_sender() {
    let _main = init();
    let run = Arc::new(AtomicBool::new(true));
    let opts = || VideoSourceOptions {
        width: 320,
        height: 240,
        fps: 30,
    };
    let (video, writer) = LocalTrack::video_source(opts()).unwrap();
    moving_box(writer, 320, 240, 64, run.clone());
    let pair = Pair::new();
    pair.a.add_track(&video).unwrap();
    pair.connect(1);
    pair.until("encoding for the sender", || {
        !testing::sending_codecs(&video).is_empty()
    });

    let t = pair.a.transceivers();
    t[0].stop();
    pair.until("no longer encoding for it", || {
        testing::sending_codecs(&video).is_empty()
    });
    let (again, writer2) = LocalTrack::video_source(opts()).unwrap();
    moving_box(writer2, 320, 240, 64, run.clone());
    assert!(
        drive(t[0].sender().replace_track(Some(&again)), T).is_err(),
        "a stopped transceiver takes no track"
    );
    pair.wait(500);
    assert!(
        testing::sending_codecs(&again).is_empty(),
        "nothing encodes for it"
    );
    run.store(false, Ordering::Relaxed);
    pair.close();
}
