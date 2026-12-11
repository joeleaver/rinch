//! Screen share on the desktop (#3207), through the fake picker
//! (`testing::fake_screen`): no portal is opened and no real screen is
//! captured. A shared screen reaches the far peer, fitted to the options'
//! largest picture; a dismissed picker is `PermissionDenied`; the person
//! stopping the share from the desktop ends the local track, and the app
//! stopping its transceiver then ends the far one; `stop` ends the share
//! (one `on_ended`, its own; the share's end adds none).

use crate::common;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use common::media::{Pair, is_box};
use common::{T, drive, init, pump_until};
use rinch_rtc::media::{LocalTrack, MediaError, ScreenOptions};
use rinch_rtc::testing;

/// Small, so a debug build encodes it quickly: an 800×500 screen sent at
/// no more than 400×300 (so 400×250, shape kept).
const OPTIONS: ScreenOptions = ScreenOptions {
    max_width: 400,
    max_height: 300,
    fps: 15,
    cursor: true,
};

#[test]
fn a_shared_screen_reaches_the_far_peer_fitted_and_ends_when_the_person_stops() {
    let _main = init();
    let fake = testing::fake_screen();
    fake.set_size(800, 500);
    let track = drive(LocalTrack::screen(OPTIONS), T).expect("the fake picker shares");
    assert_eq!(fake.opens(), 1);
    assert!(fake.sharing());
    // A screen's encoder aims higher than a camera's at the same size.
    assert_eq!(
        testing::encoder_target_bitrate(&track, 1920, 1080),
        2_500_000
    );

    let local_ended = Rc::new(Cell::new(0));
    let le = local_ended.clone();
    track.on_ended(move || le.set(le.get() + 1));

    let pair = Pair::new();
    pair.a.add_track(&track).unwrap();
    pair.connect(1);
    // The last frame's size, and whether the screen's white box (a quarter
    // of the fitted picture's height on a side: 62) was found in it.
    let last: Arc<Mutex<Option<(u32, u32, bool)>>> = Arc::default();
    let l = last.clone();
    pair.remotes.borrow()[0].on_frame(move |rgba, w, h| {
        *l.lock().unwrap() = Some((w, h, is_box(rgba, w, h, 62)));
    });
    pair.until("the far side sees the shared screen, fitted", || {
        matches!(*last.lock().unwrap(), Some((400, 250, true)))
    });

    let remote = pair.remotes.borrow()[0].clone();
    let remote_ended = Rc::new(Cell::new(0));
    let re = remote_ended.clone();
    remote.on_ended(move || re.set(re.get() + 1));

    // The person presses the desktop's "Stop sharing".
    fake.stop_sharing();
    pair.until("the local track ends", || local_ended.get() == 1);
    assert!(track.ended());
    // As in a browser the far track does not end by itself.
    pair.wait(300);
    assert_eq!(remote_ended.get(), 0);
    // The app stops its transceiver and negotiates: the offer rejects its
    // m-section (port 0, RFC 9429 5.2.2; the rtc fork, #3267), as a
    // browser's does, and the far track ends, once.
    pair.a.transceivers()[0].stop();
    let offer = drive(pair.a.create_offer(), T).unwrap();
    assert!(offer.sdp.contains("m=video 0 "), "{}", offer.sdp);
    drive(pair.b.set_remote_description(offer), T).unwrap();
    let answer = drive(pair.b.create_answer(), T).unwrap();
    assert!(answer.sdp.contains("m=video 0 "), "{}", answer.sdp);
    drive(pair.a.set_remote_description(answer), T).unwrap();
    pair.until("the far track ends", || remote_ended.get() == 1);
    assert!(remote.ended());
    pair.wait(200);
    assert_eq!(remote_ended.get(), 1, "the far track ended once");
    assert_eq!(local_ended.get(), 1, "the local track ended once");
    pair.close();
}

#[test]
fn a_dismissed_picker_is_permission_denied() {
    let _main = init();
    let fake = testing::fake_screen();
    fake.refuse(true);
    let got = drive(LocalTrack::screen(ScreenOptions::default()), T);
    assert!(
        matches!(got, Err(MediaError::PermissionDenied)),
        "{:?}",
        got.err()
    );
    assert_eq!(fake.opens(), 1);
    assert!(!fake.sharing());
}

#[test]
fn stop_ends_the_share_and_a_later_stop_sharing_ends_nothing_twice() {
    let _main = init();
    let fake = testing::fake_screen();
    fake.set_size(320, 200);
    let track = drive(LocalTrack::screen(OPTIONS), T).unwrap();
    let ended = Rc::new(Cell::new(0));
    let e = ended.clone();
    track.on_ended(move || e.set(e.get() + 1));
    assert!(pump_until(|| fake.frames() > 2, T), "the fake paints");
    track.stop();
    assert!(!fake.sharing(), "stop drops the capture");
    assert!(track.ended());
    assert!(pump_until(|| ended.get() == 1, T), "stop's own on_ended");
    fake.stop_sharing();
    assert!(!pump_until(
        || ended.get() > 1,
        std::time::Duration::from_millis(300)
    ));
}

#[test]
fn dropping_the_track_ends_the_share() {
    let _main = init();
    let fake = testing::fake_screen();
    fake.set_size(320, 200);
    let track = drive(LocalTrack::screen(OPTIONS), T).unwrap();
    assert!(fake.sharing());
    drop(track);
    assert!(pump_until(|| !fake.sharing(), T), "the share stops");
}

/// The person stops the share while the picker's answer is still on its
/// way to the main thread, and the track's end (a main-thread callback)
/// runs before the future resumes: the track comes back already ended, and
/// the capture is dropped rather than kept for a track that is gone.
#[test]
fn a_share_stopped_before_the_track_is_ready_comes_back_ended() {
    let _main = init();
    let fake = testing::fake_screen();
    fake.set_size(320, 200);
    let fut = LocalTrack::screen(OPTIONS);
    // The picker runs on its own thread as soon as `screen` is called.
    assert!(pump_until(|| fake.sharing(), T));
    fake.stop_sharing();
    // Run the queued end first (the future is not polled here).
    pump_until(|| false, std::time::Duration::from_millis(50));
    let track = drive(fut, T).unwrap();
    assert!(track.ended(), "it came back ended");
    assert!(fake.dropped(), "the capture was dropped, not kept");
}

/// #3325: on a machine that cannot share (no libpipewire), the app asks
/// first and gets `NotSupported`, and a share is refused the same way with
/// no picker opened. It is asked again each time: a machine can gain it.
#[test]
fn an_unavailable_screen_share_is_not_supported_before_any_picker() {
    let _main = init();
    let fake = testing::fake_screen();
    assert!(LocalTrack::can_share_screen().is_ok());
    fake.set_available(false);
    let asked = LocalTrack::can_share_screen();
    assert!(
        matches!(asked, Err(MediaError::NotSupported(_))),
        "{asked:?}"
    );
    let got = drive(LocalTrack::screen(ScreenOptions::default()), T);
    assert!(
        matches!(got, Err(MediaError::NotSupported(_))),
        "{:?}",
        got.err()
    );
    assert_eq!(fake.opens(), 0, "no picker opened");
    fake.set_available(true);
    assert!(LocalTrack::can_share_screen().is_ok());
}
