//! **A program of its own**: it sets the process's `LC_NUMERIC` (`setlocale` is
//! process-wide) while no other thread may run.
//!
//! A process whose `LC_NUMERIC` is not "C" (`setlocale` is process-wide, so
//! this is a test binary of one test, which has no other threads to race).
//! With a real libmpv, as in `loading_with_players`.
#![cfg(unix)]

use std::ffi::CStr;

use rinch_video::{
    LibmpvError, PlayerOptions, UntrustedOptions, VideoError, load, load_from,
    try_use_video_player_with,
};

fn set_numeric(locale: &CStr) -> bool {
    // SAFETY: the only test of this process, with no player and so no thread
    // of mpv's alive.
    unsafe { !libc::setlocale(libc::LC_NUMERIC, locale.as_ptr()).is_null() }
}

fn load_libmpv() -> Result<(), LibmpvError> {
    match std::env::var_os("RINCH_TEST_LIBMPV") {
        Some(path) => load_from(path.as_ref()),
        None => load().map(drop),
    }
}

/// `None` if the locale is accepted.
fn refused(result: Result<(), VideoError>) -> Option<String> {
    match result {
        Ok(()) => None,
        Err(VideoError::Libmpv(LibmpvError::NumericLocale { found, .. })) => Some(found),
        Err(error) => panic!("{error}"),
    }
}

fn create() -> Result<(), VideoError> {
    let options = PlayerOptions::new()
        .paused(true)
        .untrusted(UntrustedOptions::new());
    try_use_video_player_with("", &options).map(|player| player.cleanup())
}

#[test]
fn another_numeric_locale_is_an_error_naming_it() {
    // No locale needs to be installed for this one: glibc has it built in
    // (2.35), and mpv refuses that spelling of it.
    let other = c"C.utf8";
    if !set_numeric(other) {
        eprintln!("SKIPPED: no locale {other:?}");
        return;
    }
    let name = other.to_str().unwrap();
    match load_libmpv() {
        Err(LibmpvError::NumericLocale { found, .. }) => {
            // mpv 0.34, which is asked for its release.
            assert_eq!(found, name);
            assert!(set_numeric(c"C"));
            load_libmpv().expect("the failure is not remembered");
            assert!(set_numeric(other));
        }
        Err(error) => {
            let required = std::env::var_os("RINCH_REQUIRE_LIBMPV").is_some();
            assert!(!required, "RINCH_REQUIRE_LIBMPV is set, but: {error}");
            eprintln!("SKIPPED: {error}");
            return;
        }
        Ok(()) => {}
    }
    assert_eq!(refused(create()).as_deref(), Some(name));
    // The control, and the way out.
    assert!(set_numeric(c"C"));
    assert_eq!(refused(create()), None);
}
