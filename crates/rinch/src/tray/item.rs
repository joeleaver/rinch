//! The StatusNotifierItem rinch exports through ksni (Linux).

use super::TrayError;
use super::activate::run_activate;
use super::availability::linux::Reach;
use super::menu::{KsniMenuEntry, build_ksni_menu};

/// The StatusNotifierItem id for a tray whose builder asked for `explicit`
/// (issue #1529): that, else the `WindowProps::app_id` the running app
/// declared, else the executable's file name (`resolved_app_id`, the Wayland
/// `app_id`'s derivation). It used to be the constant `"rinch-app"` for every
/// app, so panels that key per-item settings on the id treated all rinch apps
/// as one item.
pub(super) fn tray_item_id(explicit: Option<&str>) -> String {
    tray_item_id_from(explicit, crate::shell::rinch_runtime::declared_app_id())
}

/// [`tray_item_id`] without the global, for tests: `explicit`, else
/// `declared`, else the executable's file name.
pub(super) fn tray_item_id_from(explicit: Option<&str>, declared: Option<&str>) -> String {
    crate::shell::rinch_runtime::resolved_app_id(explicit.or(declared))
}
pub(super) struct RinchKsniTray {
    /// The item's `Id` ([`tray_item_id`]).
    pub(super) id: String,
    /// The item's `Title` (#1536): stable, never the tooltip.
    pub(super) title: String,
    pub(super) tooltip: String,
    pub(super) icon_pixmap: Vec<ksni::Icon>,
    pub(super) menu_entries: Vec<KsniMenuEntry>,
    /// The registry id of the [`TrayIconBuilder::on_activate`](super::TrayIconBuilder::on_activate) callback;
    /// `None` shows the window.
    pub(super) activate_id: Option<String>,
    /// Told whether the item is registered, for [`TrayIcon::available`].
    ///
    /// [`TrayIcon::available`]: super::TrayIcon::available
    pub(super) reach: Option<std::sync::Arc<Reach>>,
}
impl ksni::Tray for RinchKsniTray {
    fn id(&self) -> String {
        self.id.clone()
    }

    fn title(&self) -> String {
        self.title.clone()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icon_pixmap.clone()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: self.tooltip.clone(),
            ..Default::default()
        }
    }

    /// A primary click on the tray icon: the `on_activate` callback, or show
    /// the window.
    fn activate(&mut self, _x: i32, _y: i32) {
        run_activate(self.activate_id.clone());
    }

    /// Right-click context menu.
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        build_ksni_menu(&self.menu_entries)
    }

    /// No watcher (yet, or any more). Keep the service: it registers when
    /// one appears (#2474).
    fn watcher_offline(&self, reason: ksni::OfflineReason) -> bool {
        tracing::info!(
            "tray item {:?}: no tray host is running ({reason:?}); \
             the icon will appear when one starts",
            self.id
        );
        if let Some(reach) = &self.reach {
            reach.registered(false);
        }
        true
    }

    fn watcher_online(&self) {
        tracing::info!("tray item {:?}: a tray host started", self.id);
        // ksni registers right after this, and says so if it could not.
        if let Some(reach) = &self.reach {
            reach.registered(true);
        }
    }
}

/// ksni's spawn error as a [`TrayError`]: no host is [`TrayError::NoHost`],
/// anything else [`TrayError::CreateFailed`]. Only a builder with
/// `wait_for_host(false)` can see the first.
pub(super) fn ksni_spawn_error(e: ksni::Error) -> TrayError {
    if ksni_error_is_no_host(&e) {
        TrayError::NoHost(e.to_string())
    } else {
        TrayError::CreateFailed(e.to_string())
    }
}

/// `WontShow` (a watcher, no host), or the watcher's name has no owner.
pub(super) fn ksni_error_is_no_host(e: &ksni::Error) -> bool {
    matches!(
        e,
        ksni::Error::WontShow | ksni::Error::Watcher(zbus::fdo::Error::ServiceUnknown(_))
    )
}
