//! Locks for the process-wide state that tests in different modules of this
//! one program touch. A test that only depends on such state takes its lock
//! shared; a test that changes it takes it alone. Each lock names the state,
//! not a module, so a new module that touches the state takes the same one.

/// The `rinch-image` scheme (`register_rgba` and `rinch-image:` sources). The
/// names a test registers are its own, but a loader registered *for the scheme
/// itself* (`register_image_scheme("rinch-image", …)`) changes how every
/// `rinch-image:` source resolves, in every document of the process.
#[cfg(feature = "software-renderer")]
static RINCH_IMAGE_SCHEME: std::sync::RwLock<()> = std::sync::RwLock::new(());

/// For a test that shows `rinch-image:` sources.
#[cfg(feature = "software-renderer")]
pub fn rinch_image_scheme_shared() -> std::sync::RwLockReadGuard<'static, ()> {
    RINCH_IMAGE_SCHEME.read().unwrap_or_else(|e| e.into_inner())
}

/// For a test that registers a loader for the `rinch-image` scheme.
#[cfg(feature = "software-renderer")]
pub fn rinch_image_scheme_alone() -> std::sync::RwLockWriteGuard<'static, ()> {
    RINCH_IMAGE_SCHEME
        .write()
        .unwrap_or_else(|e| e.into_inner())
}

/// Colour management (`image_color::set_color_management`), a process-wide
/// switch: while it is off, an ICC-tagged picture any test decodes is left
/// unconverted.
#[cfg(feature = "color-management")]
static COLOUR_MANAGEMENT: std::sync::RwLock<()> = std::sync::RwLock::new(());

/// For a test that decodes an ICC-tagged picture.
#[cfg(feature = "color-management")]
pub fn colour_management_shared() -> std::sync::RwLockReadGuard<'static, ()> {
    COLOUR_MANAGEMENT.read().unwrap_or_else(|e| e.into_inner())
}

/// For a test that turns colour management off.
#[cfg(feature = "color-management")]
pub fn colour_management_alone() -> std::sync::RwLockWriteGuard<'static, ()> {
    COLOUR_MANAGEMENT.write().unwrap_or_else(|e| e.into_inner())
}
