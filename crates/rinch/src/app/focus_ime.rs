//! The IME state the focus arbiter wants the platform input method in
//! ([`ImeState`]), the change a host applies to get there ([`ImeChange`]),
//! and [`RinchApp::ime_state`], the one bridge from focus to it.

use super::*;
use rinch_core::ElementBounds;

/// The IME state the focus arbiter wants the platform input method to be in.
///
/// The desktop shell diffs it against the window's current IME state each tick
/// and issues a winit `request_ime_update` only on change, so enable/disable and
/// candidate-box placement follow focus and the caret uniformly across targets.
/// An embedded host reads the same answer through
/// [`RinchContext::ime_state`](crate::embed::RinchContext::ime_state) and drives
/// its own input method from it (#1147).
// The Android shell drives no platform IME from the arbiter yet (#372).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct ImeState {
    /// Whether a text target is focused, the window has focus, and the target
    /// takes composition: an `<input>`/`<textarea>`, an editor that is not
    /// read-only, or a node registered with `FocusEntry::on_ime`.
    pub enabled: bool,
    /// The caret's rect for candidate-box placement, in **logical** (CSS)
    /// pixels from the document's top-left, where the caret is painted
    /// (transforms and a field's horizontal scroll included), when known.
    pub cursor_area: Option<ElementBounds>,
}

/// One request that moves a platform input method from the state last applied
/// to the state wanted now. The desktop shell turns it into a winit
/// `ImeRequest`; an embedded host gets it from
/// [`RinchContext::take_ime_change`](crate::embed::RinchContext::take_ime_change)
/// and makes its own platform's call.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum ImeChange {
    /// Switch the input method on. `cursor_area` is where the candidate box
    /// goes, or `None` when the target has no caret rect yet (the desktop shell
    /// then uses a 1x16 box at the origin).
    #[non_exhaustive]
    Enable {
        /// The candidate box, logical px.
        cursor_area: Option<ElementBounds>,
    },
    /// The input method stays on; the candidate box moves.
    #[non_exhaustive]
    Update {
        /// The candidate box, logical px.
        cursor_area: ElementBounds,
    },
    /// Switch the input method off.
    Disable,
}

// iOS's shell drives UIKit from the state itself (`ios_typing`).
#[cfg_attr(target_os = "ios", allow(dead_code))]
impl ImeState {
    /// Advance `self`, the state last applied to the platform, to `desired`,
    /// and answer the request that does it, or `None` when nothing needs
    /// saying. The one decision the desktop shell's `sync_ime` and
    /// `RinchContext::take_ime_change` both make: an enable/disable flip is one `Enable`/`Disable`; while on, a
    /// moved caret is an `Update` (a caret that goes away asks for nothing and
    /// is forgotten, so its return is an `Update`); while off, nothing.
    pub(crate) fn change_to(&mut self, desired: ImeState) -> Option<ImeChange> {
        if desired.enabled != self.enabled {
            *self = if desired.enabled {
                desired
            } else {
                ImeState::default()
            };
            return Some(if desired.enabled {
                ImeChange::Enable {
                    cursor_area: desired.cursor_area,
                }
            } else {
                ImeChange::Disable
            });
        }
        if desired.enabled && desired.cursor_area != self.cursor_area {
            self.cursor_area = desired.cursor_area;
            return desired
                .cursor_area
                .map(|cursor_area| ImeChange::Update { cursor_area });
        }
        None
    }

    /// [`change_to`](Self::change_to), for an input method that must drop what it
    /// is composing: if it is on and stays on, the answer is `Disable`, and the
    /// next `change_to` is the `Enable` that brings it back.
    pub(crate) fn restart_to(&mut self, desired: ImeState) -> Option<ImeChange> {
        if self.enabled && desired.enabled {
            *self = ImeState::default();
            return Some(ImeChange::Disable);
        }
        self.change_to(desired)
    }

    /// `cursor_area` as `(x, y, w, h)`, for the crate's own tests.
    #[cfg(test)]
    pub(crate) fn cursor_tuple(&self) -> Option<(f32, f32, f32, f32)> {
        self.cursor_area.map(|b| (b.x, b.y, b.width, b.height))
    }
}

/// `(x, y, w, h)` in logical px as the public rect.
fn bounds(area: (f32, f32, f32, f32)) -> ElementBounds {
    ElementBounds {
        x: area.0,
        y: area.1,
        width: area.2,
        height: area.3,
    }
}

impl RinchApp {
    /// Whether an editor ended a composition itself since this was last asked
    /// ([`EditorHandle::finish_composition`](crate::editor::EditorHandle::finish_composition)):
    /// the input method still believes it is composing, so whoever drives it
    /// switches it off and on again.
    pub(crate) fn take_ime_restart(&mut self) -> bool {
        #[cfg(feature = "windowing")]
        self.collect_ended_composition();
        std::mem::take(&mut self.ime_restart)
    }

    /// The IME state the focused target wants — enable + caret rect for a text
    /// target, disabled otherwise. The runtime applies it via the window. This is
    /// the single bridge from focus → the platform IME surface (see
    /// [`ImeState`]).
    pub(crate) fn ime_state(&self) -> ImeState {
        // A blurred window drives no IME, whatever holds the in-document claim
        // (issue #147): the claim is deliberately *kept* across a window blur,
        // so without this gate the OS candidate window would keep following a
        // caret in a window that no longer has the keyboard.
        // Nor does a window under its open text context menu: the menu owns
        // the keyboard, composition included (#822).
        if !self.window_focused || self.open_text_menu.is_some() {
            return ImeState {
                enabled: false,
                cursor_area: None,
            };
        }
        match self.focus_target {
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(container) => {
                let handle = crate::editor::editor_for_doc(self.doc_key(), container);
                // A read-only editor composes nothing (`EditorHandle::set_read_only`
                // refuses the commit and shows no preedit), so the OS input method
                // stays off for it: no candidate window over text that cannot take
                // the result. Re-read on every reconcile, so it follows the switch.
                let enabled = !handle.as_ref().is_some_and(|h| h.refuses_edits());
                let cursor_area = handle.and_then(|handle| {
                    let head = handle.selection().head();
                    self.editor_caret_point(&handle, head)
                        .map(|(x, y, h)| bounds((x, y, 1.0, h)))
                });
                ImeState {
                    enabled,
                    cursor_area,
                }
            }
            FocusTarget::Input(node_id) => ImeState {
                enabled: true,
                cursor_area: self.input_caret_area(node_id).map(bounds),
            },
            // A registered target that consumes composition (`FocusEntry::on_ime`)
            // is a text target and drives IME exactly like the two built-in
            // engines — that is the whole of issue #176's enablement half, and
            // it has to be here, because this is the only bridge to the window.
            // A focusable node that is *not* text (a card, a toolbar button, an
            // unregistered `tabindex`) still reports disabled: switching the OS
            // input method on for it would swallow its keys.
            //
            // `caret_rect` is user code, re-read on every reconcile, so the
            // candidate box follows the caret with no notification needed. An
            // unmounted target is deregistered and falls out here as not-text,
            // so it reports disabled for free.
            FocusTarget::Node(node_id)
                if crate::focus_registry::wants_ime(self.doc_key(), node_id) =>
            {
                ImeState {
                    enabled: true,
                    cursor_area: crate::focus_registry::caret_rect_of(self.doc_key(), node_id)
                        .map(bounds),
                }
            }
            // A generic focusable node is not a text target — explicit rather
            // than folded into `_` so a future text-capable variant can't land
            // here silently (issue #176 documents that trap for Surface).
            FocusTarget::Node(_) => ImeState {
                enabled: false,
                cursor_area: None,
            },
            // Surfaces and no focus do not drive desktop IME.
            _ => ImeState {
                enabled: false,
                cursor_area: None,
            },
        }
    }
}
