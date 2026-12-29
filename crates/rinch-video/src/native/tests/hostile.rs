//! Files that try to make the player open something else.
//!
//! Each is played three times:
//!
//! 1. by a trusted player, which must fall for it: the control that shows the
//!    file works and the detector sees it;
//! 2. by an untrusted player;
//! 3. by an untrusted player's core given the path itself, past the stream
//!    that hides it, so that the options are shown to hold on their own.
//!
//! Opening a local file is detected with inotify, and a request by a server
//! that is listening. Linux only, for inotify; the options are the same
//! everywhere.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use rustix::fs::inotify;

use super::*;

/// Sees whether a file is opened.
pub(super) struct Watch(rustix::fd::OwnedFd);

impl Watch {
    pub(super) fn new(file: &Path) -> Self {
        let fd = inotify::init(inotify::CreateFlags::NONBLOCK | inotify::CreateFlags::CLOEXEC);
        let fd = fd.unwrap();
        inotify::add_watch(&fd, file, inotify::WatchFlags::OPEN).unwrap();
        Self(fd)
    }

    /// Whether it was opened since this was last asked.
    pub(super) fn opened(&self) -> bool {
        rustix::io::read(&self.0, &mut [0u8; 4096][..]).is_ok_and(|n| n > 0)
    }
}

/// A server on this machine that counts connections and answers none.
struct Server {
    address: std::net::SocketAddr,
    requests: Arc<AtomicUsize>,
}

impl Server {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let requests = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&requests);
        std::thread::spawn(move || {
            for connection in listener.incoming() {
                count.fetch_add(1, Ordering::SeqCst);
                drop(connection);
            }
        });
        Self { address, requests }
    }

    fn requested(&self) -> bool {
        self.requests.load(Ordering::SeqCst) > 0
    }
}

/// What a hostile file does for an untrusted player.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Then {
    /// It is refused: there is no media in it.
    Refused,
    /// It plays, as if it named nothing.
    Plays,
}

/// How long an innocent player is watched after its file is over.
const GRACE: Duration = Duration::from_millis(300);

/// A way to play a file.
#[derive(Clone, Copy, PartialEq, Debug)]
enum How {
    Trusted,
    Untrusted,
    /// With an untrusted player's options, by path.
    OptionsOnly,
}

fn start(lib: &'static Libmpv, how: How, file: &Path) -> Player {
    let options = match how {
        How::Trusted => PlayerOptions::new(),
        How::Untrusted | How::OptionsOnly => untrusted(),
    };
    let player = Player::new(lib, &options);
    if how == How::OptionsOnly {
        let core = player.mpv.core.lock().unwrap();
        core.command(&["loadfile", file.to_str().unwrap()]).unwrap();
        let entry = core.get_int("playlist/0/id");
        drop(core);
        // As for a file the player loads itself: what mpv says is of this one.
        player.mpv.take_entry(entry).unwrap();
    } else {
        player.play(file);
    }
    player
}

/// Play `file` in each way. `baited` tells whether the player took the bait
/// since it was last asked.
fn attack(lib: &'static Libmpv, file: &Path, then: Then, mut baited: impl FnMut() -> bool) {
    baited();
    for how in [How::Untrusted, How::OptionsOnly] {
        let player = start(lib, how, file);
        let state = player.run();
        let after = Instant::now();
        while after.elapsed() < GRACE {
            player.poll();
            std::thread::sleep(Duration::from_millis(4));
        }
        assert!(!baited(), "{how:?}: {} was obeyed", file.display());
        match then {
            Then::Refused => {
                assert!(
                    matches!(state, PlaybackState::Error(_)),
                    "{how:?}: {state:?}"
                );
                assert_eq!(player.frames(), [], "{how:?}");
            }
            Then::Plays => {
                assert_eq!(state, PlaybackState::Ended, "{how:?}");
                assert_eq!(player.sizes(), [(64, 48)], "{how:?}");
            }
        }
    }
    let control = start(lib, How::Trusted, file);
    assert!(
        control.until(|_| baited()),
        "the control did not take the bait: {} {:?}",
        file.display(),
        control.states
    );
}

/// A file that names `bait`, beside it.
fn names_a_file(name: &str, data: &[u8], bait: &str, bait_data: &[u8], then: Then) {
    let lib = libmpv_or_skip!();
    let dir = folder(&[(name, data), (bait, bait_data)]);
    let watch = Watch::new(&dir.path().join(bait));
    attack(lib, &dir.path().join(name), then, || watch.opened());
}

/// A file that names a URL of `server`'s.
fn names_a_url(name: &str, data: impl Fn(&str) -> String) {
    let lib = libmpv_or_skip!();
    let server = Server::new();
    let data = data(&format!("http://{}", server.address));
    let dir = folder(&[(name, data.as_bytes())]);
    attack(lib, &dir.path().join(name), Then::Refused, || {
        server.requested()
    });
}

#[test]
fn the_watch_sees_a_file_being_opened() {
    let dir = folder(&[("a", b"a"), ("b", b"b")]);
    let watch = Watch::new(&dir.path().join("a"));
    std::fs::read(dir.path().join("b")).unwrap();
    assert!(!watch.opened());
    std::fs::read(dir.path().join("a")).unwrap();
    assert!(watch.opened());
    assert!(!watch.opened());
}

#[test]
fn m3u_playlist_naming_a_file() {
    names_a_file(
        "a.m3u",
        b"#EXTM3U\n#EXTINF:1,x\nbait.avi\n",
        "bait.avi",
        &media::small_avi(),
        Then::Refused,
    );
}

/// A list of paths is a playlist to mpv whatever the file is called.
#[test]
fn m3u_playlist_named_mp4() {
    names_a_file(
        "a.mp4",
        b"#EXTM3U\n#EXTINF:1,x\nbait.avi\n",
        "bait.avi",
        &media::small_avi(),
        Then::Refused,
    );
}

#[test]
fn pls_playlist_naming_a_file() {
    names_a_file(
        "a.pls",
        b"[playlist]\nNumberOfEntries=1\nFile1=bait.avi\n",
        "bait.avi",
        &media::small_avi(),
        Then::Refused,
    );
}

#[test]
fn edl_naming_a_file() {
    names_a_file(
        "a.edl",
        b"# mpv EDL v0\nbait.avi\n",
        "bait.avi",
        &media::small_avi(),
        Then::Refused,
    );
}

#[test]
fn cue_sheet_naming_a_file() {
    names_a_file(
        "a.cue",
        b"FILE \"bait.avi\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n",
        "bait.avi",
        &media::small_avi(),
        Then::Refused,
    );
}

#[test]
fn ffconcat_naming_a_file() {
    names_a_file(
        "a.ffconcat",
        b"ffconcat version 1.0\nfile 'bait.avi'\n",
        "bait.avi",
        &media::small_avi(),
        Then::Refused,
    );
}

/// FFmpeg reads the segment named before it looks at what is in it.
#[test]
fn hls_playlist_naming_a_file() {
    names_a_file(
        "a.m3u8",
        b"#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\nbait.ts\n#EXT-X-ENDLIST\n",
        "bait.ts",
        &[0x47; 1880],
        Then::Refused,
    );
}

#[test]
fn matroska_ordered_chapter_of_another_file() {
    names_a_file(
        "a.mkv",
        &media::mkv(1, 10, Some(2)),
        "bait.mkv",
        &media::mkv(2, 10, None),
        Then::Plays,
    );
}

/// Subtitles beside the file are not named by it, but are opened for it.
#[test]
fn subtitles_beside_the_file() {
    names_a_file(
        "a.avi",
        &media::small_avi(),
        "a.srt",
        b"1\n00:00:00,000 --> 00:00:09,000\nbait\n",
        Then::Plays,
    );
}

/// A cover beside an audio file is opened for it.
#[test]
fn cover_beside_the_file() {
    let lib = libmpv_or_skip!();
    let dir = folder(&[("a.wav", &media::silent_wav()), ("cover.png", b"bait")]);
    let watch = Watch::new(&dir.path().join("cover.png"));
    let file = dir.path().join("a.wav");
    for how in [How::Untrusted, How::OptionsOnly] {
        let player = start(lib, how, &file);
        assert_eq!(player.run(), PlaybackState::Ended, "{how:?}");
        assert!(!watch.opened(), "{how:?}");
    }
    let control = start(lib, How::Trusted, &file);
    assert!(control.until(|_| watch.opened()));
}

/// Sound beside the file, and mpv's own configuration for it, are only opened
/// when a person's configuration asks. The options must undo that.
#[test]
fn audio_and_settings_beside_the_file() {
    let lib = libmpv_or_skip!();
    let bait: [(&str, Vec<u8>); 2] = [
        ("a.wav", media::silent_wav()),
        ("a.avi.conf", b"volume-max=321\n".to_vec()),
    ];
    let dir = folder(&[("a.avi", &media::small_avi())]);
    let watches = bait.map(|(name, data)| {
        let path: PathBuf = dir.path().join(name);
        std::fs::write(&path, data).unwrap();
        Watch::new(&path)
    });
    let file = dir.path().join("a.avi");
    let player = start(lib, How::OptionsOnly, &file);
    assert_eq!(player.run(), PlaybackState::Ended);
    assert!(!watches.iter().any(Watch::opened));

    let control = Player::with(lib, &PlayerOptions::new(), |core| {
        for (name, value) in [
            (c"audio-file-auto", c"exact"),
            (c"use-filedir-conf", c"yes"),
            (c"config", c"yes"),
            (c"config-dir", c"/nonexistent"),
        ] {
            assert!(core.set_option(name, value) >= 0, "{name:?}");
        }
    });
    control.play(&file);
    let mut seen = [false; 2];
    assert!(
        control.until(|_| {
            for (seen, watch) in seen.iter_mut().zip(&watches) {
                *seen |= watch.opened();
            }
            seen == [true; 2]
        }),
        "{:?}",
        control.states
    );
}

#[test]
fn m3u_playlist_naming_a_url() {
    names_a_url("a.m3u", |url| {
        format!("#EXTM3U\n#EXTINF:1,x\n{url}/bait.avi\n")
    });
}

#[test]
fn edl_naming_a_url() {
    names_a_url("a.edl", |url| {
        // `%n%`: the URL holds what would otherwise be syntax.
        let url = format!("{url}/bait.avi");
        format!("# mpv EDL v0\n%{}%{url}\n", url.len())
    });
}

#[test]
fn hls_playlist_naming_a_url() {
    names_a_url("a.m3u8", |url| {
        format!("#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\n{url}/bait.ts\n#EXT-X-ENDLIST\n")
    });
}

/// FFmpeg lets a local manifest name local files only, whoever plays it.
#[test]
fn dash_manifest_naming_a_file() {
    names_a_file(
        "a.mpd",
        br#"<?xml version="1.0" encoding="utf-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" profiles="urn:mpeg:dash:profile:isoff-on-demand:2011" type="static" mediaPresentationDuration="PT10S" minBufferTime="PT1S">
  <Period id="0" start="PT0S">
    <AdaptationSet contentType="video" mimeType="video/mp4">
      <Representation id="0" mimeType="video/mp4" codecs="avc1.640028" bandwidth="1000" width="64" height="48">
        <BaseURL>bait.mp4</BaseURL>
        <SegmentBase indexRange="0-9"><Initialization range="0-9"/></SegmentBase>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>
"#,
        "bait.mp4",
        &media::small_avi(),
        Then::Refused,
    );
}

/// FFmpeg's own list of what may be opened. Without the whitelist of formats
/// it must still hold, and the other way round.
#[test]
fn each_ffmpeg_whitelist_holds_on_its_own() {
    let lib = libmpv_or_skip!();
    let hls = b"#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\nbait.ts\n#EXT-X-ENDLIST\n";
    let dir = folder(&[("a.m3u8", hls), ("bait.ts", &[0x47; 1880])]);
    let watch = Watch::new(&dir.path().join("bait.ts"));
    let play = |options: &std::ffi::CStr| {
        let player = Player::with(lib, &PlayerOptions::new(), |core| {
            assert!(core.set_option(c"demuxer-lavf-o", options) >= 0);
            assert!(core.set_option(c"demuxer", c"lavf") >= 0);
        });
        player.play(&dir.path().join("a.m3u8"));
        player
    };
    let formats = std::ffi::CString::new(
        crate::native::untrusted::ffmpeg_options(&UntrustedOptions::new())[0]
            .1
            .split_once(",format_whitelist")
            .map(|(_, formats)| format!("format_whitelist{formats}"))
            .unwrap(),
    )
    .unwrap();
    for options in [c"protocol_whitelist=none", &*formats] {
        let player = play(options);
        // mpv has given up on the file and is idle again. (A trusted player
        // does not keep an error, so the state does not tell.)
        let start = Instant::now();
        assert!(
            player.until(|p| start.elapsed() > GRACE && p.get("path").is_none()),
            "{options:?}"
        );
        assert_eq!(player.frames(), [], "{options:?}");
        assert!(!watch.opened(), "{options:?}");
    }
    let control = play(c"");
    assert!(control.until(|_| watch.opened()), "{:?}", control.states);
}
