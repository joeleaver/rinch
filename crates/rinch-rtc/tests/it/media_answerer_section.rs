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
//!
//! Also here: sections whose tracks the offer does not name, or names alike.

use crate::common;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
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

/// Each section has a track of its own, whatever the offer calls it (#3989).
/// The stack delivers packets by track id: with no `a=msid`, or the same one
/// twice, two sections shared one track. A browser
/// gives such tracks ids of their own (Chrome 159, Firefox 161).
#[test]
fn sections_named_alike_or_not_at_all_have_their_own_tracks() {
    let _main = init();
    let run = Arc::new(AtomicBool::new(true));
    // What to make of the offer's `a=msid` lines. The `a=ssrc` lines keep their
    // cname only, or go too: audio and video are then told apart by payload type.
    for (msid, keep_ssrc) in [
        (None, true),
        (Some("a=msid:stream same"), true),
        (None, false),
    ] {
        let pair = Pair::new();
        let (first, writer) = LocalTrack::audio_source(AudioSourceOptions::default()).unwrap();
        tone(writer, 48000, run.clone());
        pair.a.add_track(&first).unwrap();
        let (second, kind) = if keep_ssrc {
            let (track, writer) = LocalTrack::audio_source(AudioSourceOptions::default()).unwrap();
            tone(writer, 48000, run.clone());
            (track, MediaKind::Audio)
        } else {
            let (track, writer) = LocalTrack::video_source(VideoSourceOptions {
                width: 320,
                height: 240,
                fps: 30,
            })
            .unwrap();
            moving_box(writer, 320, 240, 64, run.clone());
            (track, MediaKind::Video)
        };
        pair.a.add_track(&second).unwrap();

        let mut offer = drive(pair.a.create_offer(), T).unwrap();
        // What a browser needs to be asked for, to name the section in its packets.
        assert_eq!(offer.sdp.matches("rtp-hdrext:sdes:mid").count(), 2);
        offer.sdp = offer
            .sdp
            .lines()
            .filter_map(|line| {
                if line.starts_with("a=msid:") {
                    msid
                } else if line.starts_with("a=ssrc") {
                    (keep_ssrc && line.contains(" cname:")).then_some(line)
                } else {
                    Some(line)
                }
            })
            .map(|line| format!("{line}\r\n"))
            .collect();
        drive(pair.b.set_remote_description(offer), T).unwrap();
        let answer = drive(pair.b.create_answer(), T).unwrap();
        drive(pair.a.set_remote_description(answer), T).unwrap();

        pair.until("a track from each section", || {
            pair.remotes.borrow().len() == 2
        });
        let mut got: Vec<_> = pair
            .remotes
            .borrow()
            .iter()
            .map(|t| (t.transceiver().and_then(|x| x.mid()), t.kind(), t.id()))
            .collect();
        got.sort_by(|a, b| a.0.cmp(&b.0));
        // By the offer's mids: `transceivers()` has no fixed order on desktop.
        assert_eq!(
            [got[0].0.as_deref(), got[1].0.as_deref()],
            [Some("0"), Some("1")],
            "{msid:?}: one track on each section"
        );
        assert_eq!((got[0].1, got[1].1), (MediaKind::Audio, kind), "{msid:?}");
        assert!(!got[0].2.is_empty() && !got[1].2.is_empty(), "{got:?}");
        assert_ne!(got[0].2, got[1].2, "{msid:?}");
        pair.close();
    }
    run.store(false, Ordering::Relaxed);
}

/// How often the names move.
const ROUNDS: usize = 4;

/// The far side may give its sections other names in any offer, those of its
/// other sections included, as an SFU does that lays out its slots again. Each
/// section then has a new live track, heard, and the end of an old one of the
/// same name ends nothing else (#3989).
#[test]
fn every_section_is_heard_after_names_move_between_them() {
    let _main = init();
    let run = Arc::new(AtomicBool::new(true));
    let pair = Pair::new();
    let sent: Vec<LocalTrack> = (0..3)
        .map(|_| {
            let (track, writer) = LocalTrack::audio_source(AudioSourceOptions::default()).unwrap();
            tone(writer, 48000, run.clone());
            pair.a.add_track(&track).unwrap();
            track
        })
        .collect();

    for round in 0..=ROUNDS {
        // Each section takes the name of the one before it.
        let names: Vec<String> = (0..3).map(|i| format!("n{}", 50 + i - round)).collect();
        let mut offer = drive(pair.a.create_offer(), T).unwrap();
        for (track, name) in sent.iter().zip(&names) {
            assert!(offer.sdp.contains(&track.id()));
            offer.sdp = offer.sdp.replace(&track.id(), name);
        }
        drive(pair.b.set_remote_description(offer), T).unwrap();
        let answer = drive(pair.b.create_answer(), T).unwrap();
        drive(pair.a.set_remote_description(answer), T).unwrap();

        // Live tracks by section, and those of them that are heard.
        let live = || {
            let remotes = pair.remotes.borrow();
            let mut live: Vec<_> = remotes
                .iter()
                .filter(|t| !t.ended())
                .map(|t| (t.transceiver().and_then(|x| x.mid()), t.id()))
                .collect();
            live.sort();
            live
        };
        let expected: Vec<_> = (0..3)
            .map(|i| (Some(i.to_string()), names[i].clone()))
            .collect();
        pair.until(&format!("round {round}: a live track of each name"), || {
            live() == expected
        });
        let heard = Rc::new(RefCell::new(BTreeSet::new()));
        for track in pair.remotes.borrow().iter().filter(|t| !t.ended()) {
            let (heard, id) = (heard.clone(), track.id());
            track.on_level(move |level| {
                if level.dbov > -40.0 {
                    heard.borrow_mut().insert(id.clone());
                }
            });
        }
        pair.until(&format!("round {round}: each is heard"), || {
            heard.borrow().len() == 3
        });
        assert_eq!(live(), expected, "round {round}");
        assert_eq!(
            pair.remotes.borrow().len(),
            3 * (round + 1),
            "each section handed over one track in round {round}"
        );
    }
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
