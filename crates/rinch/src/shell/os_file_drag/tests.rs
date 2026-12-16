use super::*;

/// `PlatformEvent` has no `PartialEq`: steps compare by their `Debug` form.
#[track_caller]
fn assert_steps(actual: Vec<DragStep>, expected: Vec<DragStep>) {
    assert_eq!(format!("{actual:#?}"), format!("{expected:#?}"));
}

fn id(n: i64) -> DataTransferId {
    DataTransferId::from_raw(n)
}

fn uris() -> Vec<String> {
    vec![
        "file:///home/me/a%20b.png".to_owned(),
        "https://example.com/x.png".to_owned(),
        "file:///home/me/c.txt".to_owned(),
    ]
}

#[cfg(unix)]
fn paths() -> Vec<PathBuf> {
    vec![
        PathBuf::from("/home/me/a b.png"),
        PathBuf::from("/home/me/c.txt"),
    ]
}

fn now() -> Instant {
    Instant::now()
}

/// Wayland, Windows, macOS: the position comes with the enter, so the
/// URI list is asked for at once; its paths hover, then drop.
#[cfg(unix)]
#[test]
fn a_drag_with_a_position_on_enter_hovers_its_paths_then_drops_them() {
    let mut d = OsFileDrag::default();
    let steps = d.entered(id(7), Some((10.5, 20.25)), true);
    assert_steps(
        steps,
        vec![
            DragStep::Accept(id(7)),
            DragStep::Fetch(id(7)),
            DragStep::Emit(PlatformEvent::FileDragMoved {
                position: (10.5, 20.25),
            }),
        ],
    );
    let serial = AsyncRequestSerial::get();
    assert!(d.fetch_started(id(7), Ok(serial)).is_empty());
    assert_steps(
        d.moved(id(7), (30.0, 40.0)),
        vec![DragStep::Emit(PlatformEvent::FileDragMoved {
            position: (30.0, 40.0),
        })],
    );
    assert_steps(
        d.received(id(7), serial, Some(uris())),
        paths()
            .into_iter()
            .map(|path| {
                DragStep::Emit(PlatformEvent::FileHoverEnter {
                    path,
                    position: (30.0, 40.0),
                })
            })
            .collect(),
    );
    let steps = d.moved(id(7), (31.0, 41.0));
    assert_eq!(steps.len(), 1, "no second fetch: {steps:?}");
    assert_steps(
        d.dropped(id(7), now()),
        vec![DragStep::Emit(PlatformEvent::FileDropped {
            paths: paths(),
            position: (31.0, 41.0),
        })],
    );
    // The drag is over: a late leave cancels nothing.
    assert!(d.left(id(7)).is_empty());
    assert_eq!(d.next_deadline(), None);
}

/// X11: no position on enter; the first position asks for the data.
#[test]
fn a_drag_without_a_position_on_enter_fetches_at_its_first_position() {
    let mut d = OsFileDrag::default();
    assert_steps(d.entered(id(1), None, true), vec![DragStep::Accept(id(1))]);
    assert_steps(
        d.moved(id(1), (5.0, 6.0)),
        vec![
            DragStep::Fetch(id(1)),
            DragStep::Emit(PlatformEvent::FileDragMoved {
                position: (5.0, 6.0),
            }),
        ],
    );
}

/// A drop before the URI list has arrived is handed over when it does,
/// at the drop's position; a read that would block waits for the next.
#[cfg(unix)]
#[test]
fn a_drop_before_the_paths_waits_for_them() {
    let mut d = OsFileDrag::default();
    d.entered(id(2), Some((1.0, 2.0)), true);
    let serial = AsyncRequestSerial::get();
    d.fetch_started(id(2), Ok(serial));
    let t = now();
    assert!(d.dropped(id(2), t).is_empty());
    assert_eq!(d.next_deadline(), Some(t + DROP_TIMEOUT));
    // Neither a later move nor a leave touches a dropped drag.
    assert!(d.moved(id(2), (9.0, 9.0)).is_empty());
    assert!(d.left(id(2)).is_empty());
    assert!(d.received(id(2), serial, None).is_empty(), "would block");
    let other = AsyncRequestSerial::get();
    assert!(
        d.received(id(2), other, Some(uris())).is_empty(),
        "not its serial"
    );
    assert!(
        d.received(id(3), serial, Some(uris())).is_empty(),
        "not its transfer"
    );
    assert_steps(
        d.received(id(2), serial, Some(uris())),
        vec![DragStep::Emit(PlatformEvent::FileDropped {
            paths: paths(),
            position: (1.0, 2.0),
        })],
    );
    assert_eq!(d.next_deadline(), None);
}

/// A hover whose fetch fails warns once (not on every move) and asks
/// again at the drop; a drop whose fetch fails too ends with no paths.
#[test]
fn a_failed_fetch_warns_once_and_is_asked_again_at_the_drop() {
    let mut d = OsFileDrag::default();
    d.entered(id(3), Some((4.0, 5.0)), true);
    assert_steps(
        d.fetch_started(id(3), Err("no".into())),
        vec![DragStep::Warn(
            "could not read a file drag's paths: no".into(),
        )],
    );
    // No second fetch on a move, so no second warning.
    assert_steps(
        d.moved(id(3), (4.0, 5.0)),
        vec![DragStep::Emit(PlatformEvent::FileDragMoved {
            position: (4.0, 5.0),
        })],
    );
    assert_steps(d.dropped(id(3), now()), vec![DragStep::Fetch(id(3))]);
    assert_steps(
        d.fetch_started(id(3), Err("no".into())),
        vec![DragStep::Emit(PlatformEvent::FileDropped {
            paths: Vec::new(),
            position: (4.0, 5.0),
        })],
    );
    assert_eq!(d.next_deadline(), None);
}

#[test]
fn a_drag_that_leaves_is_cancelled() {
    let mut d = OsFileDrag::default();
    d.entered(id(4), Some((0.5, 0.5)), true);
    assert_steps(
        d.left(id(4)),
        vec![DragStep::Emit(PlatformEvent::FileHoverCancelled)],
    );
    assert!(d.moved(id(4), (1.0, 1.0)).is_empty());
}

/// A leave names its transfer: one naming another leaves the hover be.
#[test]
fn a_leave_for_another_transfer_cancels_nothing() {
    let mut d = OsFileDrag::default();
    d.entered(id(4), Some((0.5, 0.5)), true);
    assert!(d.left(id(40)).is_empty());
    assert_eq!(d.moved(id(4), (1.0, 1.0)).len(), 2, "still hovering");
}

/// Text or an image's bytes is no file drag: not accepted, no events.
#[test]
fn a_drag_without_a_uri_list_is_ignored() {
    let mut d = OsFileDrag::default();
    assert!(d.entered(id(5), Some((1.0, 1.0)), false).is_empty());
    assert!(d.moved(id(5), (2.0, 2.0)).is_empty());
    assert!(d.dropped(id(5), now()).is_empty());
    assert!(d.left(id(5)).is_empty());
}

/// A new drag ends one whose end never came, with a cancel, whether or
/// not the new one is a file drag; the old one's events are ignored after.
#[test]
fn a_new_drag_cancels_a_stale_one() {
    let mut d = OsFileDrag::default();
    d.entered(id(8), Some((1.0, 1.0)), true);
    let steps = d.entered(id(9), Some((2.0, 2.0)), true);
    assert_eq!(
        format!("{:?}", steps[0]),
        format!("{:?}", DragStep::Emit(PlatformEvent::FileHoverCancelled))
    );
    assert!(d.moved(id(8), (3.0, 3.0)).is_empty());
    assert_eq!(d.moved(id(9), (3.0, 3.0)).len(), 2);

    assert_steps(
        d.entered(id(10), Some((2.0, 2.0)), false),
        vec![DragStep::Emit(PlatformEvent::FileHoverCancelled)],
    );
    assert!(
        d.moved(id(9), (3.0, 3.0)).is_empty(),
        "a text drag ended it"
    );
    assert!(d.left(id(9)).is_empty());
}

/// A new drag entering ends a drop still waiting for its paths: one
/// warning, one `FileHoverCancelled` (which clears the app's drag state)
/// before the new drag is accepted, and the old drop's late paths are
/// ignored, so they cannot land at the new drag's caret or end it.
#[test]
fn a_new_drag_ends_a_pending_drop() {
    let mut d = OsFileDrag::default();
    d.entered(id(11), Some((1.0, 1.0)), true);
    let serial = AsyncRequestSerial::get();
    d.fetch_started(id(11), Ok(serial));
    assert!(d.dropped(id(11), now()).is_empty());
    let steps = d.entered(id(12), None, true);
    assert_eq!(steps.len(), 3, "{steps:?}");
    assert!(matches!(steps[0], DragStep::Warn(_)), "{steps:?}");
    assert_eq!(
        format!("{:?}", &steps[1..]),
        format!(
            "{:?}",
            [
                DragStep::Emit(PlatformEvent::FileHoverCancelled),
                DragStep::Accept(id(12)),
            ]
        )
    );
    assert_eq!(d.next_deadline(), None);
    assert!(d.received(id(11), serial, Some(uris())).is_empty());
    // A text drag ends it too.
    d.entered(id(13), Some((1.0, 1.0)), true);
    d.fetch_started(id(13), Ok(AsyncRequestSerial::get()));
    d.dropped(id(13), now());
    let steps = d.entered(id(14), None, false);
    assert_eq!(steps.len(), 2, "{steps:?}");
    assert!(matches!(
        steps[1],
        DragStep::Emit(PlatformEvent::FileHoverCancelled)
    ));
    assert_eq!(d.next_deadline(), None);
}

/// A drop whose paths never come (X11's failed selection read sends no
/// answer) is cancelled at its deadline, not before, and warns once.
#[test]
fn a_drop_whose_paths_never_come_is_cancelled_at_its_deadline() {
    let mut d = OsFileDrag::default();
    d.entered(id(13), Some((1.0, 1.0)), true);
    let serial = AsyncRequestSerial::get();
    d.fetch_started(id(13), Ok(serial));
    let t = now();
    d.dropped(id(13), t);
    assert!(
        d.expire(t + DROP_TIMEOUT - Duration::from_millis(1))
            .is_empty()
    );
    let steps = d.expire(t + DROP_TIMEOUT);
    assert_eq!(steps.len(), 2, "{steps:?}");
    assert!(matches!(steps[0], DragStep::Warn(_)));
    assert_eq!(
        format!("{:?}", steps[1]),
        format!("{:?}", DragStep::Emit(PlatformEvent::FileHoverCancelled))
    );
    assert_eq!(d.next_deadline(), None);
    // A late answer finds nothing.
    assert!(d.received(id(13), serial, Some(uris())).is_empty());
}

#[test]
fn a_read_that_would_block_or_deadlock_is_retried() {
    let err = |kind| Err(io::Error::from(kind));
    assert_eq!(
        uris_from(Ok(vec!["file:///a".into()])),
        Some(vec!["file:///a".into()])
    );
    assert_eq!(uris_from(err(io::ErrorKind::WouldBlock)), None);
    assert_eq!(uris_from(err(io::ErrorKind::Deadlock)), None);
    assert_eq!(uris_from(err(io::ErrorKind::InvalidData)), Some(Vec::new()));
}

/// A [`DragHost`] that records what it was asked.
#[derive(Default)]
struct FakeHost {
    log: Vec<String>,
    fetch_fails: bool,
    accept_fails: bool,
    serials: Vec<AsyncRequestSerial>,
}

impl DragHost for FakeHost {
    fn accept(&mut self, id: DataTransferId, actions: &[DndAction]) -> Result<(), String> {
        self.log
            .push(format!("accept {} {actions:?}", id.into_raw()));
        if self.accept_fails {
            Err("refused".into())
        } else {
            Ok(())
        }
    }
    fn fetch_uri_list(&mut self, id: DataTransferId) -> Result<AsyncRequestSerial, String> {
        self.log.push(format!("fetch {}", id.into_raw()));
        if self.fetch_fails {
            return Err("gone".into());
        }
        let serial = AsyncRequestSerial::get();
        self.serials.push(serial);
        Ok(serial)
    }
    fn emit(&mut self, event: PlatformEvent) {
        self.log.push(format!("emit {event:?}"));
    }
    fn warn(&mut self, message: String) {
        self.log.push(format!("warn {message}"));
    }
}

/// The steps reach the host in order: accepted as copy-then-move, the
/// fetch's serial fed back (so the answer is recognised), events emitted.
#[cfg(unix)]
#[test]
fn run_steps_accepts_fetches_and_emits_in_order() {
    let mut d = OsFileDrag::default();
    let mut host = FakeHost::default();
    let steps = d.entered(id(20), Some((3.0, 4.0)), true);
    run_steps(&mut d, steps, &mut host);
    assert_eq!(
        host.log,
        vec![
            "accept 20 [Copy, Move]".to_owned(),
            "fetch 20".to_owned(),
            format!(
                "emit {:?}",
                PlatformEvent::FileDragMoved {
                    position: (3.0, 4.0)
                }
            ),
        ]
    );
    let serial = host.serials[0];
    let steps = d.received(id(20), serial, Some(vec!["file:///x/y.png".into()]));
    assert_eq!(
        steps.len(),
        1,
        "the fed-back serial is the drag's: {steps:?}"
    );
}

/// A refused accept and a failed fetch are logged; the failed fetch's
/// warning comes once however often the drag moves.
#[test]
fn run_steps_logs_failures_once_per_drag() {
    let mut d = OsFileDrag::default();
    let mut host = FakeHost {
        fetch_fails: true,
        accept_fails: true,
        ..Default::default()
    };
    let steps = d.entered(id(21), Some((1.0, 1.0)), true);
    run_steps(&mut d, steps, &mut host);
    for _ in 0..5 {
        let steps = d.moved(id(21), (2.0, 2.0));
        run_steps(&mut d, steps, &mut host);
    }
    let warnings: Vec<_> = host.log.iter().filter(|l| l.starts_with("warn")).collect();
    assert_eq!(
        warnings,
        vec![
            "warn could not accept a file drag: refused",
            "warn could not read a file drag's paths: gone",
        ]
    );
    assert_eq!(
        host.log.iter().filter(|l| l.starts_with("fetch")).count(),
        1
    );
}

#[cfg(unix)]
#[test]
fn file_uris_decode_to_paths() {
    assert_eq!(
        file_uri_to_path("file:///tmp/a%20b%25c.png"),
        Some(PathBuf::from("/tmp/a b%c.png"))
    );
    assert_eq!(
        file_uri_to_path("file://localhost/tmp/x"),
        Some(PathBuf::from("/tmp/x"))
    );
    assert_eq!(
        file_uri_to_path("file:///tmp/%C3%A9t%C3%A9\r"),
        Some(PathBuf::from("/tmp/été"))
    );
    assert_eq!(file_uri_to_path("https://example.com/a"), None);
    assert_eq!(file_uri_to_path("not a uri"), None);
}
