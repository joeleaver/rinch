//! The app's side of raw surface input (#3893): the facts and the map the
//! router works from, and the events it is given.
//!
//! In one-thread mode the router runs in front of the app's own dispatch. The
//! desktop shell routes each window event as winit delivers it
//! (`rinch_runtime/raw_events.rs`) and marks the app `routed` while it hands
//! the app what became of it; [`RinchApp::handle_event`] routes every other
//! event itself (an embed host's, Android's, a debug client's). Either way a
//! raw handler has heard an event before the document sees it.
//!
//! Where the interface has a thread of its own the router is the event
//! thread's, and this side only publishes to it (`remote`).

#[cfg(feature = "windowing")]
mod remote;

use std::sync::Arc;

use peniko::kurbo::Rect;
use rinch_platform::WHEEL_LINE_PX;

use super::key_naming::hook_key_str;
use super::*;
pub(crate) use crate::raw_input::feed::RawEvent;
use crate::raw_input::feed::{WindowMap, feed};
use crate::raw_input::map::SurfaceMap;
use crate::raw_input::route::{Facts, KeyInput, Member, Router};
use crate::raw_input::{RawButton, RawModifiers};
#[cfg(feature = "windowing")]
use crate::raw_input::{feed::PrimaryPress, route::Place};

/// What a map was computed from: the hit cache's and the region generation,
/// and the raw surfaces.
type MapKey = (u64, u64, Vec<usize>);

/// What an app keeps for its raw surfaces.
#[derive(Default)]
pub(crate) struct RawHost {
    router: Router,
    map: Arc<WindowMap>,
    key: Option<MapKey>,
    /// The router has surfaces it told something, or had last time.
    active: bool,
    /// The event being dispatched has been routed already.
    pub(crate) routed: bool,
    /// The window's keys go to a menu window.
    pub(crate) keys_elsewhere: bool,
    /// The router has been told whether the window has the focus.
    focus_known: bool,
    /// The keyboard's focus work was done for a key and asks for a frame.
    redraw: bool,
    /// The event thread routes this window's input, and `router` is unused.
    #[cfg(feature = "windowing")]
    pub(crate) remote: Option<remote::Remote>,
}

impl From<Modifiers> for RawModifiers {
    fn from(m: Modifiers) -> Self {
        Self {
            shift: m.shift,
            ctrl: m.ctrl,
            alt: m.alt,
            meta: m.meta,
        }
    }
}

/// The printable part of a key press's text.
pub(crate) fn typed_text(text: Option<&str>) -> Option<String> {
    let text: String = text?.chars().filter(|c| !c.is_control()).collect();
    (!text.is_empty()).then_some(text)
}

/// What a key means, as a browser spells `KeyboardEvent.key`.
pub(crate) fn key_str(key: KeyCode, text: Option<&str>, logical: Option<&str>) -> String {
    hook_key_str(key, text, logical).unwrap_or_else(|| "Unidentified".into())
}

fn code_str(key: KeyCode) -> String {
    match key {
        // The browser's `code` for a key it cannot name.
        KeyCode::Other => String::new(),
        key => format!("{key:?}"),
    }
}

/// The raw event `event` is, if it is input.
fn raw_event_of(event: &PlatformEvent) -> Option<RawEvent> {
    let pointer = crate::render_surface::current_pointer;
    let raw_button = |b: MouseButton| {
        RawButton::from(crate::render_surface::SurfaceMouseButton::from_platform(b))
    };
    Some(match event {
        PlatformEvent::MouseMove { x, y } => RawEvent::Moved(pointer(false), (*x, *y)),
        PlatformEvent::MouseLeft => RawEvent::Left,
        PlatformEvent::MouseDown { x, y, button } => RawEvent::Button {
            pointer: pointer(true),
            button: raw_button(*button),
            pressed: true,
            at: (*x, *y),
        },
        PlatformEvent::MouseUp { x, y, button } => RawEvent::Button {
            pointer: pointer(false),
            button: raw_button(*button),
            pressed: false,
            at: (*x, *y),
        },
        PlatformEvent::PointerCancel => RawEvent::Cancelled(None),
        // A line wheel comes round again as the `MouseWheel` of its pixels
        // (`handle_event_inner`), and is routed then.
        PlatformEvent::MouseWheel { .. } => return raw_wheel_of(event),
        PlatformEvent::PointerMotion { dx, dy } => RawEvent::Motion(*dx, *dy),
        PlatformEvent::KeyDown {
            key: code,
            logical_key,
            text,
            modifiers,
            repeat,
        } => RawEvent::Key(KeyInput {
            code: code_str(*code),
            key: key_str(*code, text.as_deref(), logical_key.as_deref()),
            text: typed_text(text.as_deref()),
            pressed: true,
            repeat: match repeat {
                KeyRepeat::Fresh => Some(false),
                KeyRepeat::Repeat => Some(true),
                KeyRepeat::Unknown => None,
            },
            modifiers: (*modifiers).into(),
        }),
        PlatformEvent::KeyUp {
            key: code,
            logical_key,
            modifiers,
        } => RawEvent::Key(KeyInput {
            code: code_str(*code),
            key: key_str(*code, None, logical_key.as_deref()),
            text: None,
            pressed: false,
            repeat: Some(false),
            modifiers: (*modifiers).into(),
        }),
        PlatformEvent::ModifiersChanged(m) => RawEvent::Modifiers((*m).into()),
        PlatformEvent::WindowFocus(focused) => RawEvent::WindowFocus(*focused),
        _ => return None,
    })
}

/// A platform wheel event as a raw one: logical pixels, the DOM's sign.
pub(crate) fn raw_wheel_of(event: &PlatformEvent) -> Option<RawEvent> {
    let (x, y, dx, dy) = match *event {
        PlatformEvent::MouseWheel {
            x,
            y,
            delta_x,
            delta_y,
        } => (x, y, delta_x, delta_y),
        PlatformEvent::MouseWheelLines {
            x,
            y,
            lines_x,
            lines_y,
        } => (x, y, lines_x * WHEEL_LINE_PX, lines_y * WHEEL_LINE_PX),
        _ => return None,
    };
    // `0.0 -`, so that no motion is `0.0` and not `-0.0`.
    Some(RawEvent::Wheel {
        delta: ((0.0 - dx) as f32, (0.0 - dy) as f32),
        at: (x, y),
    })
}

impl RinchApp {
    /// Route `event` to the raw surfaces and run their handlers. Answers
    /// whether it was a key that is theirs alone, which must go no further.
    pub(crate) fn route_raw(
        &mut self,
        event: RawEvent,
        window_size: (u32, u32),
        scale: f64,
    ) -> bool {
        #[cfg(feature = "windowing")]
        if self.raw.remote.is_some() {
            return self.inject_raw(event, window_size, scale);
        }
        // Focus work parked for the next key decides whose key it is.
        if let RawEvent::Key(KeyInput { pressed: true, .. }) = &event
            && self.raw.active
        {
            let (w, h) = Self::layout_viewport(window_size, scale);
            self.raw.redraw |= self.drain_focus_before_input(w, h);
        }
        self.publish_raw(window_size, scale);
        if !self.raw.active {
            // Nothing to tell, but these must be known when there is.
            match event {
                RawEvent::Modifiers(m) => self.raw.router.set_modifiers(m),
                RawEvent::WindowFocus(f) => {
                    self.raw.focus_known = true;
                    self.raw.router.window_focus(f, &*self.raw.map);
                }
                _ => {}
            }
            return false;
        }
        let taken = feed(&mut self.raw.router, event, &self.raw.map);
        let out = self.raw.router.take();
        crate::raw_input::state::deliver(out);
        taken
    }

    /// Route a platform event nobody routed yet: [`Self::route_raw`]'s
    /// answer.
    pub(super) fn route_raw_platform_event(
        &mut self,
        event: &PlatformEvent,
        window_size: (u32, u32),
        scale: f64,
    ) -> bool {
        if self.raw.routed {
            return false;
        }
        // The proof that a release was missed (#381) ends the press.
        if matches!(event, PlatformEvent::MouseMove { .. }) && released_buttons::reported() {
            let pointer = crate::render_surface::current_pointer(false);
            self.route_raw(RawEvent::Cancelled(Some(pointer)), window_size, scale);
        }
        raw_event_of(event).is_some_and(|raw| self.route_raw(raw, window_size, scale))
    }

    /// A press that goes on past an overlay that closed on it (a context
    /// menu's, #2170; an open `<select>` list's, #3457): a surface now under
    /// it hears it, unless one had it already (under a lock, whatever was over
    /// it).
    pub(super) fn route_repeated_press(
        &mut self,
        press: &PlatformEvent,
        window_size: (u32, u32),
        scale: f64,
    ) {
        #[cfg(feature = "windowing")]
        if crate::raw_input::in_use() && self.raw.remote.is_some() {
            if let Some(raw) = raw_event_of(press) {
                self.repeat_raw_press(raw, window_size, scale);
            }
            return;
        }
        if crate::raw_input::in_use()
            && let Some(raw) = raw_event_of(press)
            && !matches!(&raw, RawEvent::Button { pointer, .. }
                if self.raw.router.owns_press(pointer.id))
        {
            self.route_raw(raw, window_size, scale);
        }
    }

    /// Hand the router the interface's facts as they are now, and tell the
    /// surfaces what changed.
    fn publish_raw(&mut self, window_size: (u32, u32), scale: f64) -> Vec<Member> {
        let doc = self.doc_key();
        let members = crate::render_surface::raw_members(rinch_core::doc_identity(doc), scale);
        let active = !members.is_empty();
        if !active && !self.raw.active {
            return members;
        }
        self.raw.active = active;
        // The focus changes before the first raw handler were not routed.
        if !std::mem::replace(&mut self.raw.focus_known, true) {
            let focused = self.window_focused;
            self.raw.router.window_focus(focused, &*self.raw.map);
        }
        self.refresh_raw_map(&members, window_size, scale);
        let facts = Facts {
            members: members.clone(),
            keyboard: self.raw_keyboard(),
            lock: crate::pointer_lock::lock_for(doc),
            keys_elsewhere: self.raw.keys_elsewhere,
        };
        self.raw.router.publish(facts, &*self.raw.map);
        let out = self.raw.router.take();
        if !active {
            self.raw.router.forget_held();
        }
        crate::raw_input::state::deliver(out);
        members
    }

    /// The surface the focus arbiter gives the keyboard.
    fn raw_keyboard(&self) -> Option<usize> {
        match self.focus_target {
            FocusTarget::Surface(id) if self.open_text_menu.is_none() => Some(id),
            _ => None,
        }
    }

    fn refresh_raw_map(&mut self, members: &[Member], window_size: (u32, u32), scale: f64) {
        let menu_open = self.open_text_menu.is_some();
        let resize_inside = self
            .window_props
            .as_ref()
            .filter(|p| p.borderless && p.resizable)
            .and_then(|p| p.resize_inset)
            .map(|inset| {
                let (w, h) = Self::layout_viewport(window_size, scale);
                let inset = inset as f64;
                Rect::new(inset, inset, w as f64 - inset, h as f64 - inset)
            });
        // Touched only by a change: the event thread can hold it too.
        if (self.raw.map.menu_open, self.raw.map.resize_inside) != (menu_open, resize_inside) {
            let map = Arc::make_mut(&mut self.raw.map);
            (map.menu_open, map.resize_inside) = (menu_open, resize_inside);
        }
        let Some(doc) = self.doc.as_ref() else {
            Arc::make_mut(&mut self.raw.map).surfaces = SurfaceMap::default();
            self.raw.key = None;
            return;
        };
        let doc = doc.borrow();
        let tree = &doc.tree;
        let ids: Vec<usize> = members.iter().map(|m| m.slot.surface).collect();
        let key = (tree.hit_cache.generation(), tree.region_generation, ids);
        if self.raw.key.as_ref() != Some(&key) {
            Arc::make_mut(&mut self.raw.map).surfaces =
                super::hit_testing::surface_map(tree, &key.2);
            self.raw.key = Some(key);
        }
    }

    /// After the interface has had an event: act on what the controls asked
    /// for, and tell the surfaces what the event changed (the focus the press
    /// moved, a lock it took). Answers whether the window wants a frame.
    ///
    /// Not before: a lock taken between a press's raw delivery and its
    /// dispatch would hold the pointer before the press gave its surface the
    /// interface's focus.
    pub(crate) fn settle_raw(&mut self, window_size: (u32, u32), scale: f64) -> bool {
        #[cfg(feature = "windowing")]
        if self.raw.remote.is_some() {
            // Whose the next key is must be known there before it comes.
            if self.raw.active {
                let (w, h) = Self::layout_viewport(window_size, scale);
                self.raw.redraw |= self.drain_focus_before_input(w, h);
            }
            self.publish_raw_remotely(window_size, scale);
            return std::mem::take(&mut self.raw.redraw);
        }
        let members = self.publish_raw(window_size, scale);
        if !members.is_empty() {
            let router = &self.raw.router;
            crate::render_surface::apply_raw_wishes(&members, |id| router.holds(id));
            self.publish_raw(window_size, scale);
        }
        std::mem::take(&mut self.raw.redraw)
    }
}
