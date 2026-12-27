//! Raw surface input where the interface has a thread of its own (#3893):
//! routed and delivered here, on the event thread, so a slow or stuck
//! interface never holds it up.
//!
//! The interface publishes what the router works from ([`Published`]) and is
//! told what was decided ([`RawTold`]) in its own mail, in order with the
//! events: before an event the [`RawMark`] that says what became of it, and
//! every change of the pointer lock, whose truth is here.
//!
//! **Facts older than an event.** A press moves the keyboard here at once,
//! while the interface, which has yet to see it, still publishes the old
//! place. So every press is counted (`decisions`), each mark carries the
//! count, and the interface's word on the keyboard is taken only when it has
//! handled the last one ([`Published::seen`]).

use std::collections::HashMap;
use std::sync::Arc;

use winit::dpi::PhysicalPosition;
use winit::event::{PointerKind, PointerSource, WindowEvent};
use winit::window::{Window, WindowId};

use super::dialogs::Dialogs;
use super::{EventHost, Role, ask_event_thread, on_event_thread, role};
use crate::app::raw_host::RawEvent;
use crate::raw_input::RawButton;
use crate::raw_input::feed::{WindowMap, feed};
use crate::raw_input::route::{Facts, Member, Router};
use crate::raw_input::state::{LockWish, RawSlot, deliver};
use crate::shell::pointer_lock::{grab, ungrab};
use crate::shell::rinch_runtime::raw_translate::{
    PointerFacts, raw_keys, raw_modifiers, raw_pointer_event,
};
use crate::window::{PointerLockError, PointerLockMode};

/// The surfaces whose events are raw, each with whether its keys are too.
pub(crate) type RawList = Arc<[(usize, bool)]>;

/// What became of a window's next events, sent before the first it is true
/// of.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct RawMark {
    /// The surfaces that were raw for the router. The interface goes by these
    /// and not by the handlers set now: one set or taken off while the event
    /// waited would have it heard twice, or by nobody.
    pub(crate) raw: RawList,
    /// Every press or touch so far, this one included.
    pub(crate) decisions: u64,
    /// The key is a surface's alone.
    pub(crate) taken: bool,
    /// The key is the Escape that ended the pointer lock.
    pub(crate) lock_escape: bool,
    /// The surface this press or wheel went to.
    pub(crate) to: Option<usize>,
}

/// What the interface is told in its mail.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum RawTold {
    Mark(WindowId, RawMark),
    /// The pointer lock changed here: change number `serial`.
    Lock {
        serial: u64,
        /// The surface that has it now, and how; `None`: it ended.
        now: Option<(usize, PointerLockMode)>,
    },
}

/// What the interface refuses for reasons of its own, and so the router too.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Refusals {
    /// A file dialog holds the window's input.
    pub(crate) dialog: bool,
    /// Inspect mode picks a node with the next primary press.
    pub(crate) inspecting: bool,
    /// The window's input region in whole logical pixels; `None`, all of it.
    pub(crate) region: Option<Vec<(i32, i32, i32, i32)>>,
}

impl Refusals {
    fn refuse(&self, event: &RawEvent, dialogs: Dialogs) -> bool {
        let dialog = self.dialog || dialogs.are_open();
        match event {
            RawEvent::Button {
                button,
                pressed: true,
                at,
                ..
            } => {
                dialog
                    || (self.inspecting && *button == RawButton::Left)
                    || self.region.as_deref().is_some_and(|rects| {
                        !crate::app::input_region::contains_pixels(rects, at.0, at.1)
                    })
            }
            RawEvent::Wheel { .. } => dialog,
            RawEvent::Key(key) => dialog && key.pressed,
            _ => false,
        }
    }
}

/// What the interface publishes of a window. The lock in `facts` is not read.
#[derive(Clone, Default)]
pub(crate) struct Published {
    pub(crate) facts: Facts,
    pub(crate) map: Arc<WindowMap>,
    pub(crate) scale: f64,
    pub(crate) refusals: Refusals,
    /// The last [`RawMark::decisions`] whose event the interface has handled.
    pub(crate) seen: u64,
}

impl Published {
    /// Whether publishing `self` after `last` would change nothing.
    pub(crate) fn same(&self, last: &Published) -> bool {
        let member = |a: &Member, b: &Member| {
            Arc::ptr_eq(&a.slot, &b.slot) && a.size == b.size && a.scale == b.scale
        };
        let (a, b) = (&self.facts, &last.facts);
        a.members.len() == b.members.len()
            && a.members.iter().zip(&b.members).all(|(a, b)| member(a, b))
            && a.keyboard == b.keyboard
            && a.keys_elsewhere == b.keys_elsewhere
            && Arc::ptr_eq(&self.map, &last.map)
            && self.scale == last.scale
            && self.refusals == last.refusals
            && self.seen == last.seen
    }
}

/// The answer to an event the interface made itself.
#[derive(Debug, Default)]
pub(crate) struct Injected {
    pub(crate) taken: bool,
    pub(crate) lock_escape: bool,
    pub(crate) raw: RawList,
    /// Lock changes on their way: to be taken in before the event is handled.
    pub(crate) told: Vec<RawTold>,
}

#[derive(Default)]
struct WindowRaw {
    router: Router,
    members: Vec<Member>,
    published: Published,
    /// What the event thread follows itself, from the window's first event.
    modifiers: rinch_platform::Modifiers,
    mouse: PhysicalPosition<f64>,
    down: Vec<(u64, RawButton)>,
    focused: Option<bool>,
    decisions: u64,
    mark: RawMark,
}

impl WindowRaw {
    fn scale(&self) -> f64 {
        match self.published.scale {
            0.0 => 1.0,
            scale => scale,
        }
    }

    /// The surfaces whose next event is raw. A handler taken off keeps it
    /// until nothing is held for it: its releases are not the ordinary
    /// handler's.
    fn raw_list(&self) -> RawList {
        let raw = |m: &&Member| !m.slot.is_removed() || self.router.holds(m.slot.surface);
        let is = |m: &Member| (m.slot.surface, m.slot.hears_keys());
        let now = self.members.iter().filter(raw).map(is);
        if now.clone().eq(self.mark.raw.iter().copied()) {
            return self.mark.raw.clone();
        }
        now.collect()
    }

    fn pointer_event(&self, event: &WindowEvent) -> Option<RawEvent> {
        let scale = self.scale();
        raw_pointer_event(
            event,
            &PointerFacts {
                scale,
                cursor: ((self.mouse.x / scale) as f32, (self.mouse.y / scale) as f32),
                is_down: &|id| self.down.iter().any(|(p, _)| *p == id),
            },
        )
    }

    /// Follow the window's state, whether or not a surface is raw.
    fn follow(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::ModifiersChanged(m) => self.modifiers = raw_modifiers(m),
            WindowEvent::Focused(focused) => {
                self.focused = Some(*focused);
                if !focused {
                    self.down.clear();
                }
            }
            WindowEvent::PointerMoved {
                position,
                source: PointerSource::Mouse,
                ..
            }
            | WindowEvent::PointerEntered {
                position,
                kind: PointerKind::Mouse,
                ..
            } => self.mouse = *position,
            _ => {}
        }
    }

    fn follow_buttons(&mut self, event: &RawEvent) {
        match event {
            RawEvent::Button {
                pointer,
                button,
                pressed,
                ..
            } => {
                let this = (pointer.id, *button);
                self.down.retain(|d| *d != this);
                if *pressed {
                    self.down.push(this);
                    self.decisions += 1;
                }
            }
            RawEvent::Cancelled(Some(pointer)) => self.down.retain(|(id, _)| *id != pointer.id),
            _ => {}
        }
    }

    /// Hand the router `event`, if anything here is raw or it is something
    /// that must be known when it is. Answers whether it was a key that is a
    /// surface's alone.
    fn route(&mut self, event: RawEvent) -> bool {
        let follows = matches!(event, RawEvent::Modifiers(_) | RawEvent::WindowFocus(_));
        if self.members.is_empty() && !follows {
            return false;
        }
        let taken = feed(&mut self.router, event, &self.published.map);
        deliver(self.router.take());
        taken
    }

    fn set_lock(&mut self, lock: Option<Option<usize>>) {
        self.router.set_lock(lock, &*self.published.map);
        deliver(self.router.take());
    }

    fn publish(&mut self, mut new: Published) {
        // The interface has yet to handle a press that moved the keyboard.
        if new.seen != self.decisions {
            new.facts.keyboard = self.router.keyboard();
        }
        new.facts.lock = self.router.lock();
        self.members = new.facts.members.clone();
        let facts = std::mem::take(&mut new.facts);
        self.published = new;
        self.router.publish(facts, &*self.published.map);
        deliver(self.router.take());
        if self.members.is_empty() {
            self.router.forget_held();
        }
    }
}

struct Lock {
    window: WindowId,
    surface: Option<usize>,
    serial: u64,
}

/// The raw input of every window, and the pointer lock.
#[derive(Default)]
pub(super) struct EventRaw {
    windows: HashMap<WindowId, WindowRaw>,
    lock: Option<Lock>,
    /// Counts the lock's changes, so that neither side acts on an old one.
    serial: u64,
    told: Vec<RawTold>,
    /// The dialogs that block the interface, which may publish nothing then.
    pub(super) dialogs: Dialogs,
}

type Windows = HashMap<WindowId, Box<dyn Window>>;

impl EventRaw {
    fn window(&mut self, id: WindowId) -> &mut WindowRaw {
        self.windows.entry(id).or_default()
    }

    fn window_event(&mut self, id: WindowId, event: &WindowEvent, windows: &Windows) {
        let dialogs = self.dialogs;
        let w = self.window(id);
        w.follow(event);
        let mut mark = RawMark {
            raw: w.raw_list(),
            ..RawMark::default()
        };
        match event {
            WindowEvent::ModifiersChanged(_) => {
                let mods = w.modifiers;
                w.route(RawEvent::Modifiers(mods.into()));
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let Some((key, release)) = raw_keys(event, w.modifiers) {
                    let key = RawEvent::Key(key);
                    if !w.published.refusals.refuse(&key, dialogs) {
                        (mark.taken, mark.lock_escape) = self.key(id, key, windows);
                    }
                    if let Some(release) = release {
                        self.window(id).route(RawEvent::Key(release));
                    }
                }
            }
            _ => {
                if let Some(raw) = w.pointer_event(event) {
                    w.follow_buttons(&raw);
                    if !w.published.refusals.refuse(&raw, dialogs) {
                        w.route(raw);
                        // Not one whose handler was taken off: its events
                        // are the interface's again.
                        mark.to = w
                            .router
                            .take_landed()
                            .filter(|to| mark.raw.iter().any(|(id, _)| id == to));
                    }
                }
                if matches!(event, WindowEvent::Focused(false)) {
                    self.blurred(id, windows);
                }
            }
        }
        let w = self.window(id);
        mark.decisions = w.decisions;
        if mark != w.mark {
            w.mark = mark.clone();
            self.told.push(RawTold::Mark(id, mark));
        }
    }

    /// A key of window `id`: whether it is a surface's alone, and whether it
    /// ended the pointer lock, as an Escape does.
    fn key(&mut self, id: WindowId, event: RawEvent, windows: &Windows) -> (bool, bool) {
        let escape = matches!(&event, RawEvent::Key(k)
            if k.pressed && (k.key == "Escape" || k.code == "Escape"));
        let taken = self.window(id).route(event);
        let ends = escape && self.lock.as_ref().is_some_and(|l| l.window == id);
        if ends {
            self.release(windows);
        }
        (taken, ends)
    }

    fn blurred(&mut self, id: WindowId, windows: &Windows) {
        if self.lock.as_ref().is_some_and(|l| l.window == id) {
            self.release(windows);
        }
    }

    /// End the lock and tell the interface.
    fn release(&mut self, windows: &Windows) {
        let Some(lock) = self.lock.take() else { return };
        if let Some(window) = windows.get(&lock.window) {
            ungrab(&**window);
        }
        self.serial += 1;
        self.told.push(RawTold::Lock {
            serial: self.serial,
            now: None,
        });
        self.window(lock.window).set_lock(None);
    }

    /// Lock window `id`'s pointer for `surface`: the mode and the change's
    /// number.
    fn lock(
        &mut self,
        id: WindowId,
        surface: Option<usize>,
        windows: &Windows,
    ) -> Result<(PointerLockMode, u64), PointerLockError> {
        if self.lock.as_ref().is_some_and(|l| l.window != id) {
            self.release(windows);
        }
        let window = windows.get(&id).ok_or(PointerLockError::Unsupported)?;
        let mode = grab(&**window)?;
        self.serial += 1;
        self.lock = Some(Lock {
            window: id,
            surface,
            serial: self.serial,
        });
        self.window(id).set_lock(Some(surface));
        Ok((mode, self.serial))
    }

    /// Act on what the controls asked for since the last time.
    fn act_on_wishes(&mut self, windows: &Windows) {
        // A lock's delivery can run a handler that asks again: bounded, as
        // each round needs a new wish, and the next event takes up the rest.
        let wishes: Vec<(WindowId, usize, LockWish)> = self
            .windows
            .iter()
            .flat_map(|(id, w)| w.members.iter().map(move |m| (*id, &m.slot)))
            .filter(|(_, slot)| !slot.is_removed())
            .filter_map(|(id, slot)| Some((id, slot.surface, slot.take_wish()?)))
            .collect();
        for (id, surface, wish) in wishes {
            let holds = self
                .lock
                .as_ref()
                .is_some_and(|l| l.surface == Some(surface));
            match wish {
                LockWish::Request if !holds => match self.lock(id, Some(surface), windows) {
                    Ok((mode, serial)) => self.told.push(RawTold::Lock {
                        serial,
                        now: Some((surface, mode)),
                    }),
                    Err(why) => tracing::warn!(surface, "raw input: no pointer lock: {why}"),
                },
                LockWish::Release if holds => self.release(windows),
                _ => {}
            }
        }
    }

    fn inject(&mut self, id: WindowId, event: RawEvent, windows: &Windows) -> Injected {
        let w = self.window(id);
        let raw = w.raw_list();
        // The end of a press the interface believes was missed, judged before
        // it saw the newest one, which is still down.
        let ends_press = matches!(
            event,
            RawEvent::Cancelled(_) | RawEvent::Button { pressed: false, .. }
        );
        if ends_press && w.published.seen != w.decisions {
            return Injected {
                raw,
                told: std::mem::take(&mut self.told),
                ..Injected::default()
            };
        }
        if ends_press {
            w.follow_buttons(&event);
        }
        let (taken, lock_escape) = match event {
            RawEvent::Key(_) => self.key(id, event, windows),
            event => {
                let blur = matches!(event, RawEvent::WindowFocus(false));
                self.window(id).route(event);
                if blur {
                    self.blurred(id, windows);
                }
                // Decided by the map the interface has just published.
                self.window(id).router.take_landed();
                (false, false)
            }
        };
        Injected {
            taken,
            lock_escape,
            raw,
            told: std::mem::take(&mut self.told),
        }
    }

    /// The window goes: its surfaces are told what they lose.
    pub(super) fn window_gone(&mut self, id: WindowId, windows: &Windows) {
        self.blurred(id, windows);
        if let Some(mut w) = self.windows.remove(&id) {
            w.publish(Published::default());
        }
    }
}

impl EventHost {
    /// The dialogs that block the interface now.
    pub(crate) fn dialogs(&self) -> Dialogs {
        self.raw.dialogs
    }

    /// Window `id` has `event`, which the interface has not been sent yet:
    /// the raw surfaces hear it. Answers what to send before it.
    pub(crate) fn raw_window_event(&mut self, id: WindowId, event: &WindowEvent) -> Vec<RawTold> {
        if !matches!(event, WindowEvent::RedrawRequested | WindowEvent::Destroyed) {
            self.raw.window_event(id, event, &self.windows);
        }
        std::mem::take(&mut self.raw.told)
    }

    /// The device's own motion: the surface's that holds the pointer lock.
    pub(crate) fn raw_motion(&mut self, dx: f64, dy: f64) {
        if let Some(id) = self.raw.lock.as_ref().map(|l| l.window) {
            self.raw.window(id).route(RawEvent::Motion(dx, dy));
        }
    }

    /// What the handlers asked for is done, once the event they asked in has
    /// been sent on: a lock must not hold the pointer before the press has
    /// given its surface the interface's focus. Answers what to send now.
    pub(crate) fn raw_settle(&mut self) -> Vec<RawTold> {
        self.raw.act_on_wishes(&self.windows);
        std::mem::take(&mut self.raw.told)
    }
}

/// Interface side: publish window `id`'s facts.
pub(crate) fn publish(id: WindowId, new: Published) {
    for member in &new.facts.members {
        wake_event_thread_for(&member.slot);
    }
    on_event_thread(move |side| {
        let EventHost { raw, windows, .. } = &mut *side.host;
        let w = raw.window(id);
        if w.focused.is_none() {
            let focused = windows.get(&id).is_none_or(|w| w.has_focus());
            w.focused = Some(focused);
            w.route(RawEvent::WindowFocus(focused));
        }
        w.publish(new);
        raw.act_on_wishes(windows);
    });
}

/// From now on the slot's wishes are acted on by the event thread, whether or
/// not the interface runs.
fn wake_event_thread_for(slot: &RawSlot) {
    if let Role::Interface(queue) = role() {
        slot.route_elsewhere(move || {
            queue.post_from_anywhere(|side| {
                let EventHost { raw, windows, .. } = &mut *side.host;
                raw.act_on_wishes(windows);
            });
        });
    }
}

/// Interface side: route an event no window had (a debug client's, a release
/// the system never sent). `None` once the event loop is over.
pub(crate) fn inject(id: WindowId, event: RawEvent) -> Option<Injected> {
    ask_event_thread(move |side| side.host.raw.inject(id, event, &side.host.windows)).ok()
}

/// Interface side: a press that goes on past an overlay that closed on it. A
/// surface hears it only while the button is still down here: after its
/// release it would never come up.
pub(crate) fn repeat_press(id: WindowId, event: RawEvent) {
    on_event_thread(move |side| {
        let w = side.host.raw.window(id);
        if let RawEvent::Button {
            pointer, button, ..
        } = &event
            && w.down.contains(&(pointer.id, *button))
            && !w.router.owns_press(pointer.id)
        {
            w.route(event);
        }
    });
}

/// Interface side: motion a host handed to the interface itself.
pub(crate) fn motion(dx: f64, dy: f64) {
    on_event_thread(move |side| side.host.raw_motion(dx, dy));
}

/// Interface side: lock window `id`'s pointer for `surface`. The answer has
/// the change's number.
pub(crate) fn lock(
    id: WindowId,
    surface: Option<usize>,
) -> Result<(PointerLockMode, u64), PointerLockError> {
    ask_event_thread(move |side| side.host.raw.lock(id, surface, &side.host.windows))
        .unwrap_or(Err(PointerLockError::Unsupported))
}

/// Interface side: end lock `serial`, and no newer one.
pub(crate) fn unlock(serial: u64) {
    on_event_thread(move |side| {
        let EventHost { raw, windows, .. } = &mut *side.host;
        if raw.lock.as_ref().is_some_and(|l| l.serial == serial) {
            raw.release(windows);
        }
    });
}

/// The window behind `window`, where the event thread routes its raw input:
/// `None` for a window of the calling thread's own.
pub(crate) fn routed_window(window: &dyn Window) -> Option<WindowId> {
    window
        .cast_ref::<super::HostWindow>()
        .map(|stand_in| stand_in.id())
}

#[cfg(test)]
impl super::EventSide<'_> {
    /// [`EventHost::raw_window_event`], as the relay calls it.
    pub(crate) fn raw_window_event(&mut self, id: WindowId, event: &WindowEvent) -> Vec<RawTold> {
        self.host.raw_window_event(id, event)
    }

    /// [`EventHost::raw_motion`], as the relay calls it.
    pub(crate) fn raw_motion(&mut self, dx: f64, dy: f64) {
        self.host.raw_motion(dx, dy);
    }

    /// The window's stand-in was dropped.
    pub(crate) fn raw_window_gone(&mut self, id: WindowId) {
        let EventHost { raw, windows, .. } = &mut *self.host;
        raw.window_gone(id, windows);
    }

    /// [`EventHost::raw_settle`], as the relay calls it.
    pub(crate) fn raw_settle(&mut self) -> Vec<RawTold> {
        self.host.raw_settle()
    }
}
