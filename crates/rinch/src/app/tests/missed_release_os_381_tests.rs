//! A pointer move that carries the desktop shell's proof of a missed release
//! (issue #381: the OS says no mouse button is held, confirmed against the
//! event stream by `rinch_runtime::release_watch`) ends every press gesture of
//! the document the way the press and blur heals do (#381, #1028): a
//! pointer-capture drag through `on_cancel`, never `on_end`, and an element
//! drag cancelled, never dropped. The move itself is then a plain hover move.
//! The shell's side, and the OS query, are pinned in
//! `shell/rinch_runtime/release_watch_381_tests.rs`.

use super::missed_release_381_tests::{ELSEWHERE, LAST_MOVE, arm_and_lose_the_release, mount};
use super::missed_release_1028_tests::{
    EMPTY, OVER_TARGET, mount_dnd, move_to, release, strand_a_dom_drag,
};
use super::*;

/// Where the proving move goes: off the press, the last move and the stray
/// release, so a callback handed the wrong point reads a different number.
const PROVING_MOVE: (f32, f32) = (377.0, 219.0);

fn proved_move(app: &mut RinchApp, at: (f32, f32)) {
    let _proof = crate::app::released_buttons::report();
    move_to(app, at);
}

/// Positive control: without the proof a move drives the drag as ever.
#[test]
fn an_unproved_move_drives_the_drag() {
    let (mut app, log) = mount();
    arm_and_lose_the_release(&mut app, &log);
    move_to(&mut app, PROVING_MOVE);
    assert_eq!(*log.moves.borrow(), vec![LAST_MOVE, PROVING_MOVE]);
    assert!(log.cancels.borrow().is_empty());
}

/// The proof cancels the drag once, at the last point `on_move` saw, before
/// the move drives anything; nothing after it — moves, a late release —
/// commits or cancels again.
#[test]
fn a_proved_move_cancels_the_drag_once() {
    let (mut app, log) = mount();
    arm_and_lose_the_release(&mut app, &log);
    proved_move(&mut app, PROVING_MOVE);
    assert_eq!(
        *log.cancels.borrow(),
        vec![LAST_MOVE],
        "put back at the last move"
    );
    assert!(log.ends.borrow().is_empty(), "nothing committed");
    assert_eq!(
        *log.moves.borrow(),
        vec![LAST_MOVE],
        "the proving move drives nothing"
    );
    assert!(!rinch_core::Drag::is_active());

    move_to(&mut app, ELSEWHERE);
    release(&mut app, ELSEWHERE);
    assert_eq!(log.cancels.borrow().len(), 1, "exactly once");
    assert!(
        log.ends.borrow().is_empty(),
        "the late release commits nothing"
    );
    assert_eq!(log.moves.borrow().len(), 1);
}

/// The proof is one move's: taken by the first move under it, it does not
/// end a drag armed later, even under the same report.
#[test]
fn the_proof_is_taken_by_one_move() {
    let (mut app, log) = mount();
    let _proof = crate::app::released_buttons::report();
    move_to(&mut app, ELSEWHERE);
    arm_and_lose_the_release(&mut app, &log);
    move_to(&mut app, PROVING_MOVE);
    assert!(log.cancels.borrow().is_empty());
    assert_eq!(*log.moves.borrow(), vec![LAST_MOVE, PROVING_MOVE]);
}

/// An element drag (#1028's gesture) stranded over a drop target is
/// cancelled by the proof — `ondragleave` and `ondragend`, no `ondrop` — and
/// the late release drops nothing.
#[test]
fn a_proved_move_cancels_a_stranded_element_drag() {
    let (mut app, log) = mount_dnd();
    strand_a_dom_drag(&mut app);
    proved_move(&mut app, OVER_TARGET);
    assert!(app.active_dnd.is_none(), "the drag is over");
    assert_eq!(log.ends.get(), 1, "the source hears ondragend");
    assert_eq!(log.leaves.get(), 1, "the target hears ondragleave");
    release(&mut app, OVER_TARGET);
    move_to(&mut app, EMPTY);
    assert_eq!(log.drops.get(), 0, "nothing dropped");
    assert_eq!(log.ends.get(), 1, "one ending");
}
