//! The limit on a frame's size. Each test plays the same file with default
//! limits first, so that what the small limits refuse is shown to be playable.

use super::*;
use media::{Picture, avi, pictures};

fn limited(side: u32, pixels: u32) -> PlayerOptions {
    PlayerOptions::new().untrusted(UntrustedOptions::new().max_side(side).max_pixels(pixels))
}

/// Play `file` with `options`.
fn play(lib: &'static Libmpv, options: &PlayerOptions, file: &[u8]) -> Player {
    let dir = folder(&[("a.avi", file)]);
    let player = Player::new(lib, options);
    player.play(&dir.path().join("a.avi"));
    player.run();
    player
}

#[track_caller]
fn assert_too_large(player: &Player, size: &str) {
    match player.state() {
        PlaybackState::Error(e) => {
            assert!(e.contains("too large") && e.contains(size), "{e}")
        }
        state => panic!("{state:?}, {:?}", player.sizes()),
    }
    assert_eq!(player.mpv.render_buffer.borrow().capacity(), 0);
}

#[test]
fn a_declared_size_over_the_limit_is_refused_before_a_frame() {
    let lib = libmpv_or_skip!();
    let file = avi(200, 100, &pictures(10, 200, 100));
    assert_eq!(play(lib, &untrusted(), &file).sizes(), [(200, 100)]);
    for options in [limited(199, 1_000_000), limited(1000, 19_999)] {
        let player = play(lib, &options, &file);
        assert_too_large(&player, "200x100");
        assert_eq!(player.frames(), []);
    }
    assert_eq!(
        play(lib, &limited(200, 20_000), &file).sizes(),
        [(200, 100)]
    );
}

/// A picture of 256 megapixels in a file that says so, and in one that does
/// not, is never shown. (`tests/decoder_memory.rs` shows that nothing decodes it.)
#[test]
fn a_huge_picture_is_refused_by_default() {
    let lib = libmpv_or_skip!();
    let huge = Picture {
        claims: Some((16_000, 16_000)),
        ..pictures(1, 64, 48)[0]
    };
    for (w, h) in [(16_000, 16_000), (64, 48)] {
        let player = play(lib, &untrusted(), &avi(w, h, &vec![huge.clone(); 3]));
        assert_eq!(player.frames(), []);
    }
}

/// The container says 64 x 48; the pictures are larger. FFmpeg's `max_pixels`
/// refuses them before it allocates one, so mpv never has a size to report,
/// let alone to refuse.
#[test]
fn the_decoder_refuses_pictures_larger_than_declared() {
    let lib = libmpv_or_skip!();
    let file = avi(64, 48, &pictures(10, 600, 600));
    let player = play(lib, &untrusted(), &file);
    assert_eq!(player.last_size(), Some((600, 600)));
    let player = play(lib, &limited(300, 20_000), &file);
    assert_eq!(player.frames(), []);
    assert_eq!(player.get("dwidth"), None);
    if let PlaybackState::Error(e) = player.state() {
        assert!(!e.contains("too large"), "{e}");
    }
    // Exactly at the limits.
    let player = play(lib, &limited(600, 360_000), &file);
    assert_eq!(player.last_size(), Some((600, 600)));
}

#[test]
fn a_size_change_over_the_limit_is_refused_in_mid_stream() {
    let lib = libmpv_or_skip!();
    let file = avi(
        64,
        48,
        &[pictures(10, 64, 48), pictures(10, 300, 16)].concat(),
    );
    let player = play(lib, &untrusted(), &file);
    assert_eq!(player.sizes().first(), Some(&(64, 48)));
    assert_eq!(player.last_size(), Some((300, 16)));
    let player = play(lib, &limited(299, 1_000_000), &file);
    assert_too_large(&player, "300x16");
    assert!(player.sizes().iter().all(|&(w, _)| w == 64));
}

/// 64 x 48 pixels, each 20 times as wide as it is high.
#[test]
fn a_size_stretched_by_the_pixel_aspect_is_refused() {
    let lib = libmpv_or_skip!();
    let wide = Picture {
        width: 64,
        height: 48,
        claims: None,
        density: Some((1, 20)),
    };
    let file = avi(64, 48, &vec![wide; 10]);
    let player = play(lib, &untrusted(), &file);
    let &(w, h) = player.sizes().last().unwrap();
    assert!(w > 1000 || h > 900, "the control is stretched: {w}x{h}");
    let player = play(lib, &limited(500, 1_000_000), &file);
    assert_too_large(&player, "");
    assert!(
        player.sizes().iter().all(|&(w, h)| w <= 500 && h <= 500),
        "{:?}",
        player.sizes()
    );
}

/// After a refused file the player is as good as new.
#[test]
fn a_file_after_a_refused_one_plays() {
    let lib = libmpv_or_skip!();
    let big = avi(200, 100, &pictures(10, 200, 100));
    let dir = folder(&[("big.avi", &big), ("small.avi", &media::small_avi())]);
    let player = Player::new(lib, &limited(199, 1_000_000));
    for _ in 0..3 {
        player.play(&dir.path().join("big.avi"));
        assert!(matches!(player.run(), PlaybackState::Error(_)));
        // At most the last frame of the file before, until mpv opens this one.
        assert!(player.sizes().iter().all(|&(w, _)| w == 64));
        player.play(&dir.path().join("small.avi"));
        // The end of the last file paused it.
        player.mpv.play();
        assert_eq!(player.run(), PlaybackState::Ended);
        assert_eq!(player.last_size(), Some((64, 48)));
        player.frames.lock().unwrap().clear();
    }
}

/// A trusted player has no limit, and the sizes that could overflow are
/// refused for it too (`frame_size`).
#[test]
fn a_trusted_player_has_no_limit() {
    let lib = libmpv_or_skip!();
    let file = avi(9000, 4, &pictures(3, 9000, 4));
    assert_eq!(play(lib, &PlayerOptions::new(), &file).sizes(), [(9000, 4)]);
    assert_too_large(&play(lib, &untrusted(), &file), "9000x4");
}
