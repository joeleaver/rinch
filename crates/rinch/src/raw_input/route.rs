//! The router: which surface each raw event is for, and what it is told
//! between them.
//!
//! It holds only plain data. What the interface knows and this needs is
//! handed in: [`Facts`] (the surfaces, the keyboard, the lock) and a
//! [`Place`] (what is where). It gives back an ordered list of deliveries,
//! run by the caller once nothing is borrowed. So with an interface
//! thread it runs on the event thread as it is (`shell/event_host/raw.rs`),
//! where the same facts arrive by message.
//!
//! The router keeps two things apart: what is so (`keyboard`, `lock`, the
//! pointer) and what each surface has been *told* ([`Surface`]).
//! [`Router::settle`] sends the difference, losses before gains, so every
//! route to a change (a press, a blur, an unmount, a new handler) tells it the
//! same way and in the same order.

mod keys;

use std::sync::Arc;

use super::state::{Delivery, RawSlot};
use super::{RawButton, RawInput, RawKeys, RawModifiers, RawTouchPhase};
use crate::render_surface::SurfacePointer;

use keys::HeldKey;
#[cfg(any(raw_host, test))]
pub(crate) use keys::KeyInput;

/// Which surface with a raw handler is where, in the window's logical pixels.
pub(crate) trait Place {
    /// The surface a press at `at` would reach, `None` for anything else.
    fn surface_at(&self, at: (f32, f32)) -> Option<usize>;
    /// `at` in `surface`'s own space, `None` when it has no box.
    fn local(&self, surface: usize, at: (f32, f32)) -> Option<(f32, f32)>;
}

/// A surface with a raw handler, shown in this window.
#[derive(Clone)]
pub(crate) struct Member {
    pub(crate) slot: Arc<RawSlot>,
    /// Physical pixels; zero until it is laid out.
    pub(crate) size: (u32, u32),
    pub(crate) scale: f64,
}

/// What the interface publishes for the router.
#[derive(Clone, Default)]
pub(crate) struct Facts {
    pub(crate) members: Vec<Member>,
    /// The surface the focus arbiter gives the keyboard.
    pub(crate) keyboard: Option<usize>,
    /// The window's pointer lock: `None` without one, else the surface that
    /// holds it, if a surface does.
    pub(crate) lock: Option<Option<usize>>,
    /// The window's keys go to another window (an open menu).
    pub(crate) keys_elsewhere: bool,
}

/// What one surface has been told.
struct Surface {
    member: Member,
    keyboard: bool,
    lock: bool,
    inside: bool,
    size: Option<((u32, u32), f64)>,
    /// Where the pointer last was in its space, for when it has no box.
    pointer_at: (f32, f32),
}

impl Surface {
    fn id(&self) -> usize {
        self.member.slot.surface
    }

    fn live(&self) -> bool {
        !self.member.slot.is_removed()
    }
}

/// A pointer with a button down, and whose it is until the last comes up.
struct Press {
    pointer: SurfacePointer,
    /// `None`: something that is not a raw surface.
    owner: Option<usize>,
    buttons: Vec<RawButton>,
}

struct Touch {
    id: u64,
    owner: Option<usize>,
    at: (f32, f32),
    /// `at` in its surface's space, for when that has no box.
    local: (f32, f32),
}

#[derive(Default)]
pub(crate) struct Router {
    surfaces: Vec<Surface>,
    keyboard: Option<usize>,
    lock: Option<Option<usize>>,
    keys_elsewhere: bool,
    /// Whether the window has lost the focus.
    blurred: bool,
    /// The mouse or pen, where it is in the window; `None` out of it.
    pointer: Option<(SurfacePointer, (f32, f32))>,
    /// Where it really went during a lock.
    under_lock: Option<Option<(SurfacePointer, (f32, f32))>>,
    presses: Vec<Press>,
    touches: Vec<Touch>,
    keys: Vec<HeldKey>,
    modifiers: RawModifiers,
    out: Vec<Delivery>,
    /// The surface the last press or wheel went to by the map: not one that
    /// followed a lock or a press before it.
    landed: Option<usize>,
}

impl Router {
    /// The surface the event just routed, a press or a wheel, was over.
    #[cfg(feature = "windowing")]
    pub(crate) fn take_landed(&mut self) -> Option<usize> {
        self.landed.take()
    }

    /// The surface that has the keyboard, as far as this router knows.
    #[cfg(feature = "windowing")]
    pub(crate) fn keyboard(&self) -> Option<usize> {
        self.keyboard
    }

    /// The window's pointer lock.
    #[cfg(feature = "windowing")]
    pub(crate) fn lock(&self) -> Option<Option<usize>> {
        self.lock
    }

    /// The window's pointer lock began, moved or ended.
    #[cfg(feature = "windowing")]
    pub(crate) fn set_lock(&mut self, lock: Option<Option<usize>>, place: &dyn Place) {
        self.lock = lock.filter(|_| !self.blurred);
        self.settle(place);
    }

    /// The deliveries since the last call, in order.
    pub(crate) fn take(&mut self) -> Vec<Delivery> {
        std::mem::take(&mut self.out)
    }

    /// Whether anything is held for surface `id`, so that what comes next
    /// (a release) is still the raw stream's.
    pub(crate) fn holds(&self, id: usize) -> bool {
        self.presses.iter().any(|p| p.owner == Some(id))
            || self.touches.iter().any(|t| t.owner == Some(id))
            || self.keys.iter().any(|k| k.owed_to(id))
    }

    /// Whether a surface has a press or touch of pointer `id`.
    #[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
    pub(crate) fn owns_press(&self, id: u64) -> bool {
        self.presses
            .iter()
            .any(|p| p.pointer.id == id && p.owner.is_some())
            || self.touches.iter().any(|t| t.id == id && t.owner.is_some())
    }

    /// The host has no raw surface left and stops routing: nothing it held is
    /// known from here on.
    #[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
    pub(crate) fn forget_held(&mut self) {
        self.pointer = None;
        self.under_lock = None;
        self.presses.clear();
        self.touches.clear();
        self.keys.clear();
    }

    /// Whether `button` of pointer `id` is down.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) fn is_down(&self, id: u64, button: RawButton) -> bool {
        self.presses
            .iter()
            .any(|p| p.pointer.id == id && p.buttons.contains(&button))
    }

    /// Take the interface's facts, and tell each surface what changed.
    pub(crate) fn publish(&mut self, facts: Facts, place: &dyn Place) {
        let Facts {
            members,
            keyboard,
            lock,
            keys_elsewhere,
        } = facts;
        let gone = |s: &Surface| !members.iter().any(|m| Arc::ptr_eq(&m.slot, &s.member.slot));
        // A surface that is gone (unmounted) or has another handler: what it
        // had ends first, its presses and keys with it.
        let mut i = 0;
        while i < self.surfaces.len() {
            if !gone(&self.surfaces[i]) {
                i += 1;
                continue;
            }
            let id = self.surfaces[i].id();
            self.release_pointers(Some(id), place);
            self.lose_lock(i, place);
            self.lose_keyboard(i);
            if self.surfaces[i].inside {
                self.tell(id, RawInput::Left);
            }
            self.surfaces.remove(i);
        }
        for member in members {
            let id = member.slot.surface;
            match self.surfaces.iter_mut().find(|s| s.id() == id) {
                Some(s) => s.member = member,
                None => self.surfaces.push(Surface {
                    member,
                    keyboard: false,
                    lock: false,
                    inside: false,
                    size: None,
                    pointer_at: (0.0, 0.0),
                }),
            }
        }
        self.keyboard = keyboard;
        // The interface may hear of a blur after the fact: no lock outlives it.
        self.lock = lock.filter(|_| !self.blurred);
        self.keys_elsewhere = keys_elsewhere;
        self.settle(place);
    }

    /// Send every surface the difference between what is so and what it was
    /// told: losses, then gains.
    fn settle(&mut self, place: &dyn Place) {
        if self.lock.is_none()
            && let Some(real) = self.under_lock.take()
        {
            self.pointer = real;
        }
        let lock = self.lock.flatten();
        let keyboard = self
            .keyboard
            .filter(|_| !self.blurred && !self.keys_elsewhere)
            .filter(|&id| self.surface(id).is_some_and(|s| s.member.slot.hears_keys()));
        let hover = self.hover(place);
        for i in 0..self.surfaces.len() {
            let id = self.surfaces[i].id();
            if lock != Some(id) {
                self.lose_lock(i, place);
            }
            if keyboard != Some(id) {
                self.lose_keyboard(i);
            }
        }
        for i in 0..self.surfaces.len() {
            let s = &mut self.surfaces[i];
            if s.inside && hover != Some(s.id()) {
                s.inside = false;
                let id = s.id();
                self.tell(id, RawInput::Left);
            }
        }
        for i in 0..self.surfaces.len() {
            let s = &mut self.surfaces[i];
            let id = s.id();
            let mut say = Vec::new();
            let size = (s.member.size, s.member.scale);
            if s.member.size.0 > 0 && s.member.size.1 > 0 && s.size != Some(size) {
                s.size = Some(size);
                say.push(RawInput::Resized {
                    width: size.0.0,
                    height: size.0.1,
                    scale: size.1,
                });
            }
            if hover == Some(id) && !s.inside {
                s.inside = true;
                say.push(RawInput::Entered);
            }
            if keyboard == Some(id) && !s.keyboard {
                s.keyboard = true;
                say.push(RawInput::KeyboardGained);
            }
            if lock == Some(id) && !s.lock {
                s.lock = true;
                say.push(RawInput::LockGained);
            }
            for input in say {
                self.tell(id, input);
            }
        }
    }

    /// The surface the mouse or pen is in: the one that holds its press, else
    /// the one under it. A lock holds it where it was.
    fn hover(&self, place: &dyn Place) -> Option<usize> {
        if self.lock.is_some() {
            return self.surfaces.iter().find(|s| s.inside).map(Surface::id);
        }
        let press = self.pointer_press();
        if let Some(press) = press {
            return press.owner;
        }
        let (_, at) = self.pointer?;
        place.surface_at(at)
    }

    /// The press of the pointer hover follows. It outlives the pointer's
    /// leaving the window.
    fn pointer_press(&self) -> Option<&Press> {
        match self.pointer {
            Some((pointer, _)) => self.presses.iter().find(|p| p.pointer.id == pointer.id),
            None => self.presses.first(),
        }
    }

    fn surface(&self, id: usize) -> Option<&Surface> {
        self.surfaces.iter().find(|s| s.id() == id)
    }

    fn tell(&mut self, id: usize, input: RawInput) {
        if let Some(s) = self.surface(id)
            && s.live()
        {
            let slot = s.member.slot.clone();
            self.out.push((slot, input));
        }
    }

    fn lose_lock(&mut self, i: usize, place: &dyn Place) {
        if !std::mem::take(&mut self.surfaces[i].lock) {
            return;
        }
        let id = self.surfaces[i].id();
        self.release_buttons(Some(id), place);
        self.tell(id, RawInput::LockLost);
    }

    /// Send the release of every button held for `owner` (`None`: for anyone)
    /// and forget the presses. The real releases then find nothing.
    fn release_buttons(&mut self, owner: Option<usize>, place: &dyn Place) {
        self.release_buttons_where(|p| owner.is_none() || p.owner == owner, place);
    }

    fn release_buttons_where(&mut self, which: impl Fn(&Press) -> bool, place: &dyn Place) {
        let (gone, kept) = std::mem::take(&mut self.presses)
            .into_iter()
            .partition(which);
        self.presses = kept;
        for press in gone {
            for button in press.buttons {
                self.button_up(press.owner, button, press.pointer, place);
            }
        }
    }

    /// [`Self::release_buttons`], and the touches, cancelled.
    fn release_pointers(&mut self, owner: Option<usize>, place: &dyn Place) {
        self.release_buttons(owner, place);
        let (gone, kept) = std::mem::take(&mut self.touches)
            .into_iter()
            .partition(|t| owner.is_none() || t.owner == owner);
        self.touches = kept;
        for mut touch in gone {
            self.tell_touch(&mut touch, RawTouchPhase::Cancelled, 0.0, place);
        }
    }

    fn button_up(
        &mut self,
        owner: Option<usize>,
        button: RawButton,
        pointer: SurfacePointer,
        place: &dyn Place,
    ) {
        let Some(id) = owner else { return };
        let at = self.pointer_in(id, place);
        let modifiers = self.modifiers;
        self.tell(
            id,
            RawInput::Button {
                button,
                pressed: false,
                at,
                pointer: SurfacePointer {
                    pressure: 0.0,
                    ..pointer
                },
                modifiers,
            },
        );
    }

    /// Where the pointer is in surface `id`'s space; where it last was, for
    /// one that is gone from the page.
    fn pointer_in(&mut self, id: usize, place: &dyn Place) -> (f32, f32) {
        let now = self.pointer.and_then(|(_, at)| place.local(id, at));
        let Some(s) = self.surfaces.iter_mut().find(|s| s.id() == id) else {
            return now.unwrap_or_default();
        };
        s.pointer_at = now.unwrap_or(s.pointer_at);
        s.pointer_at
    }

    fn tell_touch(
        &mut self,
        touch: &mut Touch,
        phase: RawTouchPhase,
        pressure: f32,
        place: &dyn Place,
    ) {
        let Some(id) = touch.owner else { return };
        touch.local = place.local(id, touch.at).unwrap_or(touch.local);
        let at = touch.local;
        self.tell(
            id,
            RawInput::Touch {
                id: touch.id,
                phase,
                at,
                pressure,
            },
        );
    }

    /// The mouse or a pen is at `at`. The caller sends every move.
    pub(crate) fn pointer_moved(
        &mut self,
        pointer: SurfacePointer,
        at: (f32, f32),
        place: &dyn Place,
    ) {
        // Where a lock's pointer goes is nobody's until the lock ends.
        if self.lock.is_some() {
            self.under_lock = Some(Some((pointer, at)));
            return;
        }
        self.pointer = Some((pointer, at));
        self.settle(place);
        if let Some(id) = self.hover(place) {
            let at = self.pointer_in(id, place);
            self.tell(id, RawInput::PointerMoved { at, pointer });
        }
    }

    /// The mouse left the window.
    pub(crate) fn pointer_left(&mut self, place: &dyn Place) {
        if self.lock.is_some() {
            self.under_lock = Some(None);
            return;
        }
        // A held press keeps it: its releases are at the last place it was.
        if self.pointer_press().is_some() {
            return;
        }
        self.pointer = None;
        self.settle(place);
    }

    /// The device moved by `delta` under a lock.
    pub(crate) fn motion(&mut self, delta: (f64, f64)) {
        let (dx, dy) = delta;
        if !(dx.is_finite() && dy.is_finite()) || delta == (0.0, 0.0) {
            return;
        }
        if let Some(Some(id)) = self.lock {
            self.tell(id, RawInput::Motion { delta });
        }
    }

    /// A press at `target` moves the keyboard, as the interface's own press
    /// does a moment later: to a surface that asked for it, off any other.
    fn press_takes_keyboard(&mut self, target: Option<usize>, place: &dyn Place) {
        let taker = target
            .and_then(|id| self.surface(id))
            .is_some_and(|s| s.member.slot.options.focus_on_press);
        if taker {
            self.keyboard = target;
        } else if self.keyboard != target {
            self.keyboard = None;
        }
        self.settle(place);
    }

    /// `button` of `pointer` went down (`pressed`) or up at `at`.
    pub(crate) fn button(
        &mut self,
        pointer: SurfacePointer,
        button: RawButton,
        pressed: bool,
        at: (f32, f32),
        place: &dyn Place,
    ) {
        if self.lock.is_none() {
            self.pointer = Some((pointer, at));
        }
        let index = self.presses.iter().position(|p| p.pointer.id == pointer.id);
        if !pressed {
            let Some(i) = index else {
                return self.settle(place);
            };
            let press = &mut self.presses[i];
            let Some(b) = press.buttons.iter().position(|b| *b == button) else {
                return self.settle(place);
            };
            press.buttons.remove(b);
            let owner = press.owner;
            self.button_up(owner, button, pointer, place);
            if self.presses[i].buttons.is_empty() {
                self.presses.remove(i);
            }
            return self.settle(place);
        }
        // A button pressed while down: its release was missed.
        if let Some(i) = index
            && self.presses[i].buttons.contains(&button)
        {
            let owner = self.presses[i].owner;
            self.presses[i].buttons.retain(|b| *b != button);
            let last = self.presses[i].pointer;
            self.button_up(owner, button, last, place);
            if self.presses[i].buttons.is_empty() {
                self.presses.remove(i);
            }
        }
        let chord = self.presses.iter().position(|p| p.pointer.id == pointer.id);
        let owner = match (chord, self.lock) {
            (Some(i), _) => self.presses[i].owner,
            (None, Some(holder)) => holder,
            (None, None) => {
                let target = place.surface_at(at);
                self.landed = target;
                // The interface hears no other button, so none moves its
                // focus either.
                if matches!(
                    button,
                    RawButton::Left | RawButton::Right | RawButton::Middle
                ) {
                    self.press_takes_keyboard(target, place);
                } else {
                    self.settle(place);
                }
                target
            }
        }
        .filter(|&id| self.surface(id).is_some());
        match chord {
            Some(i) => {
                self.presses[i].pointer = pointer;
                self.presses[i].buttons.push(button);
            }
            None => self.presses.push(Press {
                pointer,
                owner,
                buttons: vec![button],
            }),
        }
        if let Some(id) = owner {
            let at = self.pointer_in(id, place);
            let modifiers = self.modifiers;
            self.tell(
                id,
                RawInput::Button {
                    button,
                    pressed: true,
                    at,
                    pointer,
                    modifiers,
                },
            );
        }
    }

    /// The wheel turned at `at`: the lock's holder has it, else the surface
    /// under it, press or no press, as the interface decides it.
    pub(crate) fn wheel(&mut self, delta: (f32, f32), at: (f32, f32), place: &dyn Place) {
        let target = match self.lock {
            Some(holder) => holder,
            None => {
                self.landed = place.surface_at(at);
                self.landed
            }
        };
        if let Some(id) = target {
            let at = if self.lock.is_some() {
                self.pointer_in(id, place)
            } else {
                place.local(id, at).unwrap_or(at)
            };
            let modifiers = self.modifiers;
            self.tell(
                id,
                RawInput::Wheel {
                    delta,
                    at,
                    modifiers,
                },
            );
        }
    }

    /// Finger `id` came down, moved or went.
    pub(crate) fn touch(
        &mut self,
        id: u64,
        phase: RawTouchPhase,
        at: (f32, f32),
        pressure: f32,
        place: &dyn Place,
    ) {
        let index = self.touches.iter().position(|t| t.id == id);
        if phase == RawTouchPhase::Started {
            // Its end was missed.
            if let Some(i) = index {
                let mut touch = self.touches.remove(i);
                self.tell_touch(&mut touch, RawTouchPhase::Cancelled, 0.0, place);
            }
            let owner = place.surface_at(at);
            if self.lock.is_none() {
                self.landed = owner;
                self.press_takes_keyboard(owner, place);
            }
            let mut touch = Touch {
                id,
                owner,
                at,
                local: at,
            };
            self.tell_touch(&mut touch, phase, pressure, place);
            self.touches.push(touch);
            return;
        }
        let Some(i) = index else { return };
        let mut touch = self.touches.remove(i);
        // A cancel says no place: it was where it last was.
        if phase != RawTouchPhase::Cancelled {
            touch.at = at;
        }
        self.tell_touch(&mut touch, phase, pressure, place);
        if phase == RawTouchPhase::Moved {
            self.touches.insert(i, touch);
        }
    }

    /// The system took pointer `id` away (`None`: every pointer): a finger's
    /// touch is cancelled, a mouse's or pen's buttons are released.
    pub(crate) fn cancelled(&mut self, id: Option<u64>, place: &dyn Place) {
        match id {
            None => self.release_pointers(None, place),
            Some(id) => {
                self.release_buttons_where(|p| p.pointer.id == id, place);
                self.touch(id, RawTouchPhase::Cancelled, (0.0, 0.0), 0.0, place);
            }
        }
        self.settle(place);
    }

    pub(crate) fn set_modifiers(&mut self, modifiers: RawModifiers) {
        self.modifiers = modifiers;
    }

    /// The window gained or lost the focus. A loss releases everything held:
    /// the releases may go to another window.
    pub(crate) fn window_focus(&mut self, focused: bool, place: &dyn Place) {
        self.blurred = !focused;
        if !focused {
            self.release_pointers(None, place);
            self.lock = None;
        }
        self.settle(place);
        // After the made-up releases: a key kept past them would wait for a
        // real one that went to another window.
        if !focused {
            self.keys.clear();
        }
    }
}
