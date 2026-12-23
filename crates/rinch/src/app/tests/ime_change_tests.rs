//! `ImeState::change_to`, the decision the desktop shell and an embed host
//! share (#1147).

use super::{ImeChange, ImeState};
use rinch_core::ElementBounds;

const A: ElementBounds = ElementBounds {
    x: 12.0,
    y: 30.0,
    width: 1.0,
    height: 18.0,
};
const B: ElementBounds = ElementBounds {
    x: 47.0,
    y: 30.0,
    width: 1.0,
    height: 18.0,
};

fn on(area: Option<ElementBounds>) -> ImeState {
    ImeState {
        enabled: true,
        cursor_area: area,
    }
}

#[test]
fn each_request_is_made_once_and_only_on_a_change() {
    let mut applied = ImeState::default();
    assert_eq!(applied.change_to(ImeState::default()), None);
    assert_eq!(
        applied.change_to(on(Some(A))),
        Some(ImeChange::Enable {
            cursor_area: Some(A)
        })
    );
    assert_eq!(applied.change_to(on(Some(A))), None);
    assert_eq!(
        applied.change_to(on(Some(B))),
        Some(ImeChange::Update { cursor_area: B })
    );
    // An Update is made once: the moved caret is now the applied one.
    assert_eq!(applied.change_to(on(Some(B))), None);
    // A caret that goes away asks for nothing, and its return moves the box.
    assert_eq!(applied.change_to(on(None)), None);
    assert_eq!(
        applied.change_to(on(Some(B))),
        Some(ImeChange::Update { cursor_area: B })
    );
    // Off: the area it reports does not matter, and nothing is asked twice.
    let off = ImeState {
        enabled: false,
        cursor_area: Some(A),
    };
    assert_eq!(applied.change_to(off), Some(ImeChange::Disable));
    assert_eq!(applied.change_to(off), None);
    // Back on with no caret yet: an Enable without an area.
    assert_eq!(
        applied.change_to(on(None)),
        Some(ImeChange::Enable { cursor_area: None })
    );
}

/// A composition an editor ended itself: off and on again, over two answers.
#[test]
fn a_restart_switches_an_input_method_that_stays_on_off_and_on() {
    let mut applied = on(Some(A));
    assert_eq!(applied.restart_to(on(Some(B))), Some(ImeChange::Disable));
    assert_eq!(
        applied.change_to(on(Some(B))),
        Some(ImeChange::Enable {
            cursor_area: Some(B)
        })
    );
    // One going off, or that was off, is an ordinary change.
    assert_eq!(
        applied.restart_to(ImeState::default()),
        Some(ImeChange::Disable)
    );
    assert_eq!(applied.restart_to(ImeState::default()), None);
    assert_eq!(
        applied.restart_to(on(None)),
        Some(ImeChange::Enable { cursor_area: None })
    );
}
