//! The event thread's half of the native menus: muda's objects, built from a
//! [`MenuPlan`] and kept by key (#3893, stage E3).
//!
//! Everything here runs on the event thread (`shell::event_host`), and nothing
//! here holds app code: a click leaves as the item's id, and a check mark
//! arrives as a command.

use super::plan::{MenuPlan, PlanEntry, PlanItem};
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::ManuallyDrop;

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
    /// let in messages that come back here.
    static MENUS: Table = Table::default();
}

/// Not dropped with the thread. An app's Quit item may call
/// `std::process::exit`, which on Windows runs the thread-local destructors:
/// dropping an attached bar there resizes the window, and the message reaches
/// window procedures whose own thread-locals have gone. Only [`remove`] drops
/// a menu.
type Table = ManuallyDrop<RefCell<HashMap<MenuKey, Hosted>>>;

const _: () = assert!(!std::mem::needs_drop::<Table>());

/// Build `plan` and keep it as `key`.
pub(super) fn build(key: MenuKey, plan: MenuPlan) {
    let mut checks = HashMap::new();
    let menu = muda::Menu::new();
    for entry in plan.entries {
        let _ = menu.append(&*build_entry(entry, &mut checks));
    }
    MENUS.with(|menus| menus.borrow_mut().insert(key, Hosted { menu, checks }));
}

/// Keep a menu the app built with muda itself, which moves its own marks.
pub(super) fn adopt(key: MenuKey, menu: muda::Menu) {
    let checks = HashMap::new();
    MENUS.with(|menus| menus.borrow_mut().insert(key, Hosted { menu, checks }));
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
    let check = MENUS.with(|menus| menus.borrow().get(&key)?.checks.get(id).cloned());
    if let Some(check) = check {
        check.set_checked(on);
    }
}

/// Let go of `key`. A tray that shows the menu holds it until it has the next.
pub(super) fn remove(key: MenuKey) {
    let removed = MENUS.with(|menus| menus.borrow_mut().remove(&key));
    // Outside the borrow: the last handle destroys the menu, a call into the OS.
    drop(removed);
}

/// muda's menu for `key`, for what shows it.
#[cfg_attr(
    all(freedesktop, not(test)),
    allow(dead_code, reason = "Linux shows no native menu")
)]
pub(crate) fn menu(key: MenuKey) -> Option<muda::Menu> {
    MENUS.with(|menus| menus.borrow().get(&key).map(|hosted| hosted.menu.clone()))
}
