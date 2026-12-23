//! Ending the focused editor's composition as a commit into the document it was
//! begun in, before the event that ends it is handled, and what the platform's
//! input method still sends afterwards.

use super::event_dispatch::EventCx;
use super::*;

/// See [`RinchApp::composing_press`].
struct ComposingPress {
    handle: crate::editor::EditorHandle,
    /// The position pressed and where its caret was; `None` off every textblock.
    at: Option<(rinch_editor_core::Pos, (f32, f32, f32))>,
    /// The selection the text replaces.
    from: rinch_editor_core::Pos,
    to: rinch_editor_core::Pos,
    size: usize,
}

/// How long after an editor committed a composition itself the input method's own
/// commit of the same text is taken for that composition's.
/// Long, because it is judged when the commit is handled, and the press may have had
/// the app open a large document first; a key or a new composition ends it sooner.
const IME_ECHO: std::time::Duration = std::time::Duration::from_secs(5);

impl RinchApp {
    /// End the focused editor's composition if `event` ends one, and swallow an
    /// input method's late commit of the text just written. Part of the event
    /// preamble; answers whether the event was consumed here.
    pub(super) fn end_composition_for(
        &mut self,
        event: &PlatformEvent,
        cx: EventCx,
        actions: &mut Vec<AppAction>,
    ) -> bool {
        // A press outside the composing text lands on the page as it was
        // pressed: an app may hide what is under it as it hears of the edit.
        // One inside is a caret in that text, which has to be laid out first,
        // and which the app may have moved: it goes where the text went.
        let press = match *event {
            PlatformEvent::MouseDown { x, y, button } => Some((x, y, button)),
            _ => None,
        };
        let pressed_in = press.and_then(|(x, y, _)| self.composing_press(x, y));
        if self.finish_composition_before(event, pressed_in.is_some()) {
            actions.push(AppAction::RequestRedraw);
            if press.is_none() || pressed_in.is_some() {
                self.refresh_editor_overlays();
                self.resolve_and_repaint(cx.vp_w, cx.vp_h);
            }
            if let (Some((x, y, button)), Some(pressed)) = (press, pressed_in)
                && let Some((dx, dy)) = self.moved_since(&pressed)
                && (dx.abs() >= 1.0 || dy.abs() >= 1.0)
            {
                let (x, y) = (x + dx, y + dy);
                let moved = PlatformEvent::MouseDown { x, y, button };
                actions.extend(self.handle_event_inner(moved, cx.window_size, cx.scale_factor));
                // The pointer is not over the caret it placed, so its next move
                // would select from there to wherever it is.
                crate::editor::end_drag(self.input_doc());
                return true;
            }
        }
        self.is_ime_echo(event)
    }

    /// Note a composition an editor ended itself: the restart owed, and the text
    /// an input method may still deliver as it is restarted.
    pub(super) fn collect_ended_composition(&mut self) {
        if let Some(text) = crate::editor::take_ended_composition(self.doc_key()) {
            self.ime_restart = true;
            self.ime_echo = Some((text, Instant::now()));
        }
    }

    /// Whether `event` is an input method committing, late, the very text an
    /// editor already committed itself. Answered once, and only for a commit that
    /// follows with no key press and no new composition between, within
    /// [`IME_ECHO`].
    fn is_ime_echo(&mut self, event: &PlatformEvent) -> bool {
        self.collect_ended_composition();
        match event {
            PlatformEvent::KeyDown { .. } => self.ime_echo = None,
            PlatformEvent::Ime(ImeEvent::Preedit { text, .. }) if !text.is_empty() => {
                self.ime_echo = None;
            }
            PlatformEvent::Ime(ImeEvent::Commit(text)) => {
                return self
                    .ime_echo
                    .take()
                    .is_some_and(|(ended, at)| ended == *text && at.elapsed() < IME_ECHO);
            }
            _ => {}
        }
        false
    }

    /// End the focused editor's composition as a commit before `event` is
    /// handled, if `event` is one that ends it: a press anywhere (a browser's
    /// `compositionend` comes before `mousedown` is acted on, and the press may
    /// open another document in the same editor), the window losing the keyboard
    /// or being closed, and the input method switched off with the composition
    /// still showing (Wayland's `leave`). `in_text`: it is a press in the composing
    /// text, so the user has not left it. Answers whether one was ended.
    fn finish_composition_before(&mut self, event: &PlatformEvent, in_text: bool) -> bool {
        let ends = matches!(
            event,
            PlatformEvent::MouseDown { .. }
                | PlatformEvent::WindowFocus(false)
                | PlatformEvent::CloseRequested
                | PlatformEvent::Ime(ImeEvent::Disabled)
        );
        let FocusTarget::Editor(id) = self.focus_target else {
            return false;
        };
        let finished = ends
            && crate::editor::editor_for_doc(self.doc_key(), id).is_some_and(|handle| {
                if in_text {
                    handle.finish_composition()
                } else {
                    crate::editor::while_composition_left(|| handle.finish_composition())
                }
            });
        if finished {
            self.editor_goal_x = None;
        }
        finished
    }

    /// A press at `(x, y)` in the text of the focused editor while it is composing:
    /// what it is on, for [`Self::moved_since`]. `None` for a press anywhere else.
    fn composing_press(&self, x: f32, y: f32) -> Option<ComposingPress> {
        let FocusTarget::Editor(container) = self.focus_target else {
            return None;
        };
        let handle = crate::editor::editor_for_doc(self.doc_key(), container)
            .filter(|handle| handle.is_composing())?;
        if !matches!(
            self.text_target_at(x, y),
            Some(text_context_menu::TextTarget::Editor(at)) if at == container
        ) {
            return None;
        }
        let at = self
            .editor_point(x, y)
            .filter(|hit| hit.container == container)
            .and_then(|hit| hit.pos(&handle))
            .and_then(|pos| Some((pos, self.editor_caret_point(&handle, pos)?)));
        let selection = handle.selection();
        Some(ComposingPress {
            at,
            from: selection.from(),
            to: selection.to(),
            size: handle.doc().content().size(),
            handle,
        })
    }

    /// How far what was pressed has moved in the window, now that the composition is
    /// in the document and laid out: by the text itself, and by whatever the app
    /// changed as it heard of the edit.
    fn moved_since(&self, press: &ComposingPress) -> Option<(f32, f32)> {
        let (pos, (x, y, _)) = press.at?;
        let now = if pos >= press.to {
            let grown = press.handle.doc().content().size() as isize - press.size as isize;
            rinch_editor_core::Pos(pos.0.checked_add_signed(grown)?)
        } else {
            pos.min(press.from)
        };
        let (now_x, now_y, _) = self.editor_caret_point(&press.handle, now)?;
        Some((now_x - x, now_y - y))
    }
}
