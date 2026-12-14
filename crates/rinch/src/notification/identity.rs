//! The identity a notification is filed under: the freedesktop
//! `desktop-entry` hint, the Windows AppUserModelID (see the module docs).

use std::sync::Mutex;

pub(super) static APP_ID: Mutex<Option<String>> = Mutex::new(None);
pub(super) static APP_NAME: Mutex<Option<String>> = Mutex::new(None);
static REGISTER_APP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Name the application to the notification system: the freedesktop
/// `desktop-entry` hint, the Windows AppUserModelID. It defaults to the id
/// the window carries (`WindowProps::app_id`, else the executable's name), so
/// set it only when a notification can be shown before the window exists
/// and the window gets an explicit id, or to match an installer's AUMID.
/// Ignored on macOS, where the bundle identifier is the identity.
pub fn set_app_id(id: impl Into<String>) {
    *APP_ID.lock().unwrap_or_else(|p| p.into_inner()) = Some(id.into());
}

/// The name shown as the notification's source: the freedesktop `app_name`,
/// the `DisplayName` rinch registers for the Windows AUMID. Defaults to the
/// app id.
pub fn set_app_name(name: impl Into<String>) {
    *APP_NAME.lock().unwrap_or_else(|p| p.into_inner()) = Some(name.into());
}

/// Whether rinch may register the app's AppUserModelID under
/// `HKCU\Software\Classes\AppUserModelId` on Windows (on by default). It is
/// written once, on the first notification, and never over a key that
/// exists. Turn it off when an installer registers the AUMID (or a Start-menu
/// shortcut carries it); Windows may then show no toast for an unregistered
/// id. No effect elsewhere.
pub fn set_register_app(allowed: bool) {
    REGISTER_APP.store(allowed, std::sync::atomic::Ordering::Relaxed);
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn may_register_app() -> bool {
    REGISTER_APP.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn app_id() -> String {
    if let Some(id) = APP_ID.lock().unwrap_or_else(|p| p.into_inner()).clone() {
        return id;
    }
    #[cfg(all(target_os = "linux", feature = "windowing"))]
    {
        crate::shell::rinch_runtime::current_app_id()
    }
    #[cfg(not(all(target_os = "linux", feature = "windowing")))]
    {
        std::env::current_exe()
            .ok()
            .as_deref()
            .and_then(app_id_from_exe_path)
            .unwrap_or_else(|| "rinch-app".to_string())
    }
}

pub(super) fn app_name() -> String {
    APP_NAME
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone()
        .unwrap_or_else(app_id)
}

/// The id an executable path implies: its whole file name (a reverse-DNS
/// name keeps its dots, as `resolved_app_id` keeps them), less a Windows
/// `.exe`.
#[cfg_attr(all(target_os = "linux", feature = "windowing"), allow(dead_code))]
pub(crate) fn app_id_from_exe_path(path: &std::path::Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let name = match name.len().checked_sub(4) {
        Some(cut) if name[cut..].eq_ignore_ascii_case(".exe") => name[..cut].to_string(),
        _ => name,
    };
    (!name.is_empty()).then_some(name)
}
