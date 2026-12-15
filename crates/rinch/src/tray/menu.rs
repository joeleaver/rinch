//! A [`Menu`] as ksni wants it, and its check marks kept in step (Linux).

use super::item::RinchKsniTray;
use super::update::KsniUpdater;
use crate::menu::Menu;
use std::rc::Rc;

/// A checkbox or radio entry's state, as the ksni side holds it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct KsniToggle {
    /// Which entry this is, for the check-mark updates
    /// ([`KsniPending::checks`](super::update::KsniPending::checks)). Unique across builds.
    pub(super) key: u64,
    /// `Some(group)` for a radio option, `None` for a checkbox.
    pub(super) radio_group: Option<(u32, u32)>,
    pub(super) checked: bool,
}
/// Stored menu entry for ksni with string ID for callback dispatch.
#[derive(Debug)]
pub(super) enum KsniMenuEntry {
    Item {
        label: String,
        enabled: bool,
        /// Menu ID string for dispatching via the thread-local callback registry.
        menu_id: Option<String>,
        /// A checkbox or radio item's state.
        toggle: Option<KsniToggle>,
    },
    Separator,
    Submenu {
        label: String,
        entries: Vec<KsniMenuEntry>,
    },
}
/// Counter for generating unique menu IDs on Linux (ksni doesn't use muda).
pub(super) static KSNI_MENU_COUNTER: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
/// What a toggle entry's watcher reads: its key and the item's state.
pub(super) type ToggleWatch = (u64, Rc<dyn Fn() -> Option<bool>>);
/// Convert a unified Menu into ksni entries, registering callbacks on the main thread.
///
/// Returns the [`MenuRegistration`](crate::menu::MenuRegistration) holding this
/// build's ids. Every build mints fresh ids from [`KSNI_MENU_COUNTER`], so a
/// rebuilt tray can never overwrite its own previous entries — without the token
/// the registry would grow by the item count on every rebuild, forever.
///
/// Also returns each checkbox and radio entry's state reader, which the caller
/// watches once it has somewhere to send changes ([`watch_ksni_toggles`]).
pub(super) fn convert_menu_to_ksni_entries(
    menu: Menu,
) -> (
    Vec<KsniMenuEntry>,
    crate::menu::MenuRegistration,
    Vec<ToggleWatch>,
) {
    let mut registration = crate::menu::MenuRegistration::default();
    let mut toggles = Vec::new();
    let entries = convert_menu_entries_inner(menu, &mut registration, &mut toggles);
    (entries, registration, toggles)
}
pub(super) fn next_ksni_id() -> u64 {
    KSNI_MENU_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}
pub(super) fn convert_menu_entries_inner(
    menu: Menu,
    registration: &mut crate::menu::MenuRegistration,
    toggles: &mut Vec<ToggleWatch>,
) -> Vec<KsniMenuEntry> {
    menu.take_entries()
        .into_iter()
        .map(|entry| match entry {
            crate::menu::MenuEntryKind::Item {
                label,
                enabled,
                callback,
                callback_owner,
                callback_frame,
                toggle,
            } => {
                // A disabled item fires nothing: ksni never activates one. Minting
                // an id and registering its callback anyway left a registry entry
                // that could never be dispatched, holding the closure's captures
                // alive for the life of the tray (#377) — the muda side returns
                // early in `build_muda_item` for the same reason.
                let callback = callback.filter(|_| enabled);
                let menu_id = callback.map(|cb| {
                    let id = format!("ksni-{}", next_ksni_id());
                    registration.register_callback(&id, cb, callback_owner, callback_frame);
                    id
                });
                // A toggle shows its state whether or not it is enabled.
                let toggle = toggle.map(|t| {
                    let key = next_ksni_id();
                    let checked = rinch_core::reactive::untracked(|| (t.is_on)()).unwrap_or(false);
                    toggles.push((key, t.is_on));
                    KsniToggle {
                        key,
                        radio_group: match t.kind {
                            crate::menu::ToggleKind::Check => None,
                            crate::menu::ToggleKind::Radio { group } => Some(group),
                        },
                        checked,
                    }
                });
                KsniMenuEntry::Item {
                    label,
                    enabled,
                    menu_id,
                    toggle,
                }
            }
            crate::menu::MenuEntryKind::Separator => KsniMenuEntry::Separator,
            crate::menu::MenuEntryKind::Submenu { label, menu } => KsniMenuEntry::Submenu {
                label,
                entries: convert_menu_entries_inner(menu, registration, toggles),
            },
        })
        .collect()
}

/// Make each toggle entry's mark follow its item's signal: a watcher, owned by
/// `registration`, that queues the new state on `updates` whenever it changes.
///
/// The watcher's first run only subscribes — the entries were built with the
/// state as it was then — so building a menu queues nothing.
pub(super) fn watch_ksni_toggles(
    registration: &mut crate::menu::MenuRegistration,
    toggles: Vec<ToggleWatch>,
    updates: &Rc<KsniUpdater>,
) {
    for (key, is_on) in toggles {
        let updates = Rc::downgrade(updates);
        let mut first = true;
        registration.watch(move || {
            let on = is_on();
            if std::mem::take(&mut first) {
                return;
            }
            if let (Some(on), Some(updates)) = (on, updates.upgrade()) {
                updates.push(|p| {
                    p.checks.insert(key, on);
                });
            }
        });
    }
}

/// A closure for a ksni item that dispatches `menu_id` on the main thread,
/// with the click's activation token as the input's (#3115).
pub(super) fn ksni_dispatch(menu_id: &Option<String>) -> Box<dyn Fn(&mut RinchKsniTray) + Send> {
    let id = menu_id.clone();
    Box::new(move |_this: &mut RinchKsniTray| {
        if let Some(id) = &id {
            let id = id.clone();
            let token = super::token::click_token();
            crate::shell::rinch_runtime::run_on_main_thread(move || {
                crate::input_token::with_input_token(token, || {
                    crate::menu::dispatch_menu_event(&id);
                });
            });
        }
    })
}
pub(super) fn build_ksni_menu(entries: &[KsniMenuEntry]) -> Vec<ksni::MenuItem<RinchKsniTray>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < entries.len() {
        match &entries[i] {
            // A run of adjacent options of one radio group is one ksni
            // `RadioGroup`: that is what draws them as radio buttons.
            KsniMenuEntry::Item {
                toggle:
                    Some(KsniToggle {
                        radio_group: Some(group),
                        ..
                    }),
                ..
            } => {
                let group = *group;
                let run: Vec<&KsniMenuEntry> = entries[i..]
                    .iter()
                    .take_while(|e| {
                        matches!(e, KsniMenuEntry::Item {
                            toggle: Some(KsniToggle { radio_group: Some(g), .. }),
                            ..
                        } if *g == group)
                    })
                    .collect();
                i += run.len();
                out.push(ksni_radio_group(&run));
            }
            KsniMenuEntry::Item {
                label,
                enabled,
                menu_id,
                toggle: Some(toggle),
            } => {
                out.push(ksni::MenuItem::Checkmark(ksni::menu::CheckmarkItem {
                    label: label.clone(),
                    enabled: *enabled,
                    checked: toggle.checked,
                    activate: ksni_dispatch(menu_id),
                    ..Default::default()
                }));
                i += 1;
            }
            KsniMenuEntry::Item {
                label,
                enabled,
                menu_id,
                toggle: None,
            } => {
                out.push(ksni::MenuItem::Standard(ksni::menu::StandardItem {
                    label: label.clone(),
                    enabled: *enabled,
                    activate: ksni_dispatch(menu_id),
                    ..Default::default()
                }));
                i += 1;
            }
            KsniMenuEntry::Separator => {
                out.push(ksni::MenuItem::Separator);
                i += 1;
            }
            KsniMenuEntry::Submenu { label, entries } => {
                out.push(ksni::MenuItem::SubMenu(ksni::menu::SubMenu {
                    label: label.clone(),
                    submenu: build_ksni_menu(entries),
                    ..Default::default()
                }));
                i += 1;
            }
        }
    }
    out
}

/// One ksni `RadioGroup` from a run of adjacent radio entries of one group.
pub(super) fn ksni_radio_group(run: &[&KsniMenuEntry]) -> ksni::MenuItem<RinchKsniTray> {
    let mut options = Vec::new();
    let mut ids = Vec::new();
    // No option selected (the signal holds a value none of them has) is an
    // index past the end: ksni then marks none.
    let mut selected = usize::MAX;
    for (idx, entry) in run.iter().enumerate() {
        if let KsniMenuEntry::Item {
            label,
            enabled,
            menu_id,
            toggle,
        } = entry
        {
            if toggle.as_ref().is_some_and(|t| t.checked) && selected == usize::MAX {
                selected = idx;
            }
            options.push(ksni::menu::RadioItem {
                label: label.clone(),
                enabled: *enabled,
                ..Default::default()
            });
            ids.push(menu_id.clone());
        }
    }
    ksni::MenuItem::RadioGroup(ksni::menu::RadioGroup {
        selected,
        select: Box::new(move |_this: &mut RinchKsniTray, idx: usize| {
            if let Some(Some(id)) = ids.get(idx) {
                let id = id.clone();
                crate::shell::rinch_runtime::run_on_main_thread(move || {
                    crate::menu::dispatch_menu_event(&id);
                });
            }
        }),
        options,
    })
}
