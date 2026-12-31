//! The dismiss stack's **key** entries (`dismiss.rs`): the functions that push
//! one, and what counts as being inside its owner.

use std::rc::Rc;

use super::dismiss::{DismissHandle, Handler, push};
use super::dismiss_order::{focus_within, keyboard_within};
use crate::dom::NodeHandle;

/// A registered key handler ([`push_key_handler`]): `true` means "I consumed
/// the key".
pub(super) type KeyFn = Rc<dyn Fn(&super::KeyEventData) -> bool>;

/// A key entry's focus-leave callback ([`push_key_handler`]).
pub(super) type LeaveFn = Rc<dyn Fn()>;

/// What a popup that owns the keyboard says about a key press
/// ([`push_popup_key_handler`], [`offer_popup_key`](super::offer_popup_key)).
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PopupKeyAnswer {
    /// Not the popup's: the next entry, the dismiss stack, the app-wide
    /// listeners and the defaults are offered it as if the popup were closed.
    #[default]
    Pass,
    /// Used: nothing else sees it.
    Consume,
    /// The popup's, and its effect is the platform's default action (Enter or
    /// Space activating the focused item, Tab leaving it): no other entry and
    /// no app-wide listener is offered it, and the default runs.
    KeepForDefault,
}

/// A press offered to a [`push_popup_key_handler`] entry.
#[non_exhaustive]
#[derive(Debug, Clone, Copy)]
pub struct PopupKeyPress<'a> {
    /// The key.
    pub key: &'a super::KeyEventData,
    /// An auto-repeat of the key that was going down when the entry was
    /// pushed: the shortcut that opened the popup, still held. Always `false`
    /// under a host that does not report fresh presses
    /// ([`note_fresh_key_press`](super::note_fresh_key_press)).
    pub held_since_open: bool,
}

/// A registered [`push_popup_key_handler`] callback.
pub(super) type PopupKeyFn = Rc<dyn Fn(PopupKeyPress<'_>) -> PopupKeyAnswer>;

/// Whose a [`Handler::Keys`] entry is: what counts as being in its owner.
#[derive(Clone, Copy)]
pub(super) enum KeysKind {
    /// A popup's: the focus, or a press on its plain content that left nothing
    /// focused.
    Popup,
    /// A widget's: the focus alone.
    Widget,
}

impl KeysKind {
    pub(super) fn holds(self, owner: &NodeHandle) -> bool {
        match self {
            KeysKind::Popup => keyboard_within(owner),
            KeysKind::Widget => focus_within(owner),
        }
    }
}

/// Push a **key** handler onto the top of the stack, for the document `owner`
/// belongs to: one offered every key *press* (auto-repeat included, releases
/// never) **while the focused element is `owner` or inside it**, ahead of the
/// dismiss scan and of the backend's own key handling. `on_key` answers `true`
/// to consume the key — on rinch-web that also `preventDefault`s it, so a
/// consumed ArrowDown does not scroll the page.
///
/// This is for a popup that owns the keyboard **while it is open** (issue
/// #434, the `Select` option list, whose focus stays on its trigger). Push it
/// when the popup opens and drop the handle when it closes (and on unmount); an
/// entry is never offered a key while focus is outside `owner`, so a key typed
/// into another field goes to that field.
///
/// `on_focus_leave` is called when focus moves and is no longer inside
/// `owner` — see [`notify_focus_moved`] — and when the window loses the
/// keyboard, wherever the focus is — see [`notify_window_blurred`] (#1171). A
/// popup that should close when focus leaves it (a listbox) closes there; pass
/// `|| {}` for one that should not.
///
/// **A press on the popup's own plain content is not a leave** (#3996). A press
/// on a label, on padding or on a disabled control focuses nothing, so
/// [`NodeHandle::active_element`] answers `None` after it. If the pressed
/// element is inside `owner`, the entry goes on as if the focus were: it is
/// offered the keys, and `on_focus_leave` waits for a press or a focus outside.
/// The popup needs no attribute for it. A focusable element **around** the
/// popup does take the focus of such a press, and that is a leave.
///
/// For a widget that is always there and acts on its focused element (a tree, a
/// grid) use [`push_widget_key_handler`].
///
/// It is offered Escape like any key; a popup whose Escape is a dismiss entry
/// should decline it and let the dismiss scan run.
///
/// Document, owner-scope and liveness rules are exactly
/// [`push_dismiss_handler`]'s; the document is `owner`'s.
///
/// [`notify_focus_moved`]: super::notify_focus_moved
/// [`notify_window_blurred`]: super::notify_window_blurred
/// [`push_dismiss_handler`]: super::push_dismiss_handler
pub fn push_key_handler(
    owner: &NodeHandle,
    on_key: impl Fn(&super::KeyEventData) -> bool + 'static,
    on_focus_leave: impl Fn() + 'static,
) -> DismissHandle {
    push_keys(
        owner,
        Rc::new(on_key),
        Rc::new(on_focus_leave),
        KeysKind::Popup,
    )
}

/// [`push_key_handler`] for a **widget** rather than a popup: one whose keys act
/// on its focused element. Only the focus counts, so a press on the widget's
/// own plain content, which leaves nothing focused, is a leave (#3996).
pub fn push_widget_key_handler(
    owner: &NodeHandle,
    on_key: impl Fn(&super::KeyEventData) -> bool + 'static,
    on_focus_leave: impl Fn() + 'static,
) -> DismissHandle {
    push_keys(
        owner,
        Rc::new(on_key),
        Rc::new(on_focus_leave),
        KeysKind::Widget,
    )
}

fn push_keys(
    owner: &NodeHandle,
    on_key: KeyFn,
    on_focus_leave: LeaveFn,
    kind: KeysKind,
) -> DismissHandle {
    push(
        owner.doc_key(),
        Some(owner.clone()),
        Handler::Keys {
            owner: owner.clone(),
            on_key,
            on_focus_leave,
            kind,
        },
    )
}

/// Push a key handler for an open popup that owns the keyboard **wherever the
/// focus is**: a menu, which a right press opens with no focus inside it
/// (issue #3090). [`push_key_handler`]'s stage, stack and lifetime rules, with
/// these differences:
///
/// - it is offered a press whatever is focused, in another rinch root of the
///   page too ([`NodeHandle::keyboard_holder`] says what). A registered widget or a
///   render surface that has the keyboard inside `root` is asked first; what a
///   text field or an editor does with a key is a default action, so the
///   handler must itself leave a focused one its keys;
/// - it is not offered a key an input method is composing with;
/// - it answers a [`PopupKeyAnswer`], so it can claim a key and leave its
///   effect to the default action;
/// - it has no focus-leave callback (push a [`push_key_handler`] entry for
///   that).
///
/// `root` is the popup's root: it names the document and orders the entry by
/// the DOM, an entry inside another's root first (#803). Push it at open and
/// drop the handle at close and on unmount. Leave Escape to a dismiss entry
/// ([`push_dismiss_handler_within`]), as with [`push_key_handler`].
///
/// [`push_dismiss_handler_within`]: super::push_dismiss_handler_within
pub fn push_popup_key_handler(
    root: &NodeHandle,
    on_key: impl Fn(PopupKeyPress<'_>) -> PopupKeyAnswer + 'static,
) -> DismissHandle {
    push(
        root.doc_key(),
        Some(root.clone()),
        Handler::Popup {
            root: root.clone(),
            on_key: Rc::new(on_key),
            opened_by: super::app_key::last_fresh_key_press(),
        },
    )
}
