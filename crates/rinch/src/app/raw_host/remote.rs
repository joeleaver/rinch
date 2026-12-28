//! The interface's half of raw input that the event thread routes
//! (`shell/event_host/raw.rs`, #3893): it publishes the facts, and handles
//! each event by the mark that came before it.

use winit::window::WindowId;

use super::*;
use crate::shell::event_host::raw::{self, Published, RawList, RawMark, RawTold, Refusals};

/// What an app keeps for its window's raw input on the event thread.
pub(crate) struct Remote {
    window: WindowId,
    doc: Option<u64>,
    /// What became of the event in hand, and of the later ones until the next
    /// mark.
    mark: RawMark,
    /// The presses handled, of those the event thread counted.
    seen: u64,
    /// What it was last told.
    sent: Option<Published>,
    pub(crate) refusals: Refusals,
    /// While an event of the interface's own is handled: the raw surfaces of
    /// the mark, and what was judged before.
    injected: Option<(RawList, Option<bool>)>,
}

impl Drop for Remote {
    fn drop(&mut self) {
        if let Some(doc) = self.doc {
            crate::render_surface::set_routed_raw(doc, None);
        }
    }
}

impl RinchApp {
    /// The event thread routes the raw input of this app's window: `window`.
    pub(crate) fn route_raw_on_event_thread(&mut self, window: WindowId) {
        let doc = rinch_core::doc_identity(self.doc_key());
        // The one before lets go of the document first.
        self.raw.remote = None;
        if let Some(doc) = doc {
            crate::render_surface::set_routed_raw(doc, Some(RawList::default()));
        }
        self.raw.remote = Some(Remote {
            window,
            doc,
            mark: RawMark::default(),
            seen: 0,
            sent: None,
            refusals: Refusals::default(),
            injected: None,
        });
    }

    /// Whether other surfaces are raw by `mark` than by the last one: what is
    /// held back of the events before it must be handled first.
    pub(crate) fn raw_mark_changes_surfaces(&self, mark: &RawMark) -> bool {
        let remote = self.raw.remote.as_ref();
        remote.is_some_and(|remote| remote.mark.raw != mark.raw)
    }

    /// `mark` is true of the events from here on.
    pub(crate) fn take_raw_mark(&mut self, mark: RawMark) {
        let Some(remote) = &mut self.raw.remote else {
            return;
        };
        if let Some(doc) = remote.doc {
            crate::render_surface::set_routed_raw(doc, Some(mark.raw.clone()));
            crate::render_surface::forget_removed_raw(doc, &mark.raw);
        }
        remote.mark = mark;
    }

    /// The mark of the event in hand, if the event thread routed it.
    pub(crate) fn raw_mark(&self) -> Option<&RawMark> {
        self.raw.remote.as_ref().map(|remote| &remote.mark)
    }

    /// The event the mark came for has been handled.
    pub(crate) fn raw_mark_handled(&mut self) {
        if let Some(remote) = &mut self.raw.remote {
            remote.seen = remote.mark.decisions;
        }
    }

    /// Have the event thread route an event of the interface's own, and
    /// handle it by the answer until [`Self::end_injected`].
    pub(super) fn inject_raw(
        &mut self,
        event: RawEvent,
        window_size: (u32, u32),
        scale: f64,
    ) -> bool {
        self.publish_raw_remotely(window_size, scale);
        let Some(remote) = self.raw.remote.as_ref().filter(|_| self.raw.active) else {
            return false;
        };
        let Some(answer) = raw::inject(remote.window, event) else {
            return false;
        };
        for told in answer.told {
            if let RawTold::Lock { serial, now } = told {
                crate::shell::pointer_lock::changed_by_event_thread(serial, now);
            }
        }
        let remote = self.raw.remote.as_mut().expect("asked above");
        let judged = crate::pointer_lock::set_judged(Some(answer.lock_escape));
        let marked = remote
            .doc
            .and_then(|doc| crate::render_surface::set_routed_raw(doc, Some(answer.raw)));
        // Of two in one event (a missed release, then the move that proved
        // it) the first remembers what was before.
        if remote.injected.is_none() {
            remote.injected = Some((marked.unwrap_or_default(), judged));
        }
        answer.taken
    }

    /// The event of [`Self::inject_raw`] has been handled.
    pub(crate) fn end_injected(&mut self) {
        let Some(remote) = &mut self.raw.remote else {
            return;
        };
        if let Some((raw, judged)) = remote.injected.take() {
            crate::pointer_lock::set_judged(judged);
            if let Some(doc) = remote.doc {
                crate::render_surface::set_routed_raw(doc, Some(raw));
            }
        }
    }

    /// A press that goes on past an overlay that closed on it.
    pub(super) fn repeat_raw_press(
        &mut self,
        event: RawEvent,
        window_size: (u32, u32),
        scale: f64,
    ) {
        self.publish_raw_remotely(window_size, scale);
        if let Some(remote) = self.raw.remote.as_ref().filter(|_| self.raw.active) {
            raw::repeat_press(remote.window, event);
        }
    }

    /// Tell the event thread what it routes by, if that changed.
    pub(super) fn publish_raw_remotely(&mut self, window_size: (u32, u32), scale: f64) {
        let doc = rinch_core::doc_identity(self.doc_key());
        let members = crate::render_surface::raw_members(doc, scale);
        let active = !members.is_empty();
        if !active && !self.raw.active {
            return;
        }
        self.raw.active = active;
        self.refresh_raw_map(&members, window_size, scale);
        let new = Published {
            facts: Facts {
                members,
                keyboard: self.raw_keyboard(),
                lock: None,
                keys_elsewhere: self.raw.keys_elsewhere,
            },
            map: self.raw.map.clone(),
            scale,
            ..Published::default()
        };
        let Some(remote) = &mut self.raw.remote else {
            return;
        };
        let new = Published {
            refusals: remote.refusals.clone(),
            seen: remote.seen,
            ..new
        };
        if remote.sent.as_ref().is_some_and(|sent| new.same(sent)) {
            return;
        }
        remote.sent = Some(new.clone());
        raw::publish(remote.window, new);
    }

    /// Whether `event`, a press or a wheel the event thread gave to a raw
    /// surface, now finds something else there: a button that moved under it
    /// while it waited must not be clicked too. The surface still gets the
    /// focus the press gave it.
    pub(crate) fn raw_press_is_elsewhere(
        &mut self,
        event: &PlatformEvent,
        window_size: (u32, u32),
        scale: f64,
    ) -> bool {
        let (at, button) = match event {
            PlatformEvent::MouseDown { x, y, button } => ((*x, *y), Some(*button)),
            PlatformEvent::MouseWheel { x, y, .. }
            | PlatformEvent::MouseWheelLines { x, y, .. } => ((*x, *y), None),
            _ => return false,
        };
        let Some(to) = self.raw_mark().and_then(|mark| mark.to) else {
            return false;
        };
        let doc = rinch_core::doc_identity(self.doc_key());
        let members = crate::render_surface::raw_members(doc, scale);
        let shown = members.iter().any(|m| m.slot.surface == to);
        self.refresh_raw_map(&members, window_size, scale);
        let found = match button {
            Some(MouseButton::Left) => PrimaryPress(&self.raw.map).surface_at(at),
            _ => self.raw.map.surface_at(at),
        };
        if found == Some(to) {
            return false;
        }
        if button.is_some()
            && shown
            && crate::render_surface::raw_focus_on_press(to)
            && self.set_focus_target(FocusTarget::Surface(to))
        {
            crate::render_surface::set_focused_surface(Some(to));
        }
        true
    }
}
