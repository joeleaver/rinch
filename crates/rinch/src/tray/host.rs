//! The tray of Windows and macOS across the two threads (#3893, stage E3 of
//! `docs/design/interface-threads.md`).
//!
//! `tray-icon`'s objects hold `Rc`s and an OS window or status item, so they
//! live on the event thread (`shell::event_host`), in a table of this
//! module's. [`HostedTray`] is the interface's half: it names the tray by key,
//! keeps the menu's callbacks, and sends what changes. What crosses is plain
//! data, a [`TrayPlan`] or a menu's key; clicks come back as ids.
//!
//! The tray itself is behind [`NativeTray`], so the tests run this against a
//! stand-in on any platform; the real one is `native`.

use super::{TrayError, TrayIconImage, TrayResult};
use crate::menu::{Menu, MenuRegistration, NativeMenu, build_native_menu, host::MenuKey};
use crate::shell::event_host::{LoopGone, ask_event_thread, on_event_thread};
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

/// A tray to build, as data.
pub(super) struct TrayPlan {
    pub(super) tooltip: Option<String>,
    pub(super) icon: Option<TrayIconImage>,
    /// What a primary click dispatches (see `activate::run_activate`).
    pub(super) activate_id: Option<String>,
    /// Told on the event thread when the icon comes and goes. It only sends
    /// the news on: the signal it ends in is the interface's.
    pub(super) tell: Box<dyn Fn(bool) + Send>,
}

/// A tray icon on the event thread. Dropping it takes the icon away.
///
/// A call may let in messages that come back into this module (the Shell's
/// calls do), so the table is never borrowed across one.
pub(super) trait NativeTray {
    fn set_icon(&self, icon: &TrayIconImage) -> TrayResult<()>;
    fn set_tooltip(&self, tooltip: String) -> TrayResult<()>;
    fn set_menu(&self, menu: Option<muda::Menu>);
}

/// Makes a [`NativeTray`] on the event thread.
pub(super) type Create = fn(TrayPlan, Option<muda::Menu>) -> TrayResult<Rc<dyn NativeTray>>;

type TrayKey = u64;

thread_local! {
    static TRAYS: Table = Table::default();
}

/// Not dropped with the thread, like the menus' (`menu::host`): only dropping
/// the [`HostedTray`] takes an icon away.
type Table = ManuallyDrop<RefCell<HashMap<TrayKey, Rc<dyn NativeTray>>>>;

const _: () = assert!(!std::mem::needs_drop::<Table>());

fn tray(key: TrayKey) -> Option<Rc<dyn NativeTray>> {
    TRAYS.with(|trays| trays.borrow().get(&key).cloned())
}

fn muda_menu(key: Option<MenuKey>) -> Option<muda::Menu> {
    key.and_then(crate::menu::host::menu)
}

/// Run `f` with the tray and wait for its answer. `Ok` with the tray or the
/// event loop gone: there is no icon left to change.
fn ask(
    key: TrayKey,
    f: impl FnOnce(&dyn NativeTray) -> TrayResult<()> + Send + 'static,
) -> TrayResult<()> {
    ask_event_thread(move |_| tray(key).map_or(Ok(()), |tray| f(&*tray))).unwrap_or(Ok(()))
}

/// A tray's menu: the event thread's, and the callbacks of its items.
type HeldMenu = (NativeMenu, MenuRegistration);

/// A tray on the event thread, and its menu's callbacks here.
pub(super) struct HostedTray {
    key: TrayKey,
    /// Replaced by [`set_menu`](Self::set_menu). Goes after the icon: see
    /// `Drop`.
    menu: RefCell<Option<HeldMenu>>,
}

impl HostedTray {
    /// Build the tray, waiting for the event thread to say how it went.
    pub(super) fn build(plan: TrayPlan, menu: Option<Menu>, create: Create) -> TrayResult<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let key = NEXT.fetch_add(1, Ordering::Relaxed);
        let menu = menu.map(build_native_menu);
        let menu_key = menu.as_ref().map(|(menu, _)| menu.key());
        ask_event_thread(move |_| {
            let tray = create(plan, muda_menu(menu_key))?;
            TRAYS.with(|trays| trays.borrow_mut().insert(key, tray));
            Ok(())
        })
        .unwrap_or_else(|gone: LoopGone| Err(TrayError::CreateFailed(gone.to_string())))?;
        Ok(Self {
            key,
            menu: RefCell::new(menu),
        })
    }

    pub(super) fn set_icon(&self, icon: &TrayIconImage) -> TrayResult<()> {
        let icon = icon.clone();
        ask(self.key, move |tray| tray.set_icon(&icon))
    }

    pub(super) fn set_tooltip(&self, tooltip: String) -> TrayResult<()> {
        ask(self.key, move |tray| tray.set_tooltip(tooltip))
    }

    /// Replace the menu. Posted: there is no answer to wait for.
    ///
    /// The menu replaced is let go of after the swap, in that order on both
    /// threads. It may be open: until it closes, its items do nothing.
    pub(super) fn set_menu(&self, menu: Option<Menu>) {
        let menu = menu.map(build_native_menu);
        let menu_key = menu.as_ref().map(|(menu, _)| menu.key());
        let key = self.key;
        // Kept before the swap: the swap may let in app code that sets the
        // menu again, and what is kept must be the menu that ends up shown.
        let previous = self.menu.replace(menu);
        on_event_thread(move |_| {
            if let Some(tray) = tray(key) {
                tray.set_menu(muda_menu(menu_key));
            }
        });
        // Outside the borrow: dropping a registration drops user closures,
        // whose `Drop` may re-enter this tray.
        drop(previous);
    }
}

impl Drop for HostedTray {
    fn drop(&mut self) {
        let key = self.key;
        // The icon first, the callbacks after: this waits until the icon is
        // gone, and `menu` drops once it returns.
        let _ = ask_event_thread(move |_| {
            let tray = TRAYS.with(|trays| trays.borrow_mut().remove(&key));
            // Outside the borrow.
            drop(tray);
        });
    }
}

#[cfg(test)]
mod tests;
