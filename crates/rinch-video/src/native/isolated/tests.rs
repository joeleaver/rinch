//! Isolated players against a real libmpv. The decoder process is this test
//! binary started again, running [`decoder_process`]; a lying one runs
//! [`lying_decoder`], and `lifecycle_tests` has more fakes. Every decoder has
//! `ao=null`: no test makes a sound.

mod lifecycle_tests;
mod wire_tests;

use std::ffi::OsString;
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::process::{Process, tests_spawned};
use super::wire::{self, Command, FrameReady, Init, Received, Report};
use crate::error::VideoError;
use crate::isolation::Isolation;
use crate::native::tests::{libmpv, media};
use crate::options::{PlayerOptions, UntrustedOptions};
use crate::player::{PlaybackState, Polling, VideoPlayer};

/// Not a test: the decoder the other tests start, as this binary run again.
/// Without the variable, which only they set, it returns at once.
#[test]
fn decoder_process() {
    crate::run_isolated_decoder_if_asked();
}

/// Be a decoder that is not one: take the `Init` the app sends, then do
/// `then` with the socket, and exit. Without the variable, which only the
/// tests set, return at once.
fn fake_decoder(then: impl FnOnce(OwnedFd, Init, &mut [u8])) {
    let Some(fd) = std::env::var(super::process::VARIABLE).ok() else {
        return;
    };
    // SAFETY: the descriptor the test passed to this process alone.
    let socket = unsafe { OwnedFd::from_raw_fd(fd.parse().unwrap()) };
    let mut buffer = vec![0; wire::MAX_MESSAGE];
    let Ok(Received::Message(len, _)) = wire::recv(socket.as_fd(), &mut buffer, true) else {
        std::process::exit(2);
    };
    let Ok(Command::Init(init)) = Command::decode(&buffer[..len]) else {
        std::process::exit(2);
    };
    then(socket, init, &mut buffer);
    std::process::exit(0);
}

/// Not a test either: a decoder that sends a frame larger than the player's
/// limits, as a compromised one could.
#[test]
fn lying_decoder() {
    fake_decoder(lie);
}

fn lie(socket: OwnedFd, init: Init, buffer: &mut [u8]) {
    let socket = socket.as_fd();
    let side = init.max_side + 1;
    let slot_bytes = side as usize * side as usize * 4;
    let shared = super::frames::Shared::create(slot_bytes).unwrap();
    let frame = Report::Frame(FrameReady {
        generation: 1,
        slot: 0,
        width: side,
        height: 1,
    });
    let buffer_report = Report::Buffer {
        generation: 1,
        slot_bytes: slot_bytes as u64,
    };
    let sent = wire::send(socket, &Report::Ready.encode(), None, true)
        .and_then(|()| {
            wire::send(
                socket,
                &buffer_report.encode(),
                Some(shared.fd().as_fd()),
                true,
            )
        })
        .and_then(|()| wire::send(socket, &frame.encode(), None, true));
    // Then wait to be ended.
    let _ = sent.map(|()| wire::recv(socket, buffer, true));
}

fn decoder(test: &str) -> Isolation {
    let mut isolation = Isolation::new().executable(std::env::current_exe().unwrap());
    isolation.args = ["--exact", test, "--nocapture", "--test-threads=1"]
        .map(OsString::from)
        .to_vec();
    isolation.audio_output = Some("null".into());
    isolation
}

fn isolated(isolation: Isolation) -> PlayerOptions {
    PlayerOptions::new().untrusted(UntrustedOptions::new().isolated(isolation))
}

/// An isolated player of `file`, with every frame's size and middle pixel
/// recorded, and its decoder process's id.
struct Player {
    player: VideoPlayer,
    frames: Arc<Mutex<Vec<(u32, u32, [u8; 4])>>>,
}

impl Player {
    fn new(file: &Path, options: &PlayerOptions) -> Result<Self, VideoError> {
        // A host of its own, as under `TestApp`: a decoder's exit is sent
        // here, by the queue the app's loop drains.
        rinch_core::mark_host_thread();
        let player = super::create(file.to_str().unwrap(), options, isolation_of(options))?;
        let frames = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&frames);
        player.set_frame_sink(Arc::new(move |pixels, width, height| {
            assert_eq!(pixels.len(), width as usize * height as usize * 4);
            let at = (height as usize / 2 * width as usize + width as usize / 2) * 4;
            let middle = pixels[at..at + 4].try_into().unwrap();
            sink.lock().unwrap().push((width, height, middle));
        }));
        Ok(Self { player, frames })
    }

    fn state(&self) -> PlaybackState {
        self.player.state.get()
    }

    /// Poll as the app does until `done`, sampling the decoder's memory. The
    /// largest sample, in bytes; false if it took too long.
    ///
    /// As the app does: through `poll_active_players`, which polls a player
    /// only while it asks to be, and by the wake of a decoder's exit, which
    /// reaches this thread through the main-thread queue.
    fn until(&self, pid: u32, mut done: impl FnMut(&Self) -> bool) -> (bool, u64) {
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut peak = 0;
        while Instant::now() < deadline {
            peak = peak.max(private_memory(pid).unwrap_or(0));
            crate::poll_active_players();
            rinch_core::drain_main_callbacks();
            if done(self) {
                return (true, peak);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        (false, peak)
    }

    /// Run until the file has ended or failed. The state then, and the
    /// decoder's largest use of memory.
    fn run(&self, pid: u32) -> (PlaybackState, u64) {
        let over = |p: &Self| matches!(p.state(), PlaybackState::Ended | PlaybackState::Error(_));
        let (done, peak) = self.until(pid, over);
        assert!(
            done,
            "the file neither ended nor failed: {:?}, polling {:?}, decoder alive: {}",
            self.state(),
            self.player.inner.borrow().polling(),
            exists(pid)
        );
        (self.state(), peak)
    }
}

fn isolation_of(options: &PlayerOptions) -> &Isolation {
    options
        .untrusted
        .as_ref()
        .unwrap()
        .isolation
        .as_ref()
        .unwrap()
}

/// The one decoder process started since the last call.
fn spawned() -> u32 {
    let ids = tests_spawned::take();
    assert_eq!(ids.len(), 1, "decoder processes started: {ids:?}");
    ids[0]
}

/// What `RLIMIT_DATA` counts of process `pid` now, in bytes.
fn private_memory(pid: u32) -> Option<u64> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let line = status.lines().find(|l| l.starts_with("VmData:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

/// Whether `pid` is still a process, a zombie included.
fn exists(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

/// Wait up to two seconds for `pid` to be gone and reaped.
fn gone(pid: u32) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if !exists(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

fn write(dir: &tempfile::TempDir, name: &str, data: &[u8]) -> std::path::PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, data).unwrap();
    path
}

#[test]
fn a_file_plays_in_a_process_of_its_own() {
    let Some(_) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let blue = write(
        &dir,
        "blue.avi",
        &media::colored_avi(64, 48, &[[0, 0, 255]], 10),
    );
    tests_spawned::take();
    let p = Player::new(&blue, &isolated(decoder(DECODER))).unwrap();
    let pid = spawned();
    assert_ne!(pid, std::process::id());
    let (state, _) = p.run(pid);
    assert_eq!(state, PlaybackState::Ended);
    let frames = p.frames.lock().unwrap().clone();
    let &(width, height, middle) = frames.last().expect("no frame reached this process");
    assert_eq!((width, height), (64, 48));
    assert!(middle[2] > 200 && middle[0] < 50, "not blue: {middle:?}");
    assert!(p.player.has_frame.get());
    assert!(
        exists(pid),
        "an ended file keeps its process, to be played again"
    );
    p.player.cleanup();
    assert!(gone(pid), "cleanup ends the process");
}

/// The issue's case: a file of a few hundred bytes that makes FFmpeg build an
/// index of hundreds of megabytes. Played with room, the decoder grows by
/// far more than the cap; capped, it fails there, the process ends, and the
/// player reports an error and plays the next file in a new process.
#[test]
fn a_file_past_the_memory_cap_ends_only_its_process() {
    let Some(_) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let small = write(&dir, "small.avi", &media::small_avi());
    let bomb = write(&dir, "bomb.mp4", &media::mp4_index_bomb(8_000_000));
    assert!(std::fs::metadata(&bomb).unwrap().len() < 1000);
    let roomy = || isolated(decoder(DECODER).memory_limit(4 << 30));
    tests_spawned::take();

    // What a decoder needs for a small file, and for this one.
    let p = Player::new(&small, &roomy()).unwrap();
    let (state, baseline) = p.run(spawned());
    assert_eq!(state, PlaybackState::Ended);
    drop(p);
    let p = Player::new(&bomb, &roomy()).unwrap();
    let (_, bombed) = p.run(spawned());
    drop(p);
    assert!(
        bombed > baseline + (150 << 20),
        "the file must need far more than a small one: {bombed} vs {baseline} bytes"
    );

    // Capped between the two.
    let cap = baseline + (bombed - baseline) / 2;
    let p = Player::new(&bomb, &isolated(decoder(DECODER).memory_limit(cap))).unwrap();
    let pid = spawned();
    let (state, peak) = p.run(pid);
    assert!(
        matches!(state, PlaybackState::Error(_)),
        "capped at {cap} bytes, the file must fail: {state:?}"
    );
    assert!(
        peak <= cap,
        "the decoder used {peak} bytes, past its cap of {cap}"
    );
    let (ended, _) = p.until(pid, |_| !exists(pid));
    assert!(ended, "the failed decoder process must end, and be reaped");

    // The player is not broken: the next file plays, in a new process.
    p.player.set_source(small.to_str().unwrap());
    let next = spawned();
    assert_ne!(next, pid);
    let (state, _) = p.run(next);
    assert_eq!(state, PlaybackState::Ended);
}

/// A long file, so that a test can do something to its process meanwhile.
fn long_file(dir: &tempfile::TempDir) -> std::path::PathBuf {
    write(
        dir,
        "long.avi",
        &media::colored_avi(64, 48, &[[0, 255, 0]], 500),
    )
}

#[test]
fn a_crashed_decoder_is_an_error() {
    let Some(_) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let options = isolated(decoder(DECODER)).paused(true);
    tests_spawned::take();
    let p = Player::new(&long_file(&dir), &options).unwrap();
    let pid = spawned();
    let idle = |p: &Player| p.player.inner.borrow().polling() == Polling::Done;
    // Settled and paused. Not "a picture shown": a paused player renders
    // only if mpv's picture comes before the poll that settles it.
    let paused = |p: &Player| idle(p) && p.state() == PlaybackState::Paused;
    let (settled, _) = p.until(pid, paused);
    assert!(settled, "the file never settled paused: {:?}", p.state());
    // So the app polls it no more: only the exit's wake can tell it.
    assert!(!crate::is_video_active());

    // Not SIGSEGV: Rust's handler for it lets the process go on from a
    // signal no fault raised, as this one.
    rustix::process::kill_process(
        rustix::process::Pid::from_raw(pid as i32).unwrap(),
        rustix::process::Signal::ABORT,
    )
    .unwrap();
    let (failed, _) = p.until(pid, |p| matches!(p.state(), PlaybackState::Error(_)));
    assert!(failed, "the crash was not seen: {:?}", p.state());
    let PlaybackState::Error(reason) = p.state() else {
        unreachable!()
    };
    assert!(reason.contains("SIGABRT"), "{reason}");
    assert!(!exists(pid), "the crashed process must be reaped");
}

#[test]
fn a_decoder_that_stops_answering_is_ended() {
    let Some(_) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let timeout = Duration::from_millis(1500);
    tests_spawned::take();
    let p = Player::new(
        &long_file(&dir),
        &isolated(decoder(DECODER).timeout(timeout)),
    )
    .unwrap();
    let pid = spawned();
    let (playing, _) = p.until(pid, |p| p.player.has_frame.get());
    assert!(playing, "the first picture never came: {:?}", p.state());

    let stopped = Instant::now();
    rustix::process::kill_process(
        rustix::process::Pid::from_raw(pid as i32).unwrap(),
        rustix::process::Signal::STOP,
    )
    .unwrap();
    let (failed, _) = p.until(pid, |p| matches!(p.state(), PlaybackState::Error(_)));
    assert!(failed, "the hang was not seen: {:?}", p.state());
    assert!(stopped.elapsed() >= timeout, "ended before its timeout");
    let PlaybackState::Error(reason) = p.state() else {
        unreachable!()
    };
    assert!(reason.contains("did not answer"), "{reason}");
    assert!(gone(pid), "the hung process must be killed and reaped");
}

/// A decoder left idle for longer than its timeout is not taken for hung,
/// though the app polls it by hand, and plays when asked; a seek before the
/// start does not end it either.
#[test]
fn an_idle_decoder_is_not_hung() {
    let Some(_) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let small = write(&dir, "small.avi", &media::small_avi());
    // Well past the child's 500 ms heartbeat, which keeps it from being
    // taken for hung while it settles on a loaded machine.
    let timeout = Duration::from_millis(1500);
    let options = isolated(decoder(DECODER).timeout(timeout)).paused(true);
    tests_spawned::take();
    let p = Player::new(&small, &options).unwrap();
    let pid = spawned();
    let idle = |p: &Player| p.player.inner.borrow().polling() == Polling::Done;
    // Settled and paused. Not "a picture shown": a paused player renders
    // only if mpv's picture comes before the poll that settles it.
    let paused = |p: &Player| idle(p) && p.state() == PlaybackState::Paused;
    let (settled, _) = p.until(pid, paused);
    assert!(settled, "the file never settled paused: {:?}", p.state());

    let quiet = Instant::now();
    while quiet.elapsed() < timeout * 2 {
        p.player.poll();
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(p.state(), PlaybackState::Paused);
    p.player.seek(-1.0);
    p.player.play();
    let (state, _) = p.run(pid);
    assert_eq!(state, PlaybackState::Ended);
}

/// What `play()` and `pause()` do after the end is as in this process
/// (`native/tests/replay.rs`), and after a failure the error stays.
#[test]
fn an_ended_isolated_video_can_be_played_again() {
    let Some(_) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let small = write(&dir, "small.avi", &media::small_avi());
    tests_spawned::take();
    let p = Player::new(&small, &isolated(decoder(DECODER))).unwrap();
    let pid = spawned();
    let quiet = |_: &Player| !crate::is_video_active();
    assert_eq!(p.run(pid).0, PlaybackState::Ended);

    p.player.pause();
    assert_eq!(p.state(), PlaybackState::Ended);
    p.player.play();
    assert_eq!(p.player.position.get(), 0.0);
    let moving = |p: &Player| (0.01..0.3).contains(&p.player.position.get());
    assert!(p.until(pid, moving).0, "not from the beginning");
    assert_eq!(p.run(pid).0, PlaybackState::Ended);

    p.player.pause();
    p.player.play();
    p.player.pause();
    assert!(p.until(pid, quiet).0, "polled for good: {:?}", p.state());
    assert_eq!(p.state(), PlaybackState::Paused);
    p.player.play();
    assert_eq!(p.run(pid).0, PlaybackState::Ended);

    // Sought back, it plays from there, and is shown there first.
    p.player.seek(0.2);
    assert_eq!(p.state(), PlaybackState::Paused);
    assert!(p.until(pid, quiet).0, "polled for good: {:?}", p.state());
    assert_eq!(p.state(), PlaybackState::Paused);
    p.player.play();
    let mut first = f64::INFINITY;
    let (ended, _) = p.until(pid, |p| {
        first = first.min(p.player.position.get());
        p.state() == PlaybackState::Ended
    });
    assert!(ended, "{:?}", p.state());
    assert!(first > 0.15, "played from {first}");

    let bad = write(&dir, "bad.avi", b"not a video at all");
    p.player.set_source(bad.to_str().unwrap());
    p.player.play();
    let pid = spawned();
    assert!(matches!(p.run(pid).0, PlaybackState::Error(_)));
    p.player.play();
    assert!(p.until(pid, quiet).0, "polled for good: {:?}", p.state());
    assert!(matches!(p.state(), PlaybackState::Error(_)));
}

/// A decoder that sends a frame over the player's limits, as a compromised
/// one could, is ended before the app reads a byte of it.
#[test]
fn a_frame_over_the_limits_ends_the_decoder() {
    let dir = tempfile::tempdir().unwrap();
    // The lying decoder plays nothing: any file is as good.
    let file = write(&dir, "any.avi", b"RIFF");
    let options = PlayerOptions::new().untrusted(
        UntrustedOptions::new()
            .max_side(16)
            .isolated(decoder(LYING_DECODER)),
    );
    // The app's side loads libmpv for the decoder's sake.
    let Some(_) = libmpv() else { return };
    tests_spawned::take();
    let p = Player::new(&file, &options).unwrap();
    let pid = spawned();
    let (failed, _) = p.until(pid, |p| matches!(p.state(), PlaybackState::Error(_)));
    assert!(failed, "the lie was not seen: {:?}", p.state());
    let PlaybackState::Error(reason) = p.state() else {
        unreachable!()
    };
    assert!(reason.contains("17x1 frame"), "{reason}");
    assert!(
        p.frames.lock().unwrap().is_empty(),
        "no picture of it is shown"
    );
    assert!(gone(pid));
}

/// Without the call at the start of `main`, the program run again would be
/// the app, not a decoder.
#[test]
fn the_app_itself_is_started_only_if_main_makes_the_call() {
    let Err(VideoError::DecoderProcess(reason)) = Process::spawn(&Isolation::new(), false) else {
        panic!("started without the call");
    };
    assert!(reason.contains("run_isolated_decoder_if_asked"), "{reason}");
}

const DECODER: &str = "native::isolated::tests::decoder_process";
const LYING_DECODER: &str = "native::isolated::tests::lying_decoder";
