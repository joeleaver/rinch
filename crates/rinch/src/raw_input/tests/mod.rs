//! The router: tables of event sequences and the exact stream each surface
//! hears.
//!
//! The window is 300 wide. Surface 1 is `0..100` and surface 2 `100..200` on
//! x; the rest is the interface's, and so is `40..60` of surface 1 (a hole: a
//! button over it). A surface's own space starts at its left edge and at
//! y = 10, so a position that was not translated reads differently.

mod keyboard;
mod pointer;
mod slot;
mod slot_races;

use std::sync::{Arc, Mutex};

use super::route::{Facts, KeyInput, Member, Place, Router};
use super::state::{RawSlot, deliver};
use super::*;

struct Strip;

impl Place for Strip {
    fn surface_at(&self, (x, _): (f32, f32)) -> Option<usize> {
        match x {
            x if (40.0..60.0).contains(&x) => None,
            x if (0.0..100.0).contains(&x) => Some(1),
            x if (100.0..200.0).contains(&x) => Some(2),
            _ => None,
        }
    }

    fn local(&self, surface: usize, (x, y): (f32, f32)) -> Option<(f32, f32)> {
        Some((x - (surface as f32 - 1.0) * 100.0, y - 10.0))
    }
}

type Log = Arc<Mutex<Vec<String>>>;

/// One event in a word or two: `1:down Left 5,5`.
pub(crate) fn say(id: usize, input: &RawInput) -> String {
    let at = |p: &(f32, f32)| format!("{},{}", p.0, p.1);
    let what = match input {
        RawInput::PointerMoved { at: p, .. } => format!("move {}", at(p)),
        RawInput::Motion { delta } => format!("motion {},{}", delta.0, delta.1),
        RawInput::Button {
            button,
            pressed,
            at: p,
            ..
        } => format!(
            "{} {button:?} {}",
            if *pressed { "down" } else { "up" },
            at(p)
        ),
        RawInput::Wheel { delta, at: p, .. } => {
            format!("wheel {},{} at {}", delta.0, delta.1, at(p))
        }
        RawInput::Touch {
            id, phase, at: p, ..
        } => format!("touch {id} {phase:?} {}", at(p)),
        RawInput::Key {
            code,
            repeat,
            pressed,
            ..
        } => format!(
            "key{} {code}",
            match (pressed, repeat) {
                (true, false) => "down",
                (true, true) => "repeat",
                (false, _) => "up",
            }
        ),
        RawInput::Resized {
            width,
            height,
            scale,
        } => format!("resized {width}x{height}@{scale}"),
        other => format!("{other:?}"),
    };
    format!("{id}:{what}")
}

/// A window with surfaces 1 and 2, and what they heard.
struct Desk {
    router: Router,
    facts: Facts,
    log: Log,
    controls: Vec<RawInputControl>,
}

fn slot(id: usize, options: RawInputOptions, log: &Log) -> Arc<RawSlot> {
    let log = log.clone();
    let hear = move |input: &RawInput| log.lock().unwrap().push(say(id, input));
    Arc::new(RawSlot::new(id, options, Box::new(hear)))
}

fn desk_with(options: RawInputOptions) -> Desk {
    let log = Log::default();
    let slots = [slot(1, options, &log), slot(2, options, &log)];
    let mut desk = Desk {
        router: Router::default(),
        facts: Facts {
            members: slots
                .iter()
                .map(|slot| Member {
                    slot: slot.clone(),
                    size: (0, 0),
                    scale: 1.0,
                })
                .collect(),
            ..Facts::default()
        },
        log,
        controls: slots
            .into_iter()
            .map(|slot| RawInputControl { slot })
            .collect(),
    };
    desk.publish();
    desk
}

fn desk() -> Desk {
    desk_with(RawInputOptions::default())
}

fn mouse(down: bool) -> SurfacePointer {
    SurfacePointer::mouse(down)
}

impl Desk {
    fn run(&mut self) {
        deliver(self.router.take());
    }

    fn publish(&mut self) {
        self.router.publish(self.facts.clone(), &Strip);
        self.run();
    }

    fn heard(&mut self) -> Vec<String> {
        std::mem::take(&mut *self.log.lock().unwrap())
    }

    #[track_caller]
    fn expect(&mut self, want: &[&str]) {
        assert_eq!(self.heard(), want);
    }

    fn moved(&mut self, x: f32) {
        self.router.pointer_moved(mouse(false), (x, 15.0), &Strip);
        self.run();
    }

    fn button(&mut self, button: RawButton, pressed: bool, x: f32) {
        self.router
            .button(mouse(pressed), button, pressed, (x, 15.0), &Strip);
        self.run();
    }

    fn key(&mut self, code: &str, pressed: bool, repeat: Option<bool>) -> bool {
        let taken = self.router.key(
            KeyInput {
                code: code.into(),
                key: code.into(),
                text: None,
                pressed,
                repeat,
                modifiers: RawModifiers::default(),
            },
            &Strip,
        );
        self.run();
        taken
    }

    fn press_key(&mut self, code: &str) -> bool {
        self.key(code, true, Some(false))
    }

    fn release_key(&mut self, code: &str) -> bool {
        self.key(code, false, Some(false))
    }

    fn touch(&mut self, id: u64, phase: RawTouchPhase, x: f32) {
        self.router.touch(id, phase, (x, 15.0), 0.5, &Strip);
        self.run();
    }

    fn window_focus(&mut self, focused: bool) {
        self.router.window_focus(focused, &Strip);
        self.run();
    }

    /// The interface says surface `id` has the keyboard.
    fn keyboard(&mut self, id: Option<usize>) {
        self.facts.keyboard = id;
        self.publish();
    }

    fn lock(&mut self, lock: Option<Option<usize>>) {
        self.facts.lock = lock;
        self.publish();
    }
}
