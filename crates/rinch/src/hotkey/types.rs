//! The public types of global hotkeys: events, bindings, backends, permissions, errors and specs.

use super::*;

/// Whether a hotkey went down or came up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HotkeyState {
    /// The hotkey was pressed. Auto-repeat does not press it again.
    Pressed,
    /// The hotkey was released.
    Released,
}

/// A hotkey event, delivered on the main thread.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct HotkeyEvent {
    /// Pressed or released.
    pub state: HotkeyState,
    /// The binding's id ([`HotkeySpec::id`]).
    pub id: String,
    /// On a `Released`: another key went down while the hotkey was held —
    /// `Right Ctrl` then `C` for a `"RightCtrl"` binding. A modifier-only
    /// binding is pressed the moment its modifier goes down, before anyone
    /// can know a chord will follow; a hold-to-talk app uses the press as is,
    /// and a toggle app ignores a release with `chorded` set (the user was
    /// typing Ctrl+C, not asking for the hotkey). Always `false` on a
    /// `Pressed`, and on the backends that cannot see other keys (the Wayland
    /// portal, macOS Carbon chords).
    pub chorded: bool,
}

/// What a hotkey is bound to now.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Binding {
    /// Bound to exactly this shortcut.
    Exact(Shortcut),
    /// The system chose the binding (the Wayland portal: the user approves or
    /// changes it in a system dialog). `description` is the system's own text
    /// for it (`"Ctrl+Alt+Space"`), when it gave one.
    SystemChosen {
        /// The system's description of the trigger, if any.
        description: Option<String>,
    },
    /// Waiting for the system (the portal dialog is open). A
    /// [`Hotkey::on_binding_change`] callback hears the outcome.
    Pending,
    /// The system declined it (the user dismissed the portal dialog). The
    /// hotkey fires nothing; [`Hotkey::rebind`] asks again.
    Declined,
}

/// Which mechanism delivers hotkeys in this process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Backend {
    /// `RegisterHotKey` + a `WH_KEYBOARD_LL` hook.
    Windows,
    /// Carbon hot keys, plus a `CGEventTap` for modifier-only / sided bindings.
    MacOs,
    /// `XGrabKey` + XInput2 raw key events.
    X11,
    /// The `org.freedesktop.portal.GlobalShortcuts` portal.
    WaylandPortal,
    /// None: [`register`] answers [`HotkeyError::Unsupported`].
    Unsupported,
}

/// Whether the bindings registered now need a permission the user has not
/// granted. Only the macOS event tap (modifier-only and sided bindings)
/// needs one: Input Monitoring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    /// Nothing registered needs a permission.
    NotNeeded,
    /// A registered binding needs one, and it is granted.
    Granted,
    /// A registered binding needs one, and it is missing: those bindings fire
    /// nothing until the user grants it ([`request_permission`]) and the app
    /// registers them again.
    Missing,
}

/// Why a hotkey could not be registered.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HotkeyError {
    /// The shortcut string does not parse.
    Parse(String),
    /// Another application — or this one — holds the shortcut.
    Conflict(String),
    /// Another hotkey of this app already has this id.
    DuplicateId(String),
    /// The binding needs a permission the user has not granted (macOS Input
    /// Monitoring).
    PermissionMissing,
    /// No backend on this platform or session, or this backend cannot express
    /// the binding.
    Unsupported(String),
    /// The platform refused for another reason.
    Platform(String),
}

impl fmt::Display for HotkeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HotkeyError::Parse(s) => write!(f, "invalid hotkey {s}"),
            HotkeyError::Conflict(s) => write!(f, "hotkey {s} is already taken"),
            HotkeyError::DuplicateId(s) => {
                write!(f, "a hotkey with id {s:?} is already registered")
            }
            HotkeyError::PermissionMissing => {
                f.write_str("global hotkeys need the Input Monitoring permission")
            }
            HotkeyError::Unsupported(s) => write!(f, "global hotkeys unsupported: {s}"),
            HotkeyError::Platform(s) => write!(f, "hotkey registration failed: {s}"),
        }
    }
}

impl std::error::Error for HotkeyError {}

/// What to register: a shortcut, plus the id and description a system
/// dialog shows (the Wayland portal lists them, and persists the user's
/// binding per app and id).
#[derive(Clone, Debug)]
pub struct HotkeySpec {
    pub(super) shortcut: Option<String>,
    pub(super) id: Option<String>,
    pub(super) description: Option<String>,
}

impl HotkeySpec {
    /// A spec for `shortcut`. On the portal it is the *preferred* trigger.
    pub fn new(shortcut: impl Into<String>) -> Self {
        HotkeySpec {
            shortcut: Some(shortcut.into()),
            id: None,
            description: None,
        }
    }

    /// A spec with no shortcut: the system chooses (the portal asks the user).
    /// Elsewhere it registers nothing and answers [`HotkeyError::Unsupported`].
    pub fn system_chosen(id: impl Into<String>) -> Self {
        HotkeySpec {
            shortcut: None,
            id: Some(id.into()),
            description: None,
        }
    }

    /// A stable id for the binding. Defaults to one derived from the
    /// shortcut. Give one explicitly when the shortcut can be rebound, so the
    /// portal keeps the user's choice across runs.
    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// What the hotkey does, in words, for a system dialog.
    pub fn description(mut self, d: impl Into<String>) -> Self {
        self.description = Some(d.into());
        self
    }
}

impl From<&str> for HotkeySpec {
    fn from(s: &str) -> Self {
        HotkeySpec::new(s)
    }
}

impl From<String> for HotkeySpec {
    fn from(s: String) -> Self {
        HotkeySpec::new(s)
    }
}

/// What a backend is told about a binding besides its shortcut.
#[derive(Clone, Debug)]
#[cfg_attr(not(freedesktop), allow(dead_code))] // the portal reads it
pub(crate) struct Meta {
    pub(crate) id: String,
    pub(crate) description: String,
}
