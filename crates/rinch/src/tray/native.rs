//! `tray-icon`'s tray, on the event thread (Windows and macOS).

use super::activate::{forget_activate, install_tray_click_handler, remember_activate};
use super::host::{NativeTray, TrayPlan};
use super::{TrayError, TrayIconImage, TrayResult, reentry};
use std::rc::Rc;

struct OsTray {
    /// Before `tray`: it holds a handle to the icon, which goes first.
    #[cfg(target_os = "windows")]
    _watch: Option<super::availability::windows::Watch>,
    /// The tooltip as last set, which the availability watch writes again to
    /// find out whether the icon is there.
    #[cfg(target_os = "windows")]
    tooltip: Rc<std::cell::RefCell<Option<String>>>,
    tray: tray_icon::TrayIcon,
}

/// Make the tray `plan` describes, with `menu`.
pub(super) fn create(plan: TrayPlan, menu: Option<muda::Menu>) -> TrayResult<Rc<dyn NativeTray>> {
    let TrayPlan {
        tooltip,
        icon,
        activate_id,
        tell,
    } = plan;
    let mut builder = tray_icon::TrayIconBuilder::new();
    if let Some(tooltip) = &tooltip {
        builder = builder.with_tooltip(tooltip);
    }
    if let Some(icon) = &icon {
        builder = builder.with_icon(icon.to_tray_icon()?);
    }
    if let Some(menu) = menu {
        builder = builder.with_menu(Box::new(menu));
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
    remember_activate(tray.id().0.clone(), activate_id);
    install_tray_click_handler();

    #[cfg(target_os = "windows")]
    {
        let tooltip = Rc::new(std::cell::RefCell::new(tooltip));
        let watch = super::availability::windows::Watch::start(tray.clone(), tooltip.clone(), tell);
        Ok(Rc::new(OsTray {
            _watch: watch,
            tooltip,
            tray,
        }))
    }
    #[cfg(not(target_os = "windows"))]
    {
        // The icon is always there on macOS.
        drop(tell);
        Ok(Rc::new(OsTray { tray }))
    }
}

/// Each goes through [`reentry`]: made while another call into the tray is
/// under way, it waits for that one.
impl NativeTray for OsTray {
    fn set_icon(&self, icon: &TrayIconImage) -> TrayResult<()> {
        let icon = icon.to_tray_icon()?;
        let tray = self.tray.clone();
        reentry::call("set_icon", move || tray.set_icon(Some(icon)))
            .map_err(|e| TrayError::IconLoadFailed(e.to_string()))
    }

    fn set_tooltip(&self, tooltip: String) -> TrayResult<()> {
        #[cfg(target_os = "windows")]
        {
            *self.tooltip.borrow_mut() = Some(tooltip.clone());
        }
        let tray = self.tray.clone();
        reentry::call("set_tooltip", move || tray.set_tooltip(Some(tooltip)))
            .map_err(|e| TrayError::MenuError(e.to_string()))
    }

    /// Waiting for another call, the old menu shows until then, its items dead
    /// once their registration is replaced: the same as an old menu still on
    /// screen.
    fn set_menu(&self, menu: Option<muda::Menu>) {
        let menu = menu.map(|m| Box::new(m) as Box<dyn tray_icon::menu::ContextMenu>);
        let tray = self.tray.clone();
        let _ = reentry::call("set_menu", move || {
            tray.set_menu(menu);
            Ok::<_, std::convert::Infallible>(())
        });
    }
}

impl Drop for OsTray {
    fn drop(&mut self) {
        forget_activate(&self.tray.id().0);
    }
}
