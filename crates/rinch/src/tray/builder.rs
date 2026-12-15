//! The tray builder.

use super::activate::{ActivateCallback, register_activate};
#[cfg(not(target_os = "linux"))]
use super::activate::{install_tray_click_handler, remember_activate};
use super::availability::Availability;
use super::{TrayError, TrayIcon, TrayIconImage, TrayResult};
#[cfg(target_os = "linux")]
use super::{
    availability::linux::Watch,
    bounded::{BUILD_WAIT, BoundedError, spawn_bounded},
    item::{RinchKsniTray, ksni_spawn_error, tray_item_id},
    menu::{convert_menu_to_ksni_entries, watch_ksni_toggles},
    service::{KsniService, TrayService, release_closed_parked},
    update::{KsniPending, KsniUpdater},
};
use crate::menu::Menu;
use rinch_core::reactive::current_owner;
use std::cell::RefCell;
use std::rc::Rc;

/// Builder for creating a system tray icon.
pub struct TrayIconBuilder {
    pub(super) id: Option<String>,
    pub(super) tooltip: Option<String>,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(super) title: Option<String>,
    pub(super) icon: Option<TrayIconImage>,
    pub(super) menu: Option<Menu>,
    pub(super) activate: Option<ActivateCallback>,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(super) wait_for_host: bool,
}

impl TrayIconBuilder {
    /// Create a new tray icon builder.
    pub fn new() -> Self {
        Self {
            id: None,
            tooltip: None,
            title: None,
            icon: None,
            menu: None,
            activate: None,
            wait_for_host: true,
        }
    }

    /// What [`build`](Self::build) does when no tray host is running yet
    /// (issue #2474). Linux only; elsewhere the OS owns the tray area and
    /// this changes nothing.
    ///
    /// - `true` (the default): the build succeeds. The item's D-Bus service
    ///   runs, and registers with the StatusNotifierWatcher as soon as one
    ///   appears; it registers again if the host restarts. An app started
    ///   with the session, before the desktop's panel, gets its icon when the
    ///   panel comes up. A missing host is logged at `info`, and
    ///   [`TrayIcon::available`] is false until then.
    /// - `false`: the build returns [`TrayError::NoHost`], which an app can
    ///   tell apart from a broken D-Bus session ([`TrayError::CreateFailed`]),
    ///   for example to fall back to keeping its window open.
    ///
    /// A watcher that holds its name and never answers is a different case:
    /// the build gives up after five seconds either way (#1057).
    pub fn wait_for_host(mut self, wait: bool) -> Self {
        self.wait_for_host = wait;
        self
    }

    /// The identity the tray item reports to the desktop (issue #1529).
    ///
    /// On Linux this is the StatusNotifierItem's `Id`, which panels key
    /// per-item settings on (shown or hidden, position). Without it the id is
    /// the app's own: the `WindowProps::app_id` it declared, when the app is
    /// already running as the tray is built, else the executable's file name
    /// — the same derivation the Wayland `app_id` uses. A tray built in `main`
    /// before [`App::run`](crate::App::run) cannot see `WindowProps::app_id`,
    /// so an app that declares one should pass the same string here.
    ///
    /// Windows and macOS have no such string to set: Windows keys a
    /// notification-area icon by the executable and an icon number, and macOS
    /// a status item by the app, so the value is not used there.
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// The id this builder's tray item reports (see [`with_id`](Self::with_id)).
    #[cfg(target_os = "linux")]
    pub(super) fn item_id(&self) -> String {
        tray_item_id(self.id.as_deref())
    }

    /// A stable name for the tray item (issue #1536).
    ///
    /// On Linux this is the StatusNotifierItem's `Title`, which Plasma sorts
    /// the tray by, so it must not change while the app runs: without it the
    /// title is the tray's id (see [`with_id`](Self::with_id)), never the
    /// tooltip, and [`TrayIcon::set_tooltip`] changes only the `ToolTip`.
    /// Windows and macOS have no such property (the tooltip is all there is),
    /// so the value is not used there.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// The `Title` this builder's tray item reports: [`with_title`](Self::with_title),
    /// else the item's id.
    #[cfg(target_os = "linux")]
    pub(super) fn item_title(&self) -> String {
        self.title.clone().unwrap_or_else(|| self.item_id())
    }

    /// Set the tooltip text shown on hover.
    pub fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// Set the tray icon from RGBA pixel data.
    ///
    /// Fails when `rgba` is not `width * height * 4` bytes.
    pub fn with_icon_rgba(mut self, rgba: Vec<u8>, width: u32, height: u32) -> TrayResult<Self> {
        self.icon = Some(TrayIconImage::from_rgba(rgba, width, height)?);
        Ok(self)
    }

    /// Set the tray icon from PNG data (e.g., from `include_bytes!`).
    pub fn with_icon_png(mut self, png_data: &[u8]) -> TrayResult<Self> {
        self.icon = Some(TrayIconImage::from_png(png_data)?);
        Ok(self)
    }

    /// Set the tray icon from a PNG file path.
    pub fn with_icon_path(self, path: impl AsRef<std::path::Path>) -> TrayResult<Self> {
        let data =
            std::fs::read(path.as_ref()).map_err(|e| TrayError::IconLoadFailed(e.to_string()))?;
        self.with_icon_png(&data)
    }

    /// Set the tray icon from an image decoded beforehand.
    pub fn with_icon(mut self, image: TrayIconImage) -> Self {
        self.icon = Some(image);
        self
    }

    /// Set the tray context menu using the unified [`Menu`] type.
    pub fn with_menu(mut self, menu: Menu) -> Self {
        self.menu = Some(menu);
        self
    }

    /// What a primary (left) click on the icon does (issue #1520).
    ///
    /// Without it, a click shows the app's window (`show_current_window`),
    /// which was the only behaviour before this option. With it, the click
    /// runs `cb` instead and nothing else: toggle a mode, open a popover, or
    /// pass `|| {}` for a tray whose click does nothing but the menu.
    ///
    /// On Linux this is the StatusNotifierItem's `Activate` (what the panel
    /// sends for a primary click; which click that is, and whether a panel
    /// opens the menu instead, is the panel's choice). On Windows and macOS it
    /// is a left-button release on the icon. `cb` runs on the main thread,
    /// under the same lifetime rule as a menu callback: it belongs to the
    /// component rendering where this is called, and stops running once that
    /// component unmounts (see [`crate::menu`]).
    pub fn on_activate(mut self, cb: impl Fn() + 'static) -> Self {
        self.activate = Some(ActivateCallback {
            cb: Rc::new(cb),
            owner: current_owner(),
            frame: rinch_core::CallbackFrame::current(),
        });
        self
    }

    /// Build the tray icon.
    ///
    /// On Linux, spawns a background thread for the ksni D-Bus event loop.
    /// On other platforms, creates the tray icon on the main thread with
    /// push-based event delivery.
    ///
    /// With no tray host running yet the build succeeds on Linux, and the
    /// icon appears when one starts; see [`wait_for_host`](Self::wait_for_host)
    /// to get [`TrayError::NoHost`] instead (#2474).
    ///
    /// On Linux this blocks until the item is registered with the
    /// StatusNotifierWatcher — about 10 ms on a healthy session — but for no
    /// more than five seconds: a watcher that holds its name and never answers
    /// (a frozen `kded` or `plasmashell`) makes it return
    /// [`TrayError::CreateFailed`] instead of hanging the caller (issue
    /// #1057). If the registration completes after that, the service is shut
    /// down again, so no icon with dead items is left behind.
    ///
    /// A registration that timed out cannot be cancelled: until the watcher
    /// answers or goes away, each such failed build leaves a background thread
    /// and a D-Bus connection waiting on it. Do not retry `build()` in a tight
    /// loop while it keeps failing this way.
    pub fn build(self) -> TrayResult<TrayIcon> {
        #[cfg(target_os = "linux")]
        return self.build_ksni();

        #[cfg(not(target_os = "linux"))]
        return self.build_tray_icon();
    }

    /// Non-Linux: create tray icon on main thread with push-based events.
    #[cfg(not(target_os = "linux"))]
    pub(super) fn build_tray_icon(self) -> TrayResult<TrayIcon> {
        use tray_icon::TrayIconBuilder as TrayIconBuilderInner;

        // The OS has no item id to set here (see `with_id`); tray-icon's own
        // `TrayIconId` is an in-process key, left to its counter so two trays
        // can never share one.
        let _no_os_id = self.id;

        let mut builder = TrayIconBuilderInner::new();

        #[cfg(target_os = "windows")]
        let tooltip = Rc::new(RefCell::new(self.tooltip.clone()));
        if let Some(tip) = self.tooltip {
            builder = builder.with_tooltip(tip);
        }

        if let Some(image) = &self.icon {
            builder = builder.with_icon(image.to_tray_icon()?);
        }

        // Convert unified Menu → muda Menu (registers callbacks in thread-local registry)
        let mut registration = None;
        if let Some(menu) = self.menu {
            let (muda_menu, reg) = crate::menu::build_muda_menu(menu);
            registration = Some(reg);
            builder = builder.with_menu(Box::new(muda_menu));
        }

        // A left click is the activate action, not the menu.
        builder = builder.with_menu_on_left_click(false);

        let tray = builder
            .build()
            .map_err(|e| TrayError::CreateFailed(e.to_string()))?;

        // Menu events are handled by the global MenuEvent handler installed in
        // the runtime (it covers native and tray menus alike). Clicks on the
        // icon go through one global handler too, which looks the clicked tray
        // up by id.
        let (activate_id, activate_registration) = register_activate(self.activate);
        remember_activate(tray.id().0.clone(), activate_id);
        install_tray_click_handler();

        #[cfg(target_os = "windows")]
        let availability = Availability::watched(tray.clone(), Rc::clone(&tooltip));
        #[cfg(not(target_os = "windows"))]
        let availability = Availability::fixed(true);

        Ok(TrayIcon {
            #[cfg(target_os = "windows")]
            tooltip,
            availability,
            _tray: Some(tray),
            _menu: RefCell::new(registration),
            _activate: activate_registration,
        })
    }

    /// Linux: use ksni (StatusNotifierItem) with a background thread.
    #[cfg(target_os = "linux")]
    pub(super) fn build_ksni(self) -> TrayResult<TrayIcon> {
        use ksni::TrayMethods;

        release_closed_parked();
        let id = self.item_id();
        let title = self.item_title();

        // Register callbacks on the main thread and collect entries for ksni.
        let (menu_entries, mut registration, toggles) = match self.menu {
            Some(menu) => {
                let (entries, reg, toggles) = convert_menu_to_ksni_entries(menu);
                (entries, Some(reg), toggles)
            }
            None => (Vec::new(), None, Vec::new()),
        };
        let (activate_id, activate_registration) = register_activate(self.activate);

        // Started before ksni's service: the spawn goes through it
        // (`around_spawn`), which learns the item name the service takes, how
        // the watch knows which of the watcher's items is this one (#3119).
        let watch = Watch::start().map_err(|e| {
            TrayError::CreateFailed(format!("failed to spawn the tray watch thread: {e}"))
        })?;

        let tray = RinchKsniTray {
            id,
            title,
            tooltip: self.tooltip.unwrap_or_default(),
            icon_pixmap: self
                .icon
                .as_ref()
                .map(TrayIconImage::to_ksni)
                .unwrap_or_default(),
            menu_entries,
            activate_id,
        };

        // ksni's service runs on the tray's runtime (`runtime`, #3115), and
        // its D-Bus setup is a `block_on` there — which panics on a thread
        // that is already inside a tokio runtime. Doing the spawn on a
        // short-lived thread keeps the caller's runtime context out of it.
        //
        // That setup ends in `RegisterStatusNotifierItem` on the watcher, a
        // call zbus makes with no timeout; a watcher that holds its name and
        // never answers (a frozen kded or plasmashell) would hold `build()`,
        // and so the app's startup, forever (#1057). So the wait is bounded by
        // `BUILD_WAIT`. A setup that finishes after the build gave up is shut
        // down again at once (`spawn_bounded`): its menu's callbacks are
        // released with the error, so an icon it put up would show dead items.
        //
        // With `wait_for_host` (the default) ksni treats a watcher that is
        // not running as "offline", not as an error: the service keeps
        // running and registers when the watcher's name gets an owner
        // (`RinchKsniTray::watcher_offline` / `watcher_online`, #2474).
        //
        // `BUILD_WAIT` covers the wait for another thread's tray to finish
        // spawning too (`around_spawn`, #3586), so the spawn gets what is
        // left of it; a time-out is reported as the whole wait's.
        let runtime = super::runtime::runtime().map_err(|e| {
            TrayError::CreateFailed(format!("failed to start the tray's runtime: {e}"))
        })?;
        let wait_for_host = self.wait_for_host;
        let timed_out = |e: BoundedError| {
            let e = match e {
                BoundedError::TimedOut(_) => BoundedError::TimedOut(BUILD_WAIT),
                e => e,
            };
            TrayError::CreateFailed(e.to_string())
        };
        let handle = watch
            .around_spawn(BUILD_WAIT, |left| {
                spawn_bounded(left, move || {
                    runtime
                        .block_on(tray.assume_sni_available(wait_for_host).spawn())
                        .map(|handle| KsniService { handle, runtime })
                })
                .map_err(timed_out)?
                .map_err(ksni_spawn_error)
            })
            .map_err(timed_out)??;

        // Runtime changes go through a thread of their own: `Handle::update`
        // blocks until the service has emitted its change signal, which a hung
        // watcher can hold off indefinitely (the #1057 shape again).
        let sink_handle = handle.clone();
        let updates = match KsniUpdater::spawn(move |pending: KsniPending| {
            sink_handle.update(move |tray| pending.apply(tray));
        }) {
            Ok(updates) => Rc::new(updates),
            Err(e) => {
                // A service no one can update is not the tray asked for; take
                // it down again rather than return half of it.
                let _ = TrayService::shutdown(&handle);
                return Err(TrayError::CreateFailed(format!(
                    "failed to spawn the tray update thread: {e}"
                )));
            }
        };
        if let Some(registration) = registration.as_mut() {
            watch_ksni_toggles(registration, toggles, &updates);
        }

        Ok(TrayIcon {
            availability: Availability::watched(watch),
            service: Some(Box::new(handle)),
            updates: Some(updates),
            _menu: RefCell::new(registration),
            _activate: activate_registration,
        })
    }
}

impl Default for TrayIconBuilder {
    fn default() -> Self {
        Self::new()
    }
}
