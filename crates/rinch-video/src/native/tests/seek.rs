//! Seeking (#3133): a seek while paused, or after the end, shows the picture
//! it lands on, and a report of the position from before a seek does not move
//! the position back. Through the public API, as the event loop drives it.

use super::*;
use crate::VideoPlayer;
use crate::native::mpv_player::create_with;

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const WHITE: [u8; 3] = [255, 255, 255];

/// A second of each colour, so where a picture is from is its colour.
fn four_seconds() -> Vec<u8> {
    media::colored_avi(64, 48, &[RED, GREEN, BLUE, WHITE], 25)
}

/// A trusted player of `path` that makes no sound, and the colour of the
/// middle of the last picture it handed to the compositor.
fn create(path: &std::path::Path) -> (VideoPlayer, Arc<Mutex<Option<[u8; 3]>>>) {
    let lib = || Ok(libmpv().expect("checked by the caller"));
    let player = create_with(lib, path.to_str().unwrap(), &PlayerOptions::new(), |core| {
        assert!(core.set_option(c"ao", c"null") >= 0);
    })
    .unwrap();
    let shown = Arc::new(Mutex::new(None));
    let sink = Arc::clone(&shown);
    player.set_frame_sink(Arc::new(move |pixels, width, height| {
        let at = (height as usize / 2 * width as usize + width as usize / 2) * 4;
        *sink.lock().unwrap() = Some(pixels[at..at + 3].try_into().unwrap());
    }));
    (player, shown)
}

/// Run until `done`, as the event loop does: only registered players are
/// polled.
fn until(mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        crate::poll_active_players();
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    false
}

fn shown(frame: &Mutex<Option<[u8; 3]>>) -> Option<[u8; 3]> {
    *frame.lock().unwrap()
}

/// Whether `pixel` is `color`, give or take conversion.
fn is(pixel: Option<[u8; 3]>, color: [u8; 3]) -> bool {
    pixel.is_some_and(|p| p.iter().zip(color).all(|(&a, b)| a.abs_diff(b) < 32))
}

/// The polls after a seek leave the player paused and unpolled, at about
/// `at`, showing `color`, which it showed before it stopped seeking.
fn assert_rests(player: &VideoPlayer, frame: &Mutex<Option<[u8; 3]>>, at: f64, color: [u8; 3]) {
    assert!(until(|| !player.seeking.get()), "still seeking");
    let shows = || is(shown(frame), color);
    assert!(
        shows(),
        "shows {:?}, not {color:?}, once seeking is over",
        shown(frame)
    );
    assert!(until(|| !crate::is_video_active()), "polled for nothing");
    assert!(is(shown(frame), color), "{:?}", shown(frame));
    assert!(!player.seeking.get());
    assert_eq!(player.state.get(), PlaybackState::Paused);
    assert!(!player.playing.get());
    assert!(
        (player.position.get() - at).abs() < 0.1,
        "{}",
        player.position.get()
    );
}

/// Large pictures: the seek is over only once mpv has shown one, which is
/// well after it took the seek in.
#[test]
fn a_seek_while_paused_shows_the_picture_it_lands_on() {
    let _ = libmpv_or_skip!();
    let file = media::colored_avi(1920, 1080, &[RED, GREEN, BLUE, WHITE], 25);
    let dir = folder(&[("a.avi", &file)]);
    let (player, frame) = create(&dir.path().join("a.avi"));
    player.play();
    assert!(until(|| is(shown(&frame), RED)), "{:?}", shown(&frame));
    player.pause();

    for (at, color) in [(2.5, BLUE), (1.5, GREEN), (3.5, WHITE), (0.5, RED)] {
        player.seek(at);
        assert!(player.seeking.get());
        assert_rests(&player, &frame, at, color);
    }
    // Played on from there.
    player.play();
    assert!(until(|| is(shown(&frame), GREEN)), "{:?}", shown(&frame));
    player.cleanup();
}

/// At the end mpv is paused on the last picture, and a seek leaves it paused
/// at the new place.
#[test]
fn a_seek_after_the_end_shows_the_picture_it_lands_on() {
    let _ = libmpv_or_skip!();
    let dir = folder(&[("a.avi", &four_seconds())]);
    let (player, frame) = create(&dir.path().join("a.avi"));
    player.play();
    assert!(until(|| player.state.get() == PlaybackState::Ended));
    assert!(is(shown(&frame), WHITE), "{:?}", shown(&frame));

    player.seek(1.5);
    assert_rests(&player, &frame, 1.5, GREEN);
    player.play();
    assert!(until(|| player.state.get() == PlaybackState::Ended));
    player.cleanup();
}

/// While it plays, reports of the position are queued until they are polled;
/// those from before a seek, earlier or later in the file, are not where it is.
#[test]
fn a_report_from_before_a_seek_does_not_move_the_position_back() {
    let _ = libmpv_or_skip!();
    let dir = folder(&[("a.avi", &four_seconds())]);
    let (player, frame) = create(&dir.path().join("a.avi"));
    player.play();
    assert!(until(|| is(shown(&frame), RED)), "{:?}", shown(&frame));

    for (from, to) in [(0.0, 3.0), (3.0, 1.5)] {
        // Not polled, as a busy event loop does not: reports of where it is
        // now are queued.
        player.seek(from);
        std::thread::sleep(Duration::from_millis(300));
        player.seek(to);
        assert!(player.seeking.get());
        let mut seen = Vec::new();
        let moved_on = until(|| {
            let position = player.position.get();
            seen.push(position);
            position > to + 0.2
        });
        assert!(moved_on, "{seen:?}");
        assert!(!player.seeking.get());
        // Played on from `to` for a fraction of a second, never from `from`.
        let elsewhere = seen.iter().find(|&&p| p < to - 0.01 || p > to + 1.0);
        assert!(elsewhere.is_none(), "after a seek to {to}: {seen:?}");
    }
    player.cleanup();
}
