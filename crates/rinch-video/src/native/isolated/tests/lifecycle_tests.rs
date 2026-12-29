//! What the app's main thread does not wait for (#3620): a new source's
//! decoder process to be ready, and a process that closed its socket to
//! exit. Creating a player still waits for its process to be ready, so that
//! what the process refuses is creation's error.
//!
//! The decoders here are fakes, which play nothing: the app's side loads
//! libmpv for the decoder's sake, so these need one too.

use super::*;
use crate::native::isolated::wire::Failure;

/// Not a test: a decoder that never answers its `Init`, and exits once the
/// app closes its socket.
#[test]
fn silent_decoder() {
    fake_decoder(|socket, _, buffer| {
        let _ = wire::recv(socket.as_fd(), buffer, true);
    });
}

/// Not a test: a decoder whose player cannot start, which says why and
/// exits.
#[test]
fn refusing_decoder() {
    fake_decoder(|socket, _, _| {
        let failed = Report::Failed(Failure::Other(REFUSAL.into()));
        let _ = wire::send(socket.as_fd(), &failed.encode(), None, true);
    });
}

/// Not a test: a decoder that says it is ready, closes its socket and does
/// not exit. It stops itself once its socket is closed, so that the test can
/// tell when it has.
#[test]
fn lingering_decoder() {
    fake_decoder(|socket, _, _| {
        let _ = wire::send(socket.as_fd(), &Report::Ready.encode(), None, true);
        // Shut down, not only closed: a child that another test is starting
        // may still hold a copy of this end, which would keep it open for a
        // moment after this process has stopped.
        let _ = rustix::net::shutdown(&socket, rustix::net::Shutdown::Both);
        drop(socket);
        let me = rustix::process::getpid();
        let _ = rustix::process::kill_process(me, rustix::process::Signal::STOP);
        // Continued by something else: still not exiting.
        loop {
            std::thread::sleep(Duration::from_secs(60));
        }
    });
}

const REFUSAL: &str = "this decoder refuses every file";

/// A file for a fake decoder, which reads none.
fn any_file(dir: &tempfile::TempDir) -> std::path::PathBuf {
    write(dir, "any.avi", b"RIFF")
}

/// An isolated player with no source, so no process yet.
fn no_source(isolation: Isolation) -> Player {
    let p = Player::new(Path::new(""), &isolated(isolation)).unwrap();
    assert!(tests_spawned::take().is_empty());
    p
}

/// Whether process `pid` is stopped (by a signal).
fn stopped(pid: u32) -> bool {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    // The state follows the name, which is in parentheses and may hold any.
    stat.rsplit_once(") ")
        .is_some_and(|(_, rest)| rest.starts_with('T'))
}

fn error_of(p: &Player) -> String {
    match p.state() {
        PlaybackState::Error(reason) => reason,
        other => panic!("not an error: {other:?}"),
    }
}

/// `set_source` starts the new process and returns: the player is `Loading`
/// until a poll reads that the process is ready. One that never is fails
/// after the timeout, by a poll. (A player created with no source, then given
/// one, is how an app creates an isolated player without waiting: #3637.)
#[test]
fn a_new_source_does_not_wait_for_its_decoder() {
    let dir = tempfile::tempdir().unwrap();
    let file = any_file(&dir);
    let Some(_) = libmpv() else { return };
    let timeout = Duration::from_millis(1000);
    let p = no_source(decoder(SILENT_DECODER).timeout(timeout));

    let asked = Instant::now();
    p.player.set_source(file.to_str().unwrap());
    let pid = spawned();
    assert_eq!(
        p.state(),
        PlaybackState::Loading,
        "set_source waited for its decoder process"
    );
    assert!(exists(pid));

    let (failed, _) = p.until(pid, |p| matches!(p.state(), PlaybackState::Error(_)));
    assert!(
        failed,
        "the silent decoder was never given up: {:?}",
        p.state()
    );
    assert!(asked.elapsed() >= timeout, "given up before its timeout");
    assert!(
        error_of(&p).contains("was not ready within"),
        "{}",
        error_of(&p)
    );
    assert!(gone(pid), "the silent process must be killed and reaped");
}

/// Creating a player waits for its process: one that never answers is
/// creation's error, after the timeout.
#[test]
fn creating_a_player_waits_for_its_decoder() {
    let dir = tempfile::tempdir().unwrap();
    let file = any_file(&dir);
    let Some(_) = libmpv() else { return };
    let timeout = Duration::from_millis(500);
    tests_spawned::take();
    let asked = Instant::now();
    let created = Player::new(&file, &isolated(decoder(SILENT_DECODER).timeout(timeout)));
    let pid = spawned();
    let Err(VideoError::DecoderProcess(reason)) = created else {
        panic!("created with a decoder that never answered");
    };
    assert!(asked.elapsed() >= timeout, "given up before its timeout");
    assert!(reason.contains("was not ready within"), "{reason}");
    assert!(gone(pid));
}

/// A process whose player cannot start says why: creation's error, or the
/// new source's, read by a poll.
#[test]
fn a_refusing_decoder_is_the_error() {
    let dir = tempfile::tempdir().unwrap();
    let file = any_file(&dir);
    let Some(_) = libmpv() else { return };
    tests_spawned::take();
    let created = Player::new(&file, &isolated(decoder(REFUSING_DECODER)));
    let pid = spawned();
    let Err(VideoError::DecoderProcess(reason)) = created else {
        panic!("created with a decoder that refused");
    };
    assert_eq!(reason, REFUSAL);
    assert!(gone(pid));

    let p = no_source(decoder(REFUSING_DECODER));
    p.player.set_source(file.to_str().unwrap());
    let pid = spawned();
    assert_eq!(p.state(), PlaybackState::Loading);
    let (failed, _) = p.until(pid, |p| matches!(p.state(), PlaybackState::Error(_)));
    assert!(failed, "the refusal was not seen: {:?}", p.state());
    assert!(error_of(&p).contains(REFUSAL), "{}", error_of(&p));
    // It may say why before it exits: its exit's wake then reaps it, through
    // the main-thread queue, which `until` drains.
    let (reaped, _) = p.until(pid, |_| !exists(pid));
    assert!(reaped, "the refusing process must be reaped");
}

/// A process that closed its socket and does not exit is given its grace
/// after the poll that found it closed, not by it; it is then killed, and the
/// player says so.
#[test]
fn a_decoder_that_closed_its_socket_is_not_waited_for() {
    lingering(true);
}

/// The same for a player nothing polls (paused, or polled once by hand): its
/// process is still killed after its grace, and its exit wakes the player.
#[test]
fn a_decoder_that_closed_its_socket_is_ended_though_nothing_polls() {
    lingering(false);
}

fn lingering(polled: bool) {
    let dir = tempfile::tempdir().unwrap();
    let file = any_file(&dir);
    let Some(_) = libmpv() else { return };
    tests_spawned::take();
    let p = Player::new(&file, &isolated(decoder(LINGERING_DECODER))).unwrap();
    let pid = spawned();
    if !polled {
        crate::unregister_active_player(&p.player);
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while !stopped(pid) {
        assert!(
            Instant::now() < deadline,
            "the decoder never closed its socket"
        );
        std::thread::sleep(Duration::from_millis(2));
    }

    // This poll finds the socket closed.
    p.player.poll();
    assert!(
        exists(pid),
        "the poll waited out the process's grace, then killed and reaped it"
    );
    assert!(
        !matches!(p.state(), PlaybackState::Error(_)),
        "how it ended is not known yet"
    );
    assert_eq!(
        p.player.inner.borrow().polling(),
        Polling::Needed,
        "polled until it is reaped"
    );

    // Polled only through `poll_active_players`, which has it only if
    // `polled`, and by its exit's wake.
    let (failed, _) = p.until(pid, |p| matches!(p.state(), PlaybackState::Error(_)));
    assert!(
        failed,
        "the lingering process was never ended: {:?}",
        p.state()
    );
    assert!(error_of(&p).contains("SIGKILL"), "{}", error_of(&p));
    assert!(!exists(pid), "reaped once its end is said");
}

/// What is asked of a player whose new process is not ready yet reaches the
/// process once it is, in order.
#[test]
fn a_new_source_takes_what_is_asked_before_it_is_ready() {
    let Some(_) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let small = write(&dir, "small.avi", &media::small_avi());
    let p = Player::new(Path::new(""), &isolated(decoder(DECODER)).paused(true)).unwrap();
    assert!(tests_spawned::take().is_empty());
    p.player.set_source(small.to_str().unwrap());
    let pid = spawned();
    p.player.set_volume(0.25);
    p.player.play();
    let (state, _) = p.run(pid);
    assert_eq!(state, PlaybackState::Ended);
    assert_eq!(p.player.volume.get(), 0.25);
}

const SILENT_DECODER: &str = "native::isolated::tests::lifecycle_tests::silent_decoder";
const REFUSING_DECODER: &str = "native::isolated::tests::lifecycle_tests::refusing_decoder";
const LINGERING_DECODER: &str = "native::isolated::tests::lifecycle_tests::lingering_decoder";
