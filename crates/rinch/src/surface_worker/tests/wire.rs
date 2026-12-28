//! What crosses to a web worker comes out as it went in.

use super::super::steps::Step;
use super::super::wire::ToWorker;
use super::super::*;
use crate::raw_input::{RawButton, RawModifiers, RawTouchPhase};
use crate::render_surface::{SurfacePointer, SurfacePointerKind};

fn there_and_back<T: WorkerMessage + Clone + PartialEq + std::fmt::Debug>(value: T) {
    let bytes = value.clone().into_bytes();
    assert_eq!(T::from_bytes(bytes), Some(value));
}

fn inputs() -> Vec<RawInput> {
    let modifiers = [
        (true, false, false, false),
        (false, true, false, false),
        (false, false, true, false),
        (false, false, false, true),
    ]
    .map(|(shift, ctrl, alt, meta)| RawModifiers {
        shift,
        ctrl,
        alt,
        meta,
    });
    let at = (1.5, -2.25);
    let kinds = [
        SurfacePointerKind::Mouse,
        SurfacePointerKind::Pen,
        SurfacePointerKind::Eraser,
        SurfacePointerKind::Touch,
        SurfacePointerKind::Unknown,
    ];
    let pointer = |kind| SurfacePointer {
        id: u64::MAX - 3,
        kind,
        pressure: 0.75,
        primary: kind == SurfacePointerKind::Pen,
    };
    let mut all: Vec<_> = kinds
        .map(|kind| RawInput::PointerMoved {
            at,
            pointer: pointer(kind),
        })
        .into();
    all.push(RawInput::Motion {
        delta: (0.1, -7.0e9),
    });
    let buttons = [
        RawButton::Left,
        RawButton::Right,
        RawButton::Middle,
        RawButton::Back,
        RawButton::Forward,
        RawButton::Other(700),
    ];
    for (i, button) in buttons.into_iter().enumerate() {
        all.push(RawInput::Button {
            button,
            pressed: i % 2 == 0,
            at,
            pointer: pointer(SurfacePointerKind::Mouse),
            modifiers: modifiers[i % 4],
        });
    }
    all.push(RawInput::Wheel {
        delta: (3.0, 4.0),
        at,
        modifiers: modifiers[1],
    });
    for phase in [
        RawTouchPhase::Started,
        RawTouchPhase::Moved,
        RawTouchPhase::Ended,
        RawTouchPhase::Cancelled,
    ] {
        all.push(RawInput::Touch {
            id: 1 << 40,
            phase,
            at,
            pressure: 0.5,
        });
    }
    for (text, pressed, repeat) in [(Some("é"), true, false), (None, false, true)] {
        all.push(RawInput::Key {
            code: "KeyE".into(),
            key: "é".into(),
            text: text.map(Into::into),
            repeat,
            pressed,
            modifiers: modifiers[3],
        });
    }
    all.extend([
        RawInput::KeyboardGained,
        RawInput::KeyboardLost,
        RawInput::LockGained,
        RawInput::LockLost,
        RawInput::Entered,
        RawInput::Left,
        RawInput::Resized {
            width: 70_000,
            height: 3,
            scale: 1.25,
        },
    ]);
    all
}

#[test]
fn every_word_survives_the_trip() {
    for input in inputs() {
        there_and_back(ToWorker::Step(Step::Input(input)));
    }
    for bytes in [vec![], vec![0, 9, 255]] {
        there_and_back(ToWorker::Start(bytes.clone()));
        there_and_back(ToWorker::Step(Step::Message(bytes.clone())));
        there_and_back(FromWorker::Reply(bytes));
    }
    for message in [
        ToWorker::Probe,
        ToWorker::Canvas(1, 70_000),
        ToWorker::NoCanvas,
        ToWorker::Frame,
        ToWorker::Size(70_000, 0),
    ] {
        there_and_back(message);
    }
    for said in [
        FromWorker::Error("é".into()),
        FromWorker::Failed(String::new()),
        FromWorker::NoGpu("none".into()),
        FromWorker::CanDraw,
        FromWorker::Lock(true),
        FromWorker::Lock(false),
    ] {
        there_and_back(said);
    }
}

/// Cut short or of no known kind: refused, not guessed.
#[test]
fn what_is_cut_short_is_refused() {
    assert_eq!(ToWorker::from_bytes(vec![]), None);
    assert_eq!(ToWorker::from_bytes(vec![99]), None);
    assert_eq!(FromWorker::from_bytes(vec![99]), None);
    for input in inputs() {
        let mut bytes = ToWorker::Step(Step::Input(input)).into_bytes();
        let kind = bytes.pop().unwrap();
        for len in 0..bytes.len() {
            let mut cut = bytes[..len].to_vec();
            cut.push(kind);
            assert_eq!(ToWorker::from_bytes(cut), None);
        }
    }
}
