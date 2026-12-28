//! What the event thread sends the interface thread: winit's events in the
//! order winit gave them, each with the window's facts as they were then.
//!
//! The lock is held only to move values in or out: no callback runs, and no
//! message is dropped, under it.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use winit::event::{DeviceEvent, DeviceId, PointerSource, WindowEvent};
use winit::window::WindowId;

use crate::shell::event_host::{LoopFacts, Redraws, WindowFacts, raw::RawTold};

/// From here on a run of moves of one pointer becomes its last one: an
/// interface that is stuck must not take memory without end.
const MANY: usize = 10_000;

/// How far back in a run of moves the one to merge with is looked for: a mouse
/// says each move twice (where it is, how far it went), and there may be a
/// few.
const RUN: usize = 8;

#[derive(Debug)]
pub(super) enum ToInterface {
    /// winit's `can_create_surfaces`.
    SurfacesReady(Box<LoopFacts>),
    /// The monitors or the desktop's theme changed.
    Outputs(Box<LoopFacts>),
    /// A window's event, with its facts where the event can change them.
    Window(WindowId, WindowEvent, Option<Box<WindowFacts>>),
    Device(Option<DeviceId>, DeviceEvent),
    /// What the event thread decided of the raw input that comes next.
    Raw(RawTold),
}

#[derive(Default)]
struct State {
    queue: VecDeque<ToInterface>,
    /// winit's `proxy_wake_up` is owed.
    woken: bool,
    /// The event loop has ended: nothing more comes.
    over: bool,
    /// A `SurfacesReady` has been taken.
    started: bool,
}

/// What one turn of the interface's loop has to do.
#[derive(Default)]
pub(super) struct Turn {
    pub(super) messages: VecDeque<ToInterface>,
    pub(super) woken: bool,
    pub(super) over: bool,
}

#[derive(Default)]
pub(super) struct Mail {
    state: Mutex<State>,
    came: Condvar,
}

impl std::fmt::Debug for Mail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mail").finish_non_exhaustive()
    }
}

impl Mail {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn send(&self, message: ToInterface) {
        self.send_past(message, MANY);
    }

    fn send_past(&self, message: ToInterface, many: usize) {
        let replaced = {
            let mut state = self.state();
            let full = state.queue.len() >= many;
            let merged = if full {
                merged_into_run(&mut state.queue, message)
            } else {
                Err(Box::new(message))
            };
            match merged {
                Ok(old) => Some(old),
                Err(message) => {
                    state.queue.push_back(*message);
                    None
                }
            }
        };
        self.came.notify_one();
        drop(replaced);
    }

    /// Any thread: the interface's loop owes a `proxy_wake_up`.
    pub(super) fn wake(&self) {
        self.state().woken = true;
        self.came.notify_one();
    }

    /// The event loop has ended: whoever waits stops.
    pub(super) fn end(&self) {
        self.state().over = true;
        self.came.notify_one();
    }

    /// Whoever waits looks at its [`Redraws`] again. Through the lock, so that
    /// one asked for between the look and the wait is not missed.
    pub(super) fn look_again(&self) {
        drop(self.state());
        self.came.notify_one();
    }

    /// Everything that came, waiting for it until `until` (`None`: as long
    /// as it takes), or until a redraw is asked for.
    pub(super) fn take(&self, until: Option<Instant>, redraws: Option<&Redraws>) -> Turn {
        let mut state = self.state();
        loop {
            // Only the loop's facts start the interface: a wake before them
            // is kept.
            let woken = state.woken && state.started;
            let redraw = redraws.is_some_and(Redraws::is_waiting);
            if !state.queue.is_empty() || woken || redraw || state.over {
                break;
            }
            state = match until {
                None => self
                    .came
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner),
                Some(until) => {
                    let left = until.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    self.came
                        .wait_timeout(state, left)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
            };
        }
        state.started |= state
            .queue
            .iter()
            .any(|m| matches!(m, ToInterface::SurfacesReady(_)));
        Turn {
            messages: std::mem::take(&mut state.queue),
            woken: state.started && std::mem::take(&mut state.woken),
            over: state.over,
        }
    }
}

/// `next` merged into the latest of its kind in the run of moves that ends
/// `queue`: it passes other moves only, never anything else.
fn merged_into_run(
    queue: &mut VecDeque<ToInterface>,
    mut next: ToInterface,
) -> Result<ToInterface, Box<ToInterface>> {
    let run = queue.iter_mut().rev().take(RUN);
    for last in run.take_while(|m| is_move(m)) {
        match merged(last, next) {
            Ok(old) => return Ok(old),
            Err(back) => next = *back,
        }
    }
    Err(Box::new(next))
}

fn is_move(message: &ToInterface) -> bool {
    matches!(
        message,
        ToInterface::Window(
            _,
            WindowEvent::PointerMoved {
                source: PointerSource::Mouse,
                ..
            },
            _
        ) | ToInterface::Device(_, DeviceEvent::PointerMotion { .. })
    )
}

/// `next` merged into `last`, answering what it replaced; `next` back when the
/// two are not one pointer's run of moves.
fn merged(last: &mut ToInterface, next: ToInterface) -> Result<ToInterface, Box<ToInterface>> {
    match (&mut *last, next) {
        (
            ToInterface::Window(
                id,
                WindowEvent::PointerMoved {
                    device_id,
                    source: PointerSource::Mouse,
                    ..
                },
                _,
            ),
            next @ ToInterface::Window(
                next_id,
                WindowEvent::PointerMoved {
                    device_id: next_device,
                    source: PointerSource::Mouse,
                    ..
                },
                _,
            ),
        ) if *id == next_id && *device_id == next_device => Ok(std::mem::replace(last, next)),
        (
            ToInterface::Device(device, DeviceEvent::PointerMotion { delta }),
            ToInterface::Device(next_device, DeviceEvent::PointerMotion { delta: more }),
        ) if *device == next_device => {
            delta.0 += more.0;
            delta.1 += more.1;
            Ok(ToInterface::Device(
                next_device,
                DeviceEvent::PointerMotion { delta: more },
            ))
        }
        (_, next) => Err(Box::new(next)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(x: f64) -> ToInterface {
        ToInterface::Window(
            WindowId::from_raw(1),
            WindowEvent::PointerMoved {
                device_id: None,
                position: (x, 0.0).into(),
                primary: true,
                source: PointerSource::Mouse,
            },
            None,
        )
    }

    fn motion(dx: f64) -> ToInterface {
        ToInterface::Device(None, DeviceEvent::PointerMotion { delta: (dx, 1.0) })
    }

    fn told(turn: Turn) -> Vec<String> {
        turn.messages
            .into_iter()
            .map(|m| match m {
                ToInterface::Window(_, WindowEvent::PointerMoved { position, .. }, _) => {
                    format!("at {}", position.x)
                }
                ToInterface::Window(_, WindowEvent::Focused(on), _) => format!("focus {on}"),
                ToInterface::Device(_, DeviceEvent::PointerMotion { delta }) => {
                    format!("by {} {}", delta.0, delta.1)
                }
                other => format!("{other:?}"),
            })
            .collect()
    }

    /// Short of the limit every event is kept; past it only the last run of
    /// moves is merged, and nothing passes what came between.
    #[test]
    fn only_a_long_queue_merges_a_run_of_moves() {
        let mail = Mail::default();
        for x in 0..3 {
            mail.send_past(moved(x as f64), 3);
        }
        mail.send_past(moved(3.0), 3);
        mail.send_past(
            ToInterface::Window(WindowId::from_raw(1), WindowEvent::Focused(false), None),
            3,
        );
        mail.send_past(moved(4.0), 3);
        mail.send_past(moved(5.0), 3);
        mail.send_past(motion(2.0), 3);
        mail.send_past(motion(3.0), 3);
        assert_eq!(
            told(mail.take(None, None)),
            ["at 0", "at 1", "at 3", "focus false", "at 5", "by 5 2"]
        );
    }

    /// A wake waits for the start, is owed once however often it is asked,
    /// and the end of the loop is there for every later turn.
    #[test]
    fn a_wake_is_taken_once_and_the_end_stays() {
        let mail = Mail::default();
        mail.wake();
        assert!(!mail.take(Some(Instant::now()), None).woken);
        mail.state().started = true;
        mail.wake();
        assert!(mail.take(None, None).woken);
        assert!(!mail.take(Some(Instant::now()), None).woken);
        mail.end();
        assert!(mail.take(None, None).over);
        assert!(mail.take(None, None).over);
    }

    /// A wait with nothing queued ends when another thread sends.
    #[test]
    fn a_wait_ends_with_the_next_message() {
        let mail = std::sync::Arc::new(Mail::default());
        let sender = mail.clone();
        let sending = std::thread::spawn(move || sender.send(moved(7.0)));
        assert_eq!(told(mail.take(None, None)), ["at 7"]);
        sending.join().unwrap();
    }

    /// A mouse says each move twice, in turn. Both runs are merged, and a
    /// press between two moves still parts them.
    #[test]
    fn a_long_queue_merges_a_mouses_two_kinds_of_moves() {
        let mail = Mail::default();
        for x in 0..50 {
            mail.send_past(motion(1.0), 2);
            mail.send_past(moved(x as f64), 2);
        }
        mail.send_past(
            ToInterface::Window(WindowId::from_raw(1), WindowEvent::Focused(true), None),
            2,
        );
        mail.send_past(motion(1.0), 2);
        assert_eq!(
            told(mail.take(None, None)),
            ["by 50 50", "at 49", "focus true", "by 1 1"]
        );
    }

    /// #3893: a worker that asks for a redraw wakes an interface with nothing
    /// to do.
    #[test]
    fn a_redraw_asked_for_on_another_thread_ends_the_wait() {
        let mail = std::sync::Arc::new(Mail::default());
        let redraws = Redraws::default();
        let nudged = mail.clone();
        redraws.wake_with(move || nudged.look_again());
        let (turned, turns) = std::sync::mpsc::channel();
        let (interface, theirs) = (mail.clone(), redraws.clone());
        std::thread::spawn(move || {
            for _ in 0..2 {
                interface.take(None, Some(&theirs));
                let _ = turned.send(theirs.take());
            }
        });
        let window = WindowId::from_raw(1);
        for _ in 0..2 {
            let early = turns.recv_timeout(std::time::Duration::from_millis(100));
            assert!(early.is_err(), "it did not wait");
            redraws.ask(window);
            let taken = turns.recv_timeout(std::time::Duration::from_secs(60));
            assert_eq!(taken.expect("the interface wakes"), [window]);
        }
    }
}
