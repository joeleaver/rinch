//! mpv's own release number, where the client API's does not say enough.
//!
//! mpv 0.33 and 0.34 both have client API 1.109. 0.34 is the oldest that is
//! tested, so a library of API 1 is asked for its `mpv-version`. That needs an
//! initialized core: one that has read nothing and opened nothing, and is gone
//! before the library is accepted. API 2 came with 0.35, and is not asked.

use std::ffi::{CStr, c_char};
use std::path::Path;
use std::ptr;

use super::ffi::{MPV_FORMAT_STRING, Symbols};
use super::locale;
use crate::libmpv_error::LibmpvError;

/// The oldest release supported.
pub(super) const OLDEST: (u32, u32) = (0, 34);

/// Whether `mpv-version` is of a supported release. One that does not say
/// which release it is of (a build from a git checkout without tags) is not
/// known to be.
pub(super) fn is_supported(mpv_version: &str) -> bool {
    parse(mpv_version).is_some_and(|release| release >= OLDEST)
}

/// The release in mpv's `mpv-version`: `mpv 0.34.1`, `mpv v0.40.0`,
/// `mpv 0.34.1-1ubuntu3`, `mpv 0.34.0-12-gdeadbeef` (12 commits after 0.34.0).
fn parse(mpv_version: &str) -> Option<(u32, u32)> {
    let version = mpv_version.strip_prefix("mpv ")?.trim();
    let version = version.strip_prefix('v').unwrap_or(version);
    let (major, rest) = version.split_once('.')?;
    let end = rest.find(|c: char| !c.is_ascii_digit());
    let minor = &rest[..end.unwrap_or(rest.len())];
    let number = |digits: &str| {
        let plain = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
        plain.then(|| digits.parse().ok()).flatten()
    };
    Some((number(major)?, number(minor)?))
}

/// What the library answers for `mpv-version`. An error, naming the step and
/// mpv's reason, if it cannot make an initialized core to ask, or that core
/// does not answer: the release is then not known, and the library is not one
/// that can play anyway.
pub(super) fn ask(symbols: &Symbols, path: &Path) -> Result<String, LibmpvError> {
    let cannot = |reason: String| LibmpvError::CannotStart {
        path: path.to_owned(),
        reason,
    };
    // SAFETY: no preconditions; null when there can be no core.
    let Some(core) = ptr::NonNull::new(unsafe { (symbols.mpv_create)() }) else {
        return Err(locale::refused().unwrap_or_else(|| cannot(locale::OTHERWISE.into())));
    };
    // Most of these are a client API core's defaults. No option here opens a
    // file, a device or a connection, and no file is given to the core.
    for (name, value) in [
        (c"config", c"no"),
        (c"load-scripts", c"no"),
        (c"ytdl", c"no"),
        (c"osc", c"no"),
        (c"terminal", c"no"),
        (c"input-default-bindings", c"no"),
        (c"input-media-keys", c"no"),
        (c"vo", c"null"),
        (c"ao", c"null"),
        (c"idle", c"yes"),
    ] {
        // Failures do not matter: an option that is not there does nothing.
        // SAFETY: the core is live and both strings are NUL-terminated.
        unsafe {
            (symbols.mpv_set_option_string)(core.as_ptr(), name.as_ptr(), value.as_ptr());
        }
    }
    // SAFETY: mpv_error_string takes any code and returns a static,
    // NUL-terminated string.
    let error = |code| {
        unsafe { CStr::from_ptr((symbols.mpv_error_string)(code)) }
            .to_string_lossy()
            .into_owned()
    };
    let mut text: *mut c_char = ptr::null_mut();
    // SAFETY: the core is live, is initialized once, and is not used after it
    // is destroyed. MPV_FORMAT_STRING writes a `char *`, on success a string
    // that is ours, freed with mpv_free after copying it.
    unsafe {
        let initialized = (symbols.mpv_initialize)(core.as_ptr());
        let answer = if initialized < 0 {
            Err(cannot(format!(
                "mpv_initialize failed: {}",
                error(initialized)
            )))
        } else {
            let code = (symbols.mpv_get_property)(
                core.as_ptr(),
                c"mpv-version".as_ptr(),
                MPV_FORMAT_STRING,
                (&raw mut text).cast(),
            );
            if code < 0 {
                Err(cannot(format!(
                    "mpv-version could not be read: {}",
                    error(code)
                )))
            } else if text.is_null() {
                Err(cannot("mpv-version could not be read: no answer".into()))
            } else {
                let version = CStr::from_ptr(text).to_string_lossy().into_owned();
                (symbols.mpv_free)(text.cast());
                Ok(version)
            }
        };
        (symbols.mpv_destroy)(core.as_ptr());
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releases_are_read_from_version_strings() {
        for (text, release) in [
            ("mpv 0.34.1", (0, 34)),
            ("mpv 0.34.0", (0, 34)),
            ("mpv 0.33.1", (0, 33)),
            ("mpv 0.9.2", (0, 9)),
            ("mpv 1.0", (1, 0)),
            ("mpv v0.40.0", (0, 40)),
            ("mpv 0.34.1-1ubuntu3", (0, 34)),
            ("mpv 0.33.1+dfsg-2", (0, 33)),
            ("mpv 0.33.0-310-gc9b6bee2a7", (0, 33)),
            ("mpv 0.34.1-dirty", (0, 34)),
            ("mpv v0.34.0-UNKNOWN", (0, 34)),
            ("mpv 0.34", (0, 34)),
            ("mpv 0.34.1\n", (0, 34)),
        ] {
            assert_eq!(parse(text), Some(release), "{text:?}");
        }
        for text in [
            "",
            "mpv",
            "mpv ",
            "mpv UNKNOWN",
            "mpv a1b2c3d4",
            "mpv 1234567",
            "mpv git-2021-06-01-a1b2c3d4",
            "mpv .34",
            "mpv 0.",
            "mpv 0.x34",
            "mpv -1.34",
            "mpv +0.34",
            "mpv 0.99999999999",
            "mpv2 0.34.1",
            "0.34.1",
        ] {
            assert_eq!(parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_release_before_0_34_or_unknown_is_not_supported() {
        for text in [
            "mpv 0.34.0",
            "mpv 0.34.1-1ubuntu3",
            "mpv 0.100.0",
            "mpv 1.0",
        ] {
            assert!(is_supported(text), "{text}");
        }
        for text in [
            "mpv 0.33.1",
            "mpv 0.33.0-310-gc9b6bee",
            "mpv 0.4.0",
            "mpv UNKNOWN",
        ] {
            assert!(!is_supported(text), "{text}");
        }
    }
}
