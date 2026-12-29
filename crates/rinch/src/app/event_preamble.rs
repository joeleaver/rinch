//! The preamble of `handle_event_inner`: the work every event gets before
//! it is routed by kind, and the interceptors that can consume it there.

use super::event_dispatch::EventCx;
use super::*;

impl RinchApp {
    /// What `handle_event_inner` does with every event before routing it
    /// by kind: pointer lock, a deferred drag layout, the text menu's and
    /// an OS file drag's lifetimes, parked focus work, the missed-release
    /// heal, an editor's composition, the `title` tooltip, an open `<select>` popup and the runtime
    /// popups and text menu that intercept input. Answers whether the event
    /// was consumed here, in which case it goes no further.
    pub(super) fn event_preamble(
        &mut self,
        event: &PlatformEvent,
        cx: EventCx,
        actions: &mut Vec<AppAction>,
    ) -> bool {
        let EventCx {
            vp_w,
            vp_h,
            window_size,
            scale_factor,
        } = cx;
        // A fresh press drops any stale record of its key among the app-wide
        // key listeners, before anything below can consume it (#3062).
        if let PlatformEvent::KeyDown {
            key,
            repeat: KeyRepeat::Fresh,
            ..
        } = event
        {
            rinch_core::note_fresh_key_press(&format!("{key:?}"));
        }

        // Pointer lock (#2092). A lock whose element left the document ends
        // here, on whatever event comes next (`AboutToWait` ends every turn of
        // the desktop loop); a window that lost focus gives the pointer back,
        // as a browser does; and Escape ends a held lock and goes no further —
        // not to the dismiss stack, a key handler or a drag — as the browser
        // consumes the Escape that exits its lock. Raw motion goes to the lock
        // and the motion handlers, and is nothing else's.
        // Only a lock this app asked for: several apps can share the thread
        // (embedded contexts), and another's blur or Escape is not this one's.
        // The Escape's auto-repeats are the lock's too, until it is released:
        // a press that may be a repeat (`Unknown`, Android) counts as one
        // until the `KeyUp` (or a focus loss) says the key went up.
        crate::pointer_lock::prune();
        match event {
            PlatformEvent::WindowFocus(false) => {
                crate::pointer_lock::window_blurred(self.doc_key());
            }
            PlatformEvent::KeyDown {
                key: KeyCode::Escape,
                repeat,
                ..
            } if crate::pointer_lock::escape(self.doc_key(), *repeat == KeyRepeat::Fresh) => {
                actions.push(AppAction::RequestRedraw);
                return true;
            }
            PlatformEvent::KeyUp {
                key: KeyCode::Escape,
                ..
            } => crate::pointer_lock::escape_released(self.doc_key()),
            PlatformEvent::PointerMotion { dx, dy } => {
                crate::pointer_lock::dispatch_routed_motion(*dx, *dy);
                if self.has_pending_layout() {
                    self.resolve_and_repaint(vp_w, vp_h);
                    actions.push(AppAction::RequestRedraw);
                }
                return true;
            }
            _ => {}
        }

        // A drag move deferred its layout to the frame. Anything but another
        // move is settled against it first: a press, release, wheel or drop
        // hit-tests, and must see the dragged box where the last move put it,
        // as it did when the drag arm laid out per move — through the desktop
        // shell (which flushes the move right before the release), an MCP
        // `mouse_move` + `mouse_up` in one wake, embed's `update(&[move, up])`
        // and Android alike, since all of them come through here.
        if self.drag_layout_owed && !matches!(event, PlatformEvent::MouseMove { .. }) {
            self.resolve_and_repaint(vp_w, vp_h);
        }

        // The built-in text context menu (issue #813) lives exactly as long as
        // its target holds the keyboard and is in the document. Checked on
        // every event rather than cleared by a second one — a removal, a
        // programmatic focus move or a replaced document would otherwise
        // leave it armed with nothing to act on (the #189/#463 shape).
        if !self.text_menu_target_is_live() {
            self.close_text_context_menu();
            actions.push(AppAction::RequestRedraw);
        }
        // An OS file drag in progress takes the pointer: while it lasts the
        // window hears no press, release, wheel or key of its own, and a
        // window that lost the keyboard is not where it is dropping. So any of
        // them proves the drag ended, whether or not its `FileHoverCancelled`
        // arrived (the #189 shape: a drop caret and an edge-band scroll armed
        // by the hover must not wait for a cancel that may never come, #1649).
        // A pointer move is weaker proof: on X11 the source's ungrab at the
        // release sends the window a crossing Enter (a move to the shell)
        // *before* the XdndDrop (measured with a GTK source, review of
        // #1655), so a move only hides the caret and stops the scroll; the
        // shown position and the hover target wait for the drop.
        if self.file_drag_live() || self.file_hover_target.is_some() {
            let over = matches!(
                event,
                PlatformEvent::MouseDown { .. }
                    | PlatformEvent::MouseUp { .. }
                    | PlatformEvent::MouseWheel { .. }
                    | PlatformEvent::KeyDown { .. }
                    | PlatformEvent::PointerCancel
                    | PlatformEvent::WindowFocus(false)
            );
            if over && self.end_file_drag() {
                actions.push(AppAction::RequestRedraw);
            }
            if matches!(event, PlatformEvent::MouseMove { .. }) && self.suspend_file_drag() {
                actions.push(AppAction::RequestRedraw);
            }
        }
        // Focus work parked by the handler of an earlier event (an `on_key`,
        // an `oninput`, an interceptor or a menu shortcut that called
        // `focus()` or `blur()`) is applied before the next key, press or
        // composition is routed. The frame clock's drain comes only after
        // every event the platform already has queued, so without this a key
        // queued behind an Escape whose handler blurred the editor was still
        // typed into it (review of #1481, F2). No layout has run, so a
        // request that needs one stays parked, with the releases around it.
        //
        // A key, a composition and the window's keyboard enter go further
        // (#2731): a request that needs a layout, or the mount's `autofocus`,
        // gets one first, so the key lands in the field it focuses and the app
        // hears the window has the keyboard with its field already focused.
        let drained = match event {
            PlatformEvent::KeyDown { .. }
            | PlatformEvent::Ime(_)
            | PlatformEvent::WindowFocus(true) => self.drain_focus_before_input(vp_w, vp_h),
            PlatformEvent::MouseDown { .. } => self.drain_focus_requests(false),
            _ => false,
        };
        if drained {
            actions.push(AppAction::RequestRedraw);
        }
        #[cfg(feature = "windowing")]
        if self.end_composition_for(event, cx, actions) {
            return true;
        }
        // Where the pointer is, before anything can take the move: the desktop
        // shell reads a press's position back out of `cursor_pos` (the move it
        // flushed just before is what set it). The text menu below takes every
        // move while it is open, so recording it only in `on_mouse_move`
        // left a real press judged where the menu was opened, inside its
        // panel: an item never ran and a press elsewhere never closed it.
        if let PlatformEvent::MouseMove { x, y } = *event {
            self.cursor_pos = Some((x, y));
            self.note_press_pointer_move((x, y));
            self.note_surface_press_move((x, y));
        }

        // A primary press while a pointer-capture drag, an editor
        // drag-select, an element drag, a scrollbar-thumb drag or a text
        // selection drag is still live proves its release was missed (issues
        // #381, #1028): a button cannot be pressed twice without being
        // released in between. Desktop cannot see the button state on a move
        // (see `on_mouse_move`), so this is the first event that can tell. Ended
        // **before** the press is dispatched — its handlers must not see the
        // stranded drag, and a drag this very press arms is not the one being
        // ended — and through `on_cancel`: left alone, the next release ran
        // `finish_drag` and committed the stranded drag at this click's
        // position, and a stranded element drag was dropped (`data-ondrop`)
        // by that release. Scoped to this document, like every other ending
        // (#139).
        // Here rather than in `on_primary_press` because the text menu below
        // swallows a press: the press that closes it would otherwise skip the
        // heal, and its release, reaching `on_mouse_up` with the menu gone,
        // committed the stranded drag after all.
        // Every press, handler or not and before anything can swallow it,
        // names the button a pointer-capture drag armed from now on belongs to
        // (issue #1087): `on_mouse_up` ends a drag only on that button's
        // release.
        // And the pointer it, and the gestures of a left press, belong to.
        if let PlatformEvent::MouseDown { x, y, button } = *event {
            rinch_core::note_pointer_press(Self::core_button(button));
            self.note_press_pointer(button, (x, y));
        }
        // A surface that went away (unmounted, unregistered) holds no press.
        self.prune_surface_captures();
        match *event {
            PlatformEvent::MouseDown {
                button: MouseButton::Left,
                ..
            } => {
                let pressing = crate::render_surface::current_pointer(true).id;
                if self.heal_missed_release(vp_w, vp_h, Some(pressing)) {
                    actions.push(AppAction::RequestRedraw);
                }
            }
            // Another button's press proves only its own release missed, and
            // only a surface holds one.
            PlatformEvent::MouseDown { button, .. } => self.end_repeated_surface_press(button),
            _ => {}
        }

        // The `title` tooltip (#1646) goes on anything the user does: a press,
        // a wheel or a key keeps it away from what the pointer is over until
        // the pointer reaches another `title`; a cancel, blur or resize just
        // takes it down. Before the menu below, which swallows presses.
        let tooltip_up = self.title_tooltip.shown.is_some();
        match event {
            PlatformEvent::MouseDown { .. }
            | PlatformEvent::MouseWheel { .. }
            | PlatformEvent::KeyDown { .. } => self.dismiss_title_tooltip(),
            PlatformEvent::PointerCancel
            | PlatformEvent::MouseLeft
            | PlatformEvent::Resized { .. }
            | PlatformEvent::WindowFocus(false)
            | PlatformEvent::FileHoverEnter { .. } => self.hide_title_tooltip(),
            _ => {}
        }
        // A hide is a frame to draw: nothing else this event does need ask
        // for one (a bare Shift press, an embed host's lone press).
        if tooltip_up && self.title_tooltip.shown.is_none() {
            actions.push(AppAction::RequestRedraw);
        }

        // An open native `<select>` popup takes the press first. A press on
        // its list is the popup's; one anywhere else closes it and comes on
        // to the page below, as Chrome delivers it (#3457), so everything
        // after this hits the document without the popup's backdrop.
        if let PlatformEvent::MouseDown { x, y, button } = *event {
            self.select_closed_by_press = None;
            if self.handle_open_select_press(x, y, button, vp_w, vp_h) {
                actions.push(AppAction::RequestRedraw);
                return true;
            }
            // It closed the list, whose backdrop was over every raw surface
            // when the press was routed (#3893).
            if self.select_closed_by_press.is_some() {
                self.route_repeated_press(event, window_size, scale_factor);
            }
        }

        // Where a keyboard scroll starts while nothing has focus (#2977): the
        // node the last press, of any button, landed on.
        if let PlatformEvent::MouseDown { x, y, .. } = *event {
            self.keyboard_scroll_anchor = self.doc.as_ref().and_then(|doc| {
                let d = doc.borrow();
                self.shared_target(&d, x, y)
            });
        }

        // An open runtime popup's resize, file drag and composition (#822).
        if self.runtime_popup_intercept(event, vp_w, vp_h, actions) {
            return true;
        }
        // While it is open the pointer belongs to the menu: an item press runs
        // it, any other press closes it unacted and is swallowed.
        if let Some(menu_actions) = self.text_menu_intercept_pointer(event, vp_w, vp_h) {
            // But the release of a press a surface already had is still that
            // surface's: a menu can open while it is held (a right press on a
            // field beside it, #3951).
            if let PlatformEvent::MouseUp { x, y, button } = *event {
                self.release_surface_press(x, y, button);
            }
            actions.extend(menu_actions);
            return true;
        }
        // Light dismiss (#2168): a press of any button that reaches the
        // document tells every overlay it landed outside, before the press is
        // delivered, and then goes on to its target.
        if let PlatformEvent::MouseDown { x, y, .. } = *event
            && self.dispatch_outside_press(x, y, vp_w, vp_h)
        {
            actions.push(AppAction::RequestRedraw);
        }
        false
    }
}
