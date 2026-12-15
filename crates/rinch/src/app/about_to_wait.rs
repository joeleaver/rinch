//! The once-per-turn work at `AboutToWait`. Routed here from
//! `handle_event_inner`.

use super::event_dispatch::EventCx;
use super::*;

impl RinchApp {
    /// The end of a turn of the event loop (`PlatformEvent::AboutToWait`): the
    /// work that is settled once per turn rather than per event.
    pub(super) fn on_about_to_wait(&mut self, cx: EventCx, actions: &mut Vec<AppAction>) {
        let EventCx { vp_w, vp_h, .. } = cx;
        // A focused registered target `set_inner_html` freed (#1509):
        // release the claim now, so its `on_focus_lost` runs and the
        // claim is not left on a dead (or re-minted) id until the next
        // key, Tab or click. One scan of an empty list otherwise.
        if let FocusTarget::Node(id) = self.focus_target
            && crate::focus_registry::was_freed(self.doc_key(), id)
        {
            self.set_focus_target(FocusTarget::None);
        }
        // Was there anything to tick? Not: is anything still running
        // afterwards. A transition that *finishes* on this tick applies
        // its end value and then reports nothing active, and that last
        // tick is the one that puts the sheet in its open position. On
        // a shell whose first paint after the tap is slower than the
        // transition is long — Android's is around 300ms against a
        // 220ms slide — it is the *only* tick the transition ever gets,
        // so gating the repaint on "still running" drops every frame
        // there was.
        //
        // "Anything to tick" means anything the tick can *move*. A
        // paused animation stays in `active_animations` — its frozen
        // sample still has to reach `computed_style` on each cascade —
        // but it has nothing to advance, and counting it here marked
        // the scene dirty on every pass, which the Android loop reads
        // as a frame to present (#763). A running animation that the
        // tick judges unchanged moves nothing either (#3318), so the
        // scene is dirtied by the animations and transitions that drew
        // (#3344: a transition is judged as an animation is, and the
        // tick that ends one always draws its end value);
        // `had_running` still holds the drag auto-scroll's clock.
        // A window that cannot be seen, or a turn sooner than the
        // app's rate cap allows, ticks nothing (#3328, #3329).
        let may_tick = self.begin_animation_turn();
        let had_running = self.doc.as_ref().is_some_and(|doc| {
            let d = doc.borrow();
            !d.tree.animations.active_transitions.is_empty() || d.tree.has_running_animations()
        });

        // Tick active CSS transitions — this updates interpolated values
        // in computed_style and marks affected nodes dirty.
        if let Some(doc) = &self.doc
            && may_tick
        {
            doc.borrow_mut().tick_transitions();
        }

        // Whether anything still runs is not what asks for a frame
        // (#3318): what the tick drew is (`animation_tick_drew`), and
        // `animation_deadline` wakes the loop for the rest.
        if let Some(doc) = &self.doc
            && may_tick
        {
            doc.borrow_mut().tick_animations();
        }

        // Transitions/animations modify computed_style directly — mark scene dirty
        // so build_scene() rebuilds the Vello scene with interpolated values.
        // An animation or a transition counts only when the tick wrote
        // a sample or ended it (#3318, #3344): one judged unchanged left
        // the frame on screen as it is, and `animation_deadline` wakes
        // the loop when it next moves.
        let drew = self.animation_tick_drew();
        if drew {
            self.scene_dirty = true;
        }
        self.end_animation_turn(drew);

        // A drag resting in an edge band scrolls a frame's worth, and
        // keeps the clock turning for the next one.
        if self.tick_drag_auto_scroll(rinch_core::timer::now(), vp_w, vp_h, had_running) {
            actions.push(AppAction::RequestRedraw);
        }
        // A field drag-select held outside its field scrolls it
        // toward the pointer each frame (#3255).
        if self.tick_field_select_auto_scroll() {
            actions.push(AppAction::RequestRedraw);
        }
        // A wheel notch gliding (#2287) moves a frame's worth; the
        // clock stops once the last one has arrived.
        if self.tick_wheel_scroll() {
            actions.push(AppAction::RequestRedraw);
        }

        if self.has_dirty_nodes() {
            if self.resolve_and_repaint(vp_w, vp_h) {
                actions.push(AppAction::RequestRedraw);
            }
        }

        // Process any pending input focus request from effects
        // It applies any set_selection_range()/select() (issue #552)
        // after the focus request. A selection applied here is drawn:
        // the wake that sent it decided before this turn (#2608 review).
        if self.drain_focus_requests(true) {
            actions.push(AppAction::RequestRedraw);
        }

        // Poll active video players for signal updates (position, duration, etc.)
        // and keep the render loop active while video is playing.
        let any_video = {
            #[cfg(feature = "video")]
            {
                let active = rinch_video::is_video_active();
                if active {
                    rinch_video::poll_active_players();
                }
                active
            }
            #[cfg(not(feature = "video"))]
            {
                false
            }
        };

        // Video polling may have dirtied nodes (signal updates) — check again
        if any_video && self.has_dirty_nodes() {
            if self.resolve_and_repaint(vp_w, vp_h) {
                actions.push(AppAction::RequestRedraw);
            }
        }

        // A tick that drew asks for its frame, the one that ended the
        // last animation (writing a fill, handing back the cascaded
        // values) as well as a moving one; a running animation or
        // transition the tick judged unchanged asks for none (#3318,
        // #3344). The tick that finished the last transition drew too
        // (it is in `transitions_ticked`): `tick_transitions` answers
        // only whether any still run, and its end value was once left
        // unpainted until something else asked for a frame — a step a
        // visible window's last frame hid, and the whole run for a
        // window shown again after the transition ended while it was
        // hidden (#3328).
        if drew || any_video {
            actions.push(AppAction::RequestRedraw);
        }

        // Content a layout or scroll moved under a still mouse is
        // hovered (#2766), after every resolve above.
        if self.rehover_still_pointer(vp_w, vp_h, actions) {
            actions.push(AppAction::RequestRedraw);
        }

        // A pointer that has rested long enough shows its `title`
        // (#1646); a shown tooltip follows its `title`.
        if self.tick_title_tooltip(rinch_core::timer::now(), vp_w, vp_h) {
            actions.push(AppAction::RequestRedraw);
        }
    }
}
