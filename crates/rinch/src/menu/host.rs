//! The event thread's half of the native menus: muda's objects, built from a
//! [`MenuPlan`] and kept by key (#3893, stage E3).
//!
//! Everything here runs on the event thread (`shell::event_host`), and nothing
//! here holds app code: a click leaves as the item's id, and a check mark
//! arrives as a command.

use super::plan::{MenuPlan, PlanEntry, PlanItem};
use std::cell::RefCell;
use std::collections::HashMap;

/// Names a menu in the event thread's table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct MenuKey(pub(super) u64);

/// A menu the event thread holds.
struct Hosted {
    menu: muda::Menu,
    /// Its checkbox and radio items, by id.
    checks: HashMap<String, muda::CheckMenuItem>,
}

thread_local! {
    /// No call into muda is made while this is borrowed: on Windows one can
    /// let in messages that come back here. `try_with` where a menu can go at
    /// the thread's end, after the table.
    static MENUS: RefCell<HashMap<MenuKey, Hosted>> = RefCell::new(HashMap::new());
}

/// Build `plan` and keep it as `key`.
pub(super) fn build(key: MenuKey, plan: MenuPlan) {
    let mut checks = HashMap::new();
    let menu = muda::Menu::new();
    for entry in plan.entries {
        let _ = menu.append(&*build_entry(entry, &mut checks));
    }
    MENUS.with_borrow_mut(|menus| menus.insert(key, Hosted { menu, checks }));
}

/// Keep a menu the app built with muda itself, which moves its own marks.
pub(super) fn adopt(key: MenuKey, menu: muda::Menu) {
    let checks = HashMap::new();
    MENUS.with_borrow_mut(|menus| menus.insert(key, Hosted { menu, checks }));
}

fn build_entry(
    entry: PlanEntry,
    checks: &mut HashMap<String, muda::CheckMenuItem>,
) -> Box<dyn muda::IsMenuItem> {
    match entry {
        PlanEntry::Item(item) => build_item(item, checks),
        PlanEntry::Separator => Box::new(muda::PredefinedMenuItem::separator()),
        PlanEntry::Submenu { label, menu } => {
            let submenu = muda::Submenu::new(label, true);
            for entry in menu.entries {
                let _ = submenu.append(&*build_entry(entry, checks));
            }
            Box::new(submenu)
        }
    }
}

fn build_item(
    item: PlanItem,
    checks: &mut HashMap<String, muda::CheckMenuItem>,
) -> Box<dyn muda::IsMenuItem> {
    let PlanItem {
        id,
        label,
        enabled,
        accelerator,
        checked,
    } = item;
    match checked {
        Some(checked) => {
            let check =
                muda::CheckMenuItem::with_id(id.as_str(), label, enabled, checked, accelerator);
            checks.insert(id, check.clone());
            Box::new(check)
        }
        None => Box::new(muda::MenuItem::with_id(id, label, enabled, accelerator)),
    }
}

/// Mark item `id` of `key` as `on` says. Nothing for a menu that is gone.
pub(super) fn set_checked(key: MenuKey, id: &str, on: bool) {
    let check = MENUS.with_borrow(|menus| menus.get(&key)?.checks.get(id).cloned());
    if let Some(check) = check {
        check.set_checked(on);
    }
}

/// Let go of `key`. A tray that shows the menu holds it until it has the next.
pub(super) fn remove(key: MenuKey) {
    let removed = MENUS.try_with(|menus| menus.try_borrow_mut().ok()?.remove(&key));
    // Outside the borrow: the last handle destroys the menu, a call into the OS.
    drop(removed);
}

/// muda's menu for `key`, for what shows it.
#[cfg_attr(
    all(freedesktop, not(test)),
    allow(dead_code, reason = "Linux shows no native menu")
)]
pub(crate) fn menu(key: MenuKey) -> Option<muda::Menu> {
    MENUS.with_borrow(|menus| menus.get(&key).map(|hosted| hosted.menu.clone()))
}
