//! Unified menu system for native window menus, the in-app DOM menu bar, and
//! system tray context menus.
//!
//! Provides `Menu` and `MenuItem` builder types that work with native menu
//! bars (via `muda`), the DOM menu bar (`render_with_menu_bar`) and tray
//! context menus (via `tray-icon`). Callbacks are `Rc<dyn Fn()>` — no
//! `Send`/`Sync` burden on users. The runtime wires push-based event delivery
//! so callbacks always run on the main thread.
//!
//! # What is platform-independent, and why
//!
//! Everything an app *declares* — `Menu`, `MenuItem`, shortcuts as plain
//! strings, `on_click`, `enabled`, separators, submenus — and everything that
//! *renders* a menu out of DOM nodes (`render_with_menu_bar`,
//! `render_menu_bar_standalone`) builds with `default-features = false`: no
//! `muda`, no `winit`, no windowing at all. That is what lets a `rinch-web` app
//! declare the same menus as its desktop build and get the same bar in the
//! browser (`rinch_web::mount_with_menu_bar`).
//!
//! Behind `#[cfg(feature = "native-menus")]` sit only the pieces that need a
//! native toolkit: the plans of the native menus (`plan`, which
//! `build_native_menu_bar` and `build_native_menu` send to the event thread),
//! the muda objects built from them there (`host`), the accelerator
//! conversion, the muda event handler and window attachment. On Linux and the
//! BSDs muda links GTK 3, so a build without `native-menus`
//! (`windowing` alone, #2435) does not; its window's [`Menu`](crate::menu::Menu) is the DOM bar on every platform, with its
//! chords armed through
//! [`register_menu_shortcuts`](crate::menu::register_menu_shortcuts) as on
//! the web, and its `NativeMenuBar` is a type with no values.
//! Behind `#[cfg(feature = "windowing")]` sits
//! `match_shortcut`, which takes a `winit::keyboard::KeyCode`. Chord matching
//! itself is not desktop-only — it lives in `match_shortcut_code`, keyed by
//! the W3C `KeyboardEvent.code` name that both winit's `KeyCode` variants and a
//! browser keydown are named after.
//!
//! # Lifetime
//!
//! A menu callback belongs to the component that *created* it — the scope that
//! was rendering when `MenuItem::on_click` was called, which is where the
//! closure captured its `Signal`s. Once that component unmounts its signals are
//! freed, and a read of a freed signal panics (issue #183, #141 PR4), so the
//! callback stops being dispatched. It also runs *inside* that owner, so a
//! `Signal` it creates belongs to the menu's component rather than to whatever
//! the event loop happened to be doing, and under the document and in the
//! context root that were current there (issue #1032, the item's
//! `callback_frame`), so what it registers or reads is its maker's, wherever
//! it is fired.
//!
//! Every path that can fire an item applies that rule through one function,
//! `invoke_menu_callback`: the registry (`dispatch_menu_event`, which muda, ksni
//! and `match_shortcut_code` all route through) and the DOM menu bar, which
//! renders items straight out of the `Menu` and holds the `Rc<dyn Fn()>`
//! itself rather than a registry id.
//!
//! Ownership is recorded per **item**, not per menu build. One `Menu` may be
//! assembled from items contributed by several components — and the build
//! itself commonly happens somewhere else entirely (`main`, a tray builder) — so
//! a per-build owner would both silence live items and, worse, keep an unmounted
//! component's item armed.
//!
//! Neither direction of that error is the cheap one, so it is worth being exact.
//! Under-attributing restores the #141 panic. Over-attributing is *not* merely
//! "drops a click": both prune paths **remove** the entry from the map — and the
//! chord path deletes its chords — so an item wrongly judged dead is disabled
//! permanently, until something rebuilds the menu. The owner therefore has to be
//! the item's own, not an approximation in either direction.
//!
//! Registering with **no ambient owner** — from `main`, from startup code,
//! before the event loop — records no owner and keeps app lifetime, unchanged.
//! That is how every in-tree menu is built.
//!
//! **Removal is a separate question from invocation, and it is deliberately not
//! tied to any scope.** The owner check above already makes a dead callback
//! inert the moment its component unmounts; what is left is reclaiming the
//! memory, and that is `MenuRegistration`'s job — an RAII token holding the
//! ids one build registered, released when whoever owns that build replaces or
//! drops it. The registry was otherwise append-only: nothing removed an entry,
//! ever, so a menu rebuilt at runtime accumulated — and the ksni tray path mints
//! a fresh `ksni-{N}` id for every item on every build, so it could never even
//! overwrite. A dead entry lingers until the next rebuild or until the token
//! drops, and fires nothing in the meantime.
//!
//! Hanging removal on `on_cleanup` as well — reclaiming an id when the scope
//! that *built* the menu is disposed — was tried, and is wrong twice over. It
//! reclaims by the **building** scope while the menu is still on screen and its
//! token still alive, so a component that assembles a menu out of items
//! contributed by others silences all of them, permanently, when it unmounts
//! (`a_builder_unmounting_does_not_kill_another_components_live_item`). And it
//! is unbounded on exactly the shape this module advertises: a callback runs
//! inside its owner, so a callback that rebuilds its own menu registers with
//! that owner ambient, appending one boxed cleanup plus one pinning `Weak` per
//! item per rebuild for the life of the component. `rinch_core::reactive`'s
//! scoped-registry docs say so directly: a registry written repeatedly from a
//! live component "must instead carry an `Owner` beside the callback and check
//! `is_alive` at dispatch" — which is what this module does.
//!
//! # Example
//!
//! ```ignore
//! use rinch::menu::{Menu, MenuItem};
//!
//! let file_menu = Menu::new()
//!     .item(MenuItem::new("New").shortcut("Ctrl+N").on_click(|| println!("New!")))
//!     .separator()
//!     .item(MenuItem::new("Quit").on_click(|| std::process::exit(0)));
//!
//! // For native menu bar:
//! App::new(app)
//!     .title("My App")
//!     .size(800, 600)
//!     .menu(vec![("File", file_menu)])
//!     .run();
//!
//! // For the browser, from the same `Menu` values:
//! rinch_web::mount_with_menu_bar(theme, vec![("File", file_menu)], app);
//!
//! // For tray context menu:
//! TrayIconBuilder::new().with_menu(menu).build()?;
//! ```

// Compiled on every target, not just Linux: the DOM menu bar it renders is the
// menu bar a `rinch-web` app gets in the browser, where there is no native one
// to fall back to either. See [`render_with_menu_bar`].
pub(crate) mod app_menu_bar;

pub use app_menu_bar::{MENU_BAR_HEIGHT, render_menu_bar_standalone, render_with_menu_bar};

#[cfg(feature = "native-menus")]
use muda::accelerator::Accelerator;
use rinch_core::CallbackFrame;
use rinch_core::reactive::{Owner, current_owner, unowned};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::marker::PhantomData;
use std::rc::Rc;
#[cfg(feature = "native-menus")]
use std::str::FromStr;
#[cfg(feature = "windowing")]
use winit::keyboard::KeyCode;

#[cfg(feature = "native-menus")]
pub(crate) mod host;
mod matching;
#[cfg(feature = "windowing")]
mod native;
#[cfg(feature = "native-menus")]
mod plan;
mod registration;
mod registry;
mod shortcut;
#[cfg(test)]
mod tests;

pub use matching::*;
#[cfg(feature = "windowing")]
pub(crate) use native::*;
pub use registration::*;
pub(crate) use registry::*;
pub(crate) use shortcut::*;

// ── Public API ──────────────────────────────────────────────────────────────

/// A menu containing items, separators, and submenus.
///
/// Used for both native window menu bars and tray context menus.
#[derive(Clone)]
pub struct Menu {
    entries: Vec<MenuEntryInner>,
}

/// A single menu item with optional shortcut and callback.
#[derive(Clone)]
pub struct MenuItem {
    label: String,
    shortcut: Option<String>,
    enabled: bool,
    callback: Option<Rc<dyn Fn()>>,
    /// The scope that was rendering when [`on_click`](MenuItem::on_click) was
    /// called, if any.
    ///
    /// Captured *there* rather than where the menu is built, because that is
    /// where the closure captured its `Signal`s — see the [module docs](self).
    /// `None` means the item was created outside any render and has app
    /// lifetime. `Owner` is a `Weak`, so this keeps nothing alive.
    callback_owner: Option<Owner>,
    /// The document and context root current where the callback was made,
    /// captured beside [`callback_owner`](Self::callback_owner) and entered
    /// around every activation (issue #1032): a native click, a chord, a tray
    /// click or a DOM bar click arrives outside any dispatch or inside another
    /// document's, and the callback is still its maker's code.
    callback_frame: CallbackFrame,
    /// A checkbox or radio item's state, if this is one (issue #1520).
    toggle: Option<Toggle>,
}

/// Whether a toggle item is a checkbox or one option of a radio group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToggleKind {
    /// [`MenuItem::checkbox`]: activating it flips its own state.
    Check,
    /// [`MenuItem::radio`]: activating it selects it within its group. `group`
    /// tells adjacent radio items apart from each other's groups (the group
    /// signal's slot id and generation, so a freed group's options never merge
    /// with a group that reused its slot); backends that draw a group as one
    /// widget (ksni's `RadioGroup`) gather a run of adjacent items with one
    /// `group`.
    Radio { group: (u32, u32) },
}

/// The state of a checkbox or radio [`MenuItem`].
///
/// Type-erased over the signal it reads, so every backend handles one shape:
/// `is_on` reads the state (tracked, so a backend can watch it from an effect;
/// `None` once the signal is freed) and `activate` is what a click does to it.
#[derive(Clone)]
pub(crate) struct Toggle {
    pub(crate) kind: ToggleKind,
    pub(crate) is_on: Rc<dyn Fn() -> Option<bool>>,
    pub(crate) activate: Rc<dyn Fn()>,
}

#[derive(Clone)]
enum MenuEntryInner {
    Item(MenuItem),
    Separator,
    Submenu { label: String, menu: Menu },
}

/// Read-only view of a menu entry.
pub enum MenuEntryRef<'a> {
    Item {
        label: &'a str,
        shortcut: Option<&'a str>,
        enabled: bool,
        callback: Option<&'a Rc<dyn Fn()>>,
    },
    Separator,
    Submenu {
        label: &'a str,
        menu: &'a Menu,
    },
}

impl MenuItem {
    /// Create a new menu item with the given label.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            shortcut: None,
            enabled: true,
            callback: None,
            callback_owner: None,
            callback_frame: CallbackFrame::default(),
            toggle: None,
        }
    }

    /// A **checkbox** item whose checked state is `checked` (issue #1520).
    ///
    /// The signal *is* the state, in both directions: activating the item (a
    /// click, its shortcut, a tray menu) flips it before any
    /// [`on_click`](MenuItem::on_click) callback runs, so the callback reads the
    /// new value; and writing it from anywhere (`checked.set(true)`) moves the
    /// check mark in every menu built from this item — the native window bar,
    /// a tray menu, the DOM menu bar. Read it back with `checked.get()`.
    ///
    /// The item belongs to the component rendering here, like an `on_click`
    /// callback (see the [module docs](self)): once that component unmounts
    /// and frees the signal, the item stops toggling it.
    pub fn checkbox(label: impl Into<String>, checked: rinch_core::reactive::Signal<bool>) -> Self {
        let mut item = Self::new(label);
        item.callback_owner = current_owner();
        item.callback_frame = CallbackFrame::current();
        item.toggle = Some(Toggle {
            kind: ToggleKind::Check,
            is_on: Rc::new(move || checked.try_get()),
            activate: Rc::new(move || {
                if let Some(on) = rinch_core::reactive::untracked(|| checked.try_get()) {
                    checked.set(!on);
                }
            }),
        });
        item
    }

    /// One option of a **radio group**: checked while `selected` holds `value`
    /// (issue #1520).
    ///
    /// Every item built over the same `selected` signal is one group, and at
    /// most one of them is checked. Activating an item writes its `value` to
    /// `selected` before any [`on_click`](MenuItem::on_click) callback runs;
    /// writing `selected` from anywhere moves the mark. Activating the option
    /// that is already selected leaves it selected. Keep a group's items next to
    /// each other in one menu: the Linux tray draws a run of adjacent options of
    /// one group as a single radio group.
    pub fn radio<T: Clone + PartialEq + 'static>(
        label: impl Into<String>,
        selected: rinch_core::reactive::Signal<T>,
        value: T,
    ) -> Self {
        let mut item = Self::new(label);
        item.callback_owner = current_owner();
        item.callback_frame = CallbackFrame::current();
        let mine = value.clone();
        item.toggle = Some(Toggle {
            kind: ToggleKind::Radio {
                group: selected.identity(),
            },
            is_on: Rc::new(move || selected.try_with(|v| *v == mine)),
            activate: Rc::new(move || {
                if selected.is_alive() {
                    selected.set(value.clone());
                }
            }),
        });
        item
    }

    /// What activating this item runs: the toggle's state change, then the
    /// [`on_click`](MenuItem::on_click) callback. `None` when it does neither.
    pub(crate) fn activation(&self) -> Option<Rc<dyn Fn()>> {
        match (&self.toggle, &self.callback) {
            (None, None) => None,
            (None, Some(cb)) => Some(Rc::clone(cb)),
            (Some(t), cb) => {
                let toggle = Rc::clone(&t.activate);
                let cb = cb.clone();
                Some(Rc::new(move || {
                    toggle();
                    if let Some(cb) = &cb {
                        cb();
                    }
                }))
            }
        }
    }

    /// Whether this item is checked now, read without subscribing anything.
    /// `None` for an item that is not a checkbox or radio item.
    pub(crate) fn checked_now(&self) -> Option<bool> {
        let t = self.toggle.as_ref()?;
        Some(rinch_core::reactive::untracked(|| (t.is_on)()).unwrap_or(false))
    }

    /// Set the keyboard shortcut (e.g., `"Ctrl+N"`, `"Cmd+Shift+S"`).
    pub fn shortcut(mut self, s: impl Into<String>) -> Self {
        self.shortcut = Some(s.into());
        self
    }

    /// Set whether this item is enabled.
    pub fn enabled(mut self, e: bool) -> Self {
        self.enabled = e;
        self
    }

    /// Set the callback invoked when this item is activated.
    ///
    /// The callback belongs to the component that is rendering *here*, where the
    /// closure captured whatever it captured; once that component unmounts the
    /// item stops firing. Called outside any render — from `main`, as every
    /// in-tree menu does — it keeps app lifetime. See the [module docs](self).
    pub fn on_click(mut self, cb: impl Fn() + 'static) -> Self {
        self.callback = Some(Rc::new(cb));
        self.callback_owner = current_owner();
        self.callback_frame = CallbackFrame::current();
        self
    }

    /// Whether this is a checkbox or radio item, and if so whether it is
    /// checked now. `None` for a plain item.
    ///
    /// Reads the item's signal untracked; to react to changes, read the signal
    /// you built the item with.
    pub fn checked(&self) -> Option<bool> {
        self.checked_now()
    }
}

impl Menu {
    /// Create a new empty menu.
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Add a menu item.
    pub fn item(mut self, item: MenuItem) -> Self {
        self.entries.push(MenuEntryInner::Item(item));
        self
    }

    /// Add a separator line.
    pub fn separator(mut self) -> Self {
        self.entries.push(MenuEntryInner::Separator);
        self
    }

    /// Add a submenu.
    pub fn submenu(mut self, label: impl Into<String>, menu: Menu) -> Self {
        self.entries.push(MenuEntryInner::Submenu {
            label: label.into(),
            menu,
        });
        self
    }
}

impl Menu {
    /// Iterate over entries as read-only references.
    pub fn iter_entries(&self) -> impl Iterator<Item = MenuEntryRef<'_>> {
        self.entries.iter().map(|entry| match entry {
            MenuEntryInner::Item(item) => MenuEntryRef::Item {
                label: &item.label,
                shortcut: item.shortcut.as_deref(),
                enabled: item.enabled,
                callback: item.callback.as_ref(),
            },
            MenuEntryInner::Separator => MenuEntryRef::Separator,
            MenuEntryInner::Submenu { label, menu } => MenuEntryRef::Submenu { label, menu },
        })
    }
}

impl Default for Menu {
    fn default() -> Self {
        Self::new()
    }
}

/// Decomposed menu entry for consumption by platform backends (e.g., ksni on Linux).
#[cfg(all(feature = "system-tray", freedesktop))]
pub(crate) enum MenuEntryKind {
    Item {
        label: String,
        enabled: bool,
        callback: Option<Rc<dyn Fn()>>,
        /// Carried through so the tray backend registers the item under the
        /// scope that created its callback, not the one that built the tray.
        callback_owner: Option<Owner>,
        /// And the frame it was made in (issue #1032).
        callback_frame: CallbackFrame,
        /// A checkbox or radio item's state.
        toggle: Option<Toggle>,
    },
    Separator,
    Submenu {
        label: String,
        menu: Menu,
    },
}

#[cfg(all(feature = "system-tray", freedesktop))]
impl Menu {
    /// Consume the menu and return its entries for platform-specific conversion.
    pub(crate) fn take_entries(self) -> Vec<MenuEntryKind> {
        self.entries
            .into_iter()
            .map(|entry| match entry {
                MenuEntryInner::Item(item) => MenuEntryKind::Item {
                    callback: item.activation(),
                    label: item.label,
                    enabled: item.enabled,
                    callback_owner: item.callback_owner,
                    callback_frame: item.callback_frame,
                    toggle: item.toggle,
                },
                MenuEntryInner::Separator => MenuEntryKind::Separator,
                MenuEntryInner::Submenu { label, menu } => MenuEntryKind::Submenu { label, menu },
            })
            .collect()
    }
}
