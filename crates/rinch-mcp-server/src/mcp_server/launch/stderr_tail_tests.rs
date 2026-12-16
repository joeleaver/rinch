use super::*;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Issue #2482: a launched app that writes far more than a pipe holds
/// (64 KiB) to stderr runs to the end instead of blocking on a full pipe,
/// and the tail kept is the end of what it wrote.
#[cfg(unix)]
#[test]
fn a_child_writing_more_than_a_pipe_holds_is_not_blocked() {
    let mut child = Command::new("sh")
        .args([
            "-c",
            "head -c 600000 /dev/zero | tr '\\0' x >&2; printf END >&2",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("sh runs");
    let tail = StderrTail::spawn(child.stderr.take().unwrap());
    let t0 = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if t0.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            panic!("the child is blocked writing to its stderr");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success());
    let got = tail.finish(Duration::from_secs(5));
    assert_eq!(got.len(), StderrTail::KEEP, "the tail is capped");
    assert!(got.ends_with("xxxEND"), "{:?}", &got[got.len() - 10..]);
}

#[test]
fn tail_chars_cuts_on_a_char_boundary() {
    assert_eq!(tail_chars("abc", 10), "abc");
    assert_eq!(tail_chars("abcdef", 2), "ef");
    // "é" is two bytes: a cut inside it moves past it.
    assert_eq!(tail_chars("aé", 1), "");
    assert_eq!(tail_chars("aéb", 2), "b");
}
