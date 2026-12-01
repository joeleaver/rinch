//! The one requirement mpv has of the process: numbers written with a point.
//!
//! `mpv_create` answers null unless `LC_NUMERIC` is "C". It is only asked for
//! here: `setlocale` changes the whole process, and is not safe while other
//! threads run, so setting it is the application's to do.

use crate::libmpv_error::LibmpvError;

/// Why else `mpv_create` can fail.
#[cfg(unix)]
pub(super) const OTHERWISE: &str = "mpv_create failed (out of memory)";
/// Why else `mpv_create` can fail. A library there may have a C runtime of its
/// own, with a locale that cannot be asked for from here.
#[cfg(not(unix))]
pub(super) const OTHERWISE: &str = "mpv_create failed (out of memory, or LC_NUMERIC is not \"C\")";

/// Why mpv refuses the locale, if it does. Asked once it has created no core.
pub(super) fn refused() -> Option<LibmpvError> {
    numeric().and_then(refusal)
}

fn refusal(found: String) -> Option<LibmpvError> {
    // As mpv compares it: "C.utf8" is the same locale and is refused.
    let accepted = found == "C" || found == "C.UTF-8";
    (!accepted).then_some(LibmpvError::NumericLocale { found })
}

#[cfg(unix)]
fn numeric() -> Option<String> {
    // SAFETY: with a null locale `setlocale` only answers the current one, as
    // a string copied here at once. mpv has just asked the same.
    unsafe {
        let name = libc::setlocale(libc::LC_NUMERIC, std::ptr::null());
        let name = std::ptr::NonNull::new(name)?;
        let name = std::ffi::CStr::from_ptr(name.as_ptr());
        Some(name.to_string_lossy().into_owned())
    }
}

#[cfg(not(unix))]
fn numeric() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mpvs_two_locales_are_accepted_and_others_named() {
        assert_eq!(refusal("C".into()), None);
        assert_eq!(refusal("C.UTF-8".into()), None);
        for name in ["de_DE.UTF-8", "C.utf8", "en_US", ""] {
            let error = refusal(name.into()).unwrap();
            let found = name.to_owned();
            assert_eq!(error, LibmpvError::NumericLocale { found });
            let message = error.to_string();
            assert!(message.contains("LC_NUMERIC") && message.contains(name));
        }
    }
}
