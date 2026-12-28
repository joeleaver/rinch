//! The built tray: what changes while it runs, and what dropping it does.

use super::TrayResult;
use super::availability::Availability;
#[allow(unused_imports)] // rustdoc links
use super::builder::TrayIconBuilder;
#[cfg(not(freedesktop))]
use super::host::HostedTray;
use super::image::TrayIconImage;
#[cfg(freedesktop)]
use super::{
    menu::{convert_menu_to_ksni_entries, watch_ksni_toggles},
    service::{Shutdown, TrayService, park_until_closed, release_closed_parked},
    update::{KsniPending, KsniUpdater},
};
use crate::menu::Menu;
#[cfg(freedesktop)]
use std::{cell::RefCell, rc::Rc};

/// A system tray icon with optional menu.
///
/// On non-Linux: the tray icon is created on the main thread. Menu events
/// are handled by the global push-based handler — no polling thread.
///
/// On Linux: ksni runs the StatusNotifierItem D-Bus service on a background
/// thread of its own, and a second thread of rinch's carries runtime changes
/// to it (see [`set_icon`](Self::set_icon)).
///
/// **Dropping this struct removes the tray icon**, and releases the menu
/// callbacks it registered — so replacing a tray reclaims the previous one's ids
/// rather than leaving them in the registry forever (issue #183). Keep the
/// handle for as long as you want the tray. On Linux the drop shuts the ksni
/// service down and waits — for up to one second — for it to close its D-Bus
/// connection, which is what takes the icon off the panel. The callbacks are
/// released only once the connection has closed, so the icon's items keep
/// working for as long as it can still be on screen (issue #377). If the
/// service has not closed within the bound (a StatusNotifierWatcher that
/// stopped answering leaves ksni waiting on it, where it cannot see the
/// shutdown request), the drop returns anyway and the callbacks are kept
/// registered; a later tray build or drop on the same thread releases them once
/// the service has finished.
///
/// # Changing it while it runs
///
/// [`set_icon`](Self::set_icon), [`set_tooltip`](Self::set_tooltip) and
/// [`set_menu`](Self::set_menu) take `&self`, so a tray kept in an `Rc` (or a
/// `thread_local!`) can be changed from a menu callback, a timer or an effect.
/// None of them blocks the calling thread on any platform. On Linux each change
/// is handed to a thread of rinch's own, which applies it to the ksni service:
/// a StatusNotifierWatcher that has stopped answering holds that thread, never
/// the caller's. Changes made while it is held are **coalesced** — the newest
/// icon, tooltip and menu win, and only the latest state of each check mark is
/// kept — so an app swapping icons several times a second neither queues up
/// work nor memory behind a hung watcher. Elsewhere `tray-icon` applies a
/// change on the spot, on the calling (main) thread.
///
/// # Threads
///
/// A `TrayIcon` is **neither `Send` nor `Sync`**, on any platform: keep it
/// on the thread that built it (the main thread), for example in a local of
/// `main` or in a `thread_local!`, not in a `static OnceLock` or an
/// `Arc<Mutex<_>>`, and do not move it into a spawned thread. This is
/// deliberate. The menu's callbacks live in a thread-local registry (they
/// capture `Signal`s, which are `!Send`, and always run on the main thread),
/// and dropping the tray releases them from *that thread's* registry — dropped
/// anywhere else, it would reclaim nothing. The handle holds `Rc`s for exactly
/// that reason, so the compiler enforces it. On Linux this became true with
/// issue #183 (the handle had held only a `JoinHandle` before, and was `Send`);
/// on other platforms it never was.
pub struct TrayIcon {
    /// On Linux: the running ksni service, shut down on drop.
    #[cfg(freedesktop)]
    pub(super) service: Option<Box<dyn TrayService>>,
    /// On Linux: the thread carrying runtime changes to the service. Closed
    /// first on drop.
    #[cfg(freedesktop)]
    pub(super) updates: Option<Rc<KsniUpdater>>,
    /// On non-Linux: the tray on the event thread and its menu. Dropping it
    /// waits until the icon is gone, and then releases the menu's callbacks.
    #[cfg(not(freedesktop))]
    pub(super) tray: HostedTray,
    /// Whether the icon has somewhere to be shown.
    pub(super) availability: Availability,
    /// On Linux: the menu callbacks this tray registered.
    ///
    /// Dropping the tray releases them (issue #183). Without this the registry
    /// only grew: a tray rebuilt at runtime left its whole previous menu behind,
    /// and on Linux it could not even overwrite, because each build mints fresh
    /// `ksni-{N}` ids from a monotonic counter. [`set_menu`](Self::set_menu)
    /// replaces it, releasing the previous menu's callbacks and watchers the
    /// way a rebuild does.
    ///
    /// Released after [`TrayIcon`]'s `Drop` has shut the service down, so the
    /// icon leaves the panel before its items stop working, never the other
    /// way round. If the shutdown does not finish in time, the `Drop` parks it
    /// (see `park_until_closed`) rather than releasing it under an icon that
    /// may still be up.
    #[cfg(freedesktop)]
    pub(super) _menu: RefCell<Option<crate::menu::MenuRegistration>>,
    /// The [`on_activate`](TrayIconBuilder::on_activate) callback's
    /// registration, kept apart from the menu's so [`set_menu`](Self::set_menu)
    /// leaves it alone.
    pub(super) _activate: Option<crate::menu::MenuRegistration>,
}

impl TrayIcon {
    /// Whether the icon has somewhere to be shown, now (issue #3114).
    ///
    /// A signal read: an effect or a reactive closure that calls this runs
    /// again on every change, a hidden window's included. Main thread only,
    /// like the rest of `TrayIcon`.
    ///
    /// An app that hides its window to the tray should bring it back when this
    /// turns false, since nothing on the screen would otherwise lead to it. A
    /// panel that only restarts is gone for a few seconds, so wait a little.
    ///
    /// - **Linux**: true while the StatusNotifierWatcher on the session bus
    ///   lists this tray's item in its `RegisteredStatusNotifierItems`, and
    ///   on Plasma (`XDG_CURRENT_DESKTOP` names `KDE`) there is also an
    ///   `org.kde.StatusNotifierHost-*`: kded keeps the watcher, and the item
    ///   listed, when plasmashell, which shows the icons, is gone. So it is
    ///   false with no watcher, with one that has not taken the item (it
    ///   refused it, or hangs), and while the item's service is down. A tray
    ///   built before there was a watcher ([`TrayIconBuilder::wait_for_host`])
    ///   turns available when one starts and takes the item.
    /// - **Windows**: false while the icon is missing after Explorer made a
    ///   new taskbar; it is added again until that holds. While Explorer is
    ///   gone, before it makes one, this keeps its last answer.
    /// - **macOS**: always true.
    ///
    /// It says nothing of an icon the person hid in the panel's own settings,
    /// or that is in its overflow.
    pub fn available(&self) -> bool {
        self.availability.get()
    }

    /// Replace the tray's icon.
    ///
    /// Never blocks (see [Changing it while it runs](Self#changing-it-while-it-runs)).
    /// On Linux the change is applied asynchronously and this returns `Ok`
    /// whatever happens to it; elsewhere an error from the platform is
    /// returned, except for a call made while another call into the tray is
    /// under way on the thread (app code the platform let in during it): that
    /// one runs right after, returns `Ok`, and logs its error.
    pub fn set_icon(&self, image: &TrayIconImage) -> TrayResult<()> {
        #[cfg(freedesktop)]
        {
            let icon = image.to_ksni();
            self.push_update(move |p| p.icon = Some(icon));
            Ok(())
        }
        #[cfg(not(freedesktop))]
        self.tray.set_icon(image)
    }

    /// Replace the tray's icon from PNG bytes. Decodes on every call; prefer
    /// [`TrayIconImage::from_png`] once and [`set_icon`](Self::set_icon) for an
    /// icon that changes often.
    pub fn set_icon_png(&self, png_data: &[u8]) -> TrayResult<()> {
        self.set_icon(&TrayIconImage::from_png(png_data)?)
    }

    /// Replace the tray's icon from straight RGBA pixels.
    pub fn set_icon_rgba(&self, rgba: Vec<u8>, width: u32, height: u32) -> TrayResult<()> {
        self.set_icon(&TrayIconImage::from_rgba(rgba, width, height)?)
    }

    /// Replace the tooltip shown on hover. On Linux the item's `Title` stays
    /// as it was (see [`TrayIconBuilder::with_title`]).
    ///
    /// Never blocks; see [`set_icon`](Self::set_icon) for when an error can be
    /// returned.
    pub fn set_tooltip(&self, tooltip: impl Into<String>) -> TrayResult<()> {
        let tooltip = tooltip.into();
        #[cfg(freedesktop)]
        {
            self.push_update(move |p| p.tooltip = Some(tooltip));
            Ok(())
        }
        #[cfg(not(freedesktop))]
        self.tray.set_tooltip(tooltip)
    }

    /// Replace the tray's context menu, or remove it with `None`.
    ///
    /// The previous menu's callbacks are released at once, exactly as a
    /// rebuilt menu bar releases its predecessor's: an item of the old menu
    /// that is still on screen until the change reaches the panel does nothing
    /// when clicked. Safe to call from one of the old menu's own callbacks
    /// ("Start" replacing itself with "Stop").
    ///
    /// To change a check mark, write the item's signal instead — no new menu
    /// is needed.
    pub fn set_menu(&self, menu: Option<Menu>) {
        #[cfg(freedesktop)]
        {
            let (entries, mut registration, toggles) = match menu {
                Some(menu) => convert_menu_to_ksni_entries(menu),
                None => Default::default(),
            };
            if let Some(updates) = &self.updates {
                watch_ksni_toggles(&mut registration, toggles, updates);
            }
            self.push_update(move |p| {
                p.menu = Some(entries);
                // Marks queued for the menu being replaced name keys it no
                // longer has.
                p.checks.clear();
            });
            // Released outside the borrow: dropping a registration drops user
            // closures, whose `Drop` may re-enter this tray.
            let _previous = self._menu.borrow_mut().replace(registration);
        }
        #[cfg(not(freedesktop))]
        self.tray.set_menu(menu);
    }

    /// Hand a change to the Linux update thread.
    #[cfg(freedesktop)]
    pub(super) fn push_update(&self, change: impl FnOnce(&mut KsniPending)) {
        if let Some(updates) = &self.updates {
            updates.push(change);
        }
    }
}

#[cfg(freedesktop)]
impl Drop for TrayIcon {
    fn drop(&mut self) {
        // The icon first, the callbacks after (they are released when `_menu`
        // drops, once this returns). ksni's own `Handle` does not stop the
        // service when dropped — its loop ignores a closed request channel and
        // runs until told to shut down — so without this the icon stayed on the
        // panel for the life of the process, with every item dead (#377).
        // No more changes: an update still waiting would only be applied
        // to an icon on its way out.
        if let Some(updates) = self.updates.take() {
            updates.close();
        }
        if let Some(service) = self.service.take() {
            if let Shutdown::Pending(closed) = service.shutdown() {
                let parked: Vec<_> = self
                    ._menu
                    .get_mut()
                    .take()
                    .into_iter()
                    .chain(self._activate.take())
                    .collect();
                if !parked.is_empty() {
                    park_until_closed(closed, parked);
                }
            }
        }
        release_closed_parked();
    }
}
