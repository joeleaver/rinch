//! A native menu as plain data: what the interface sends to the event thread
//! (#3893, stage E3 of `docs/design/interface-threads.md`).
//!
//! A [`Menu`] holds the app's callbacks and signals, which belong to the
//! interface thread; muda's objects belong to the event thread. A [`MenuPlan`]
//! is what crosses: labels, accelerators, marks and an id per item. The
//! callbacks stay behind in a [`MenuRegistration`], under the same ids, which
//! is how a click ([`install_menu_event_handler`]) finds its way back. The
//! event thread's half is [`super::host`].

use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

/// The entries of a native menu, or of a menu bar (whose entries are its
/// submenus).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MenuPlan {
    pub(super) entries: Vec<PlanEntry>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum PlanEntry {
    Item(PlanItem),
    Separator,
    Submenu { label: String, menu: MenuPlan },
}

/// One item to build.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PlanItem {
    /// What a click on it reports: a [`next_native_id`], which names the
    /// callback in the interface's registry.
    pub(super) id: String,
    pub(super) label: String,
    pub(super) enabled: bool,
    pub(super) accelerator: Option<Accelerator>,
    /// The mark of a checkbox or radio item, `None` for a plain one.
    pub(super) checked: Option<bool>,
}

/// A checkbox or radio item whose mark follows a signal: what the interface
/// keeps of it.
pub(super) struct PlannedMark {
    pub(super) id: String,
    /// The mark the plan was made with.
    pub(super) checked: bool,
    pub(super) is_on: Rc<dyn Fn() -> Option<bool>>,
}

/// A plan, and what the interface keeps of the menu it describes.
#[derive(Default)]
pub(super) struct Planned {
    pub(super) plan: MenuPlan,
    /// Holds the ids of the plan's items in the registry.
    pub(super) registration: MenuRegistration,
    pub(super) marks: Vec<PlannedMark>,
}

/// An id for a native item that no other item of this process has or had.
///
/// Never reused, so a click on an item that has just been removed finds
/// nothing. One counter for all threads, since muda reports every click in the
/// process to one handler; and a prefix of its own, so it is never the id of
/// an item the app made with muda itself.
fn next_native_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!("rinch-menu-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

impl Planned {
    /// Plan the menu bar of a window: each pair is a top-level submenu.
    pub(super) fn bar(menus: Vec<(&str, Menu)>) -> Self {
        let mut this = Self::default();
        for (label, menu) in menus {
            // `true`: this bar is attached to the window
            // (`attach_menu_to_window`) on macOS and Windows, so the OS
            // already matches each item's accelerator — see `item`'s
            // `native_bar` (#1170, B).
            let menu = this.menu(menu, true);
            this.plan.entries.push(PlanEntry::Submenu {
                label: label.to_string(),
                menu,
            });
        }
        this
    }

    /// Plan a tray's context menu.
    #[cfg_attr(
        any(freedesktop, not(feature = "system-tray")),
        allow(
            dead_code,
            reason = "Linux's tray menus are ksni's; the tests plan them"
        )
    )]
    pub(super) fn tray(menu: Menu) -> Self {
        let mut this = Self::default();
        // `false`: a tray context menu is never attached to a window
        // (`attach_menu_to_window`), so its accelerators are shown only while
        // the menu is open and are not the OS-wide interception a window menu
        // bar's are — rinch's own chord matching is the only thing that fires
        // these from the keyboard (#1170, B).
        this.plan = this.menu(menu, false);
        this
    }

    fn menu(&mut self, menu: Menu, native_bar: bool) -> MenuPlan {
        let entries = menu
            .entries
            .into_iter()
            .map(|entry| match entry {
                MenuEntryInner::Item(item) => PlanEntry::Item(self.item(&item, native_bar)),
                MenuEntryInner::Separator => PlanEntry::Separator,
                MenuEntryInner::Submenu { label, menu } => PlanEntry::Submenu {
                    label,
                    menu: self.menu(menu, native_bar),
                },
            })
            .collect();
        MenuPlan { entries }
    }

    /// Plan a single item, and register its callback and shortcut.
    ///
    /// `native_bar` is issue #1170's "B": on macOS and Windows, a window menu bar
    /// is wired into the OS (`attach_menu_to_window` calls `init_for_nsapp` /
    /// `init_for_hwnd`), so the OS itself resolves and matches each item's
    /// `Accelerator` against the live keyboard layout before winit ever sees the
    /// key — matching muda's own accelerator through rinch's chord registry too
    /// would risk firing the callback twice for one keystroke on those platforms.
    ///
    /// This item is tagged `native_bar` either way and **always** gets a
    /// [`MENU_SHORTCUTS`] entry — the skip is decided later, at match time, by
    /// [`skips_rinch_chord`] reading [`native_accelerator_attached`] (review of
    /// #1304: deciding it here from `target_os` alone would leave the chord
    /// unreachable by *either* path whenever the attach itself did not actually
    /// succeed — a non-Win32 window handle, a failed `init_for_hwnd`, a
    /// borderless window whose chrome is the DOM bar instead). So a `native_bar`
    /// item's chord fires through rinch's own registry right up until
    /// `attach_menu_to_window` records a real success, and is silent only from
    /// that point on — never unconditionally. Linux has no such integration
    /// (`attach_menu_to_window` is a no-op there — see the module's
    /// platform-attachment section) and never marks the flag, so its window bar,
    /// every tray menu item (`native_bar: false` — a tray's accelerator is shown
    /// only while the menu is open, not an OS-wide interception) and the DOM
    /// menu bar ([`register_menu_shortcuts_into`], unaffected by this parameter)
    /// all keep matching through the registry exactly as before #1170.
    fn item(&mut self, item: &MenuItem, native_bar: bool) -> PlanItem {
        // A window-bar chord a focused control could keep gets no native
        // accelerator: the OS would match it ahead of the control (#1284, #1291).
        // rinch's registry matches it instead, and the label carries the key.
        let native_ok = !native_bar
            || item
                .shortcut
                .as_deref()
                .and_then(parse_shortcut_for_matching)
                .is_none_or(|p| native_accelerator_allowed(p.ctrl_or_cmd, p.alt, p.code));
        let accelerator = if native_ok {
            item.shortcut.as_ref().and_then(|s| parse_shortcut(s))
        } else {
            None
        };
        let label = native_item_label(
            &item.label,
            (!native_ok).then_some(item.shortcut.as_deref()).flatten(),
        );
        let id = next_native_id();
        // A checkbox or radio item is a muda `CheckMenuItem` (muda has no radio
        // item; a radio option is a check item whose mark the group's signal
        // moves).
        let checked = item.toggle.as_ref().map(|toggle| {
            let checked = item.checked_now().unwrap_or(false);
            self.marks.push(PlannedMark {
                id: id.clone(),
                checked,
                is_on: Rc::clone(&toggle.is_on),
            });
            checked
        });
        let planned = PlanItem {
            id,
            label,
            enabled: item.enabled,
            accelerator,
            checked,
        };

        // A disabled item fires nothing. muda will not emit a `MenuEvent` for
        // one, and the in-app menu bar already skips its click handler — but
        // registering its chord anyway let `match_shortcut` run the callback the
        // greyed-out item refuses to run, *and* swallow the keystroke on the way.
        if !item.enabled {
            return planned;
        }

        // Register callback, owned by the scope that created it rather than by
        // whoever is building this menu.
        if let Some(cb) = item.activation() {
            self.registration.register_callback(
                &planned.id,
                cb,
                item.callback_owner.clone(),
                item.callback_frame,
            );
        }

        // Register the shortcut unconditionally; whether it ever matches is
        // decided at dispatch time by `skips_rinch_chord` — see this function's
        // doc.
        if let Some(shortcut_str) = &item.shortcut {
            self.registration.register_shortcut_native_bar(
                shortcut_str,
                &planned.id,
                native_bar && native_ok,
            );
        }

        planned
    }
}

/// The text of a native menu item whose chord was kept off the OS
/// accelerator table ([`native_accelerator_allowed`]): on Windows the label,
/// a tab and the shortcut as written — the tab is how a Win32 menu right-aligns
/// an accelerator's text, which is what muda writes for one it installs. macOS
/// has no such column without a key equivalent, so the label stays bare there
/// (and on Linux, whose window bar is never shown natively).
pub(in crate::menu) fn native_item_label(label: &str, unbound_shortcut: Option<&str>) -> String {
    native_item_label_for(cfg!(target_os = "windows"), label, unbound_shortcut)
}

pub(in crate::menu) fn native_item_label_for(
    windows: bool,
    label: &str,
    unbound_shortcut: Option<&str>,
) -> String {
    match unbound_shortcut {
        Some(shortcut) if windows => format!("{label}\t{shortcut}"),
        _ => label.to_string(),
    }
}
