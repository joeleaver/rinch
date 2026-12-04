//! **A program of its own**: it loads a libmpv into the process, and a loaded
//! library stays for the process's life; it needs a process that has loaded
//! none.
//!
//! The public loading functions, in a process that has not loaded anything: a
//! single test, because what is loaded stays. It needs no libmpv.

mod support {
    pub mod stub;
}

use rinch_video::{LibmpvError, available, load, load_from};
use support::stub;

/// Nothing links libmpv, so a program that has not asked for it has none.
#[cfg(target_os = "linux")]
fn assert_not_mapped() {
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
    assert!(maps.contains("libc.so"), "control");
    assert!(!maps.contains("mpv"), "{maps}");
}

#[cfg(not(target_os = "linux"))]
fn assert_not_mapped() {}

#[test]
fn failures_are_not_remembered_and_a_success_is() {
    assert_not_mapped();
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();

    let error = load_from("libmpv.so.2".as_ref()).unwrap_err();
    assert!(matches!(error, LibmpvError::RelativePath(_)), "{error}");

    let error = load_from(&dir.join("missing")).unwrap_err();
    assert!(matches!(error, LibmpvError::CannotOpen { .. }), "{error}");

    let old = stub::build(dir, "old", (1, 50), &stub::symbols());
    match load_from(&old).unwrap_err() {
        LibmpvError::UnsupportedVersion { found, .. } => {
            assert_eq!((found.major, found.minor), (1, 50));
        }
        error => panic!("{error}"),
    }
    let error = load_from(&old).unwrap_err().to_string();
    assert!(error.contains("1.50"), "{error}");

    let good = stub::build(dir, "good", (2, 1), &stub::symbols());
    load_from(&good).unwrap();

    // From here on it is the process's libmpv.
    assert!(available());
    assert_eq!(load().unwrap().to_string(), "2.1");
    load_from(&good).unwrap();
    load_from(&dir.join(".").join(good.file_name().unwrap())).unwrap();
    let other = stub::build(dir, "other", (2, 2), &stub::symbols());
    match load_from(&other).unwrap_err() {
        LibmpvError::AlreadyLoaded {
            loaded, requested, ..
        } => assert_eq!((loaded, requested), (good, other)),
        error => panic!("{error}"),
    }
    assert_eq!(load().unwrap().to_string(), "2.1");
}
