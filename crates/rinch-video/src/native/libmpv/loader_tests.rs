//! The loader, against libraries compiled here. None of these needs a libmpv.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Barrier, OnceLock};

use super::ffi::Symbols;
use super::loader::{Loader, MINIMUM};
use super::search;
use crate::LibmpvError;

#[path = "../../../tests/support/stub.rs"]
mod stub;

const GOOD: (u32, u32) = (2, 2);

thread_local! {
    static CANDIDATES: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

/// A loader whose system libraries are `paths`, for this thread.
fn loader(paths: &[&Path]) -> Loader {
    CANDIDATES.set(paths.iter().map(|path| path.to_path_buf()).collect());
    Loader::new(|| CANDIDATES.with_borrow(Vec::clone))
}

#[test]
fn the_stubs_have_every_symbol() {
    assert_eq!(stub::symbols(), Symbols::NAMES);
}

#[test]
fn no_library_is_an_error_that_is_not_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let loader = loader(&[&dir.path().join("a"), &dir.path().join("b")]);
    for _ in 0..2 {
        match loader.get().unwrap_err() {
            LibmpvError::NotFound { tried, reason } => {
                assert_eq!(tried.len(), 2);
                assert!(!reason.is_empty());
            }
            error => panic!("{error}"),
        }
    }
    // Installed meanwhile.
    let good = stub::build(dir.path(), "good", GOOD, &stub::symbols());
    CANDIDATES.set(vec![good.clone()]);
    assert_eq!(loader.get().unwrap().path, good);
}

/// A bare name is not looked up in the current directory, which for a test is
/// the crate's folder.
#[test]
fn a_bare_name_is_not_found_in_the_current_directory() {
    let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let good = stub::build(dir.path(), "good", GOOD, &stub::symbols());
    let name = format!(
        "rinch_video_bare_{}{}",
        std::process::id(),
        std::env::consts::DLL_SUFFIX
    );
    struct Remove(PathBuf);
    impl Drop for Remove {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let here = Remove(std::env::current_dir().unwrap().join(&name));
    std::fs::copy(&good, &here.0).unwrap();
    let error = loader(&[Path::new(&name)]).get().unwrap_err();
    assert!(matches!(error, LibmpvError::NotFound { .. }), "{error}");
    // Control: it is a library that loads.
    loader(&[]).load_from(&here.0).unwrap();
}

#[test]
fn a_missing_function_is_an_error_naming_it() {
    let dir = tempfile::tempdir().unwrap();
    for (i, missing) in stub::symbols().into_iter().enumerate() {
        let present: Vec<_> = stub::symbols()
            .into_iter()
            .filter(|symbol| *symbol != missing)
            .collect();
        let partial = stub::build(dir.path(), &format!("partial{i}"), GOOD, &present);
        match loader(&[&partial]).get().unwrap_err() {
            LibmpvError::MissingSymbol { symbol, path } => {
                assert_eq!((symbol, &path), (missing, &partial));
            }
            error => panic!("{error}"),
        }
    }
}

#[test]
fn a_library_that_is_not_mpv_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let other = stub::compile(dir.path(), "other", "");
    let error = loader(&[&other]).get().unwrap_err();
    assert!(
        matches!(
            error,
            LibmpvError::MissingSymbol {
                symbol: "mpv_client_api_version",
                ..
            }
        ),
        "{error}"
    );
    let text = dir.path().join("text.so");
    std::fs::write(&text, "not a library").unwrap();
    let error = loader(&[]).load_from(&text).unwrap_err();
    assert!(matches!(error, LibmpvError::CannotOpen { .. }), "{error}");
}

/// The version is checked before the functions: an old library lacks some.
#[test]
fn an_unsupported_version_is_an_error_naming_it() {
    let dir = tempfile::tempdir().unwrap();
    for (i, version) in [(1, 108), (0, 200), (3, 0)].into_iter().enumerate() {
        let path = stub::build(dir.path(), &format!("v{i}"), version, &[]);
        let error = loader(&[&path]).get().unwrap_err();
        match &error {
            LibmpvError::UnsupportedVersion { found, minimum, .. } => {
                assert_eq!((found.major, found.minor), version);
                assert_eq!(*minimum, MINIMUM);
            }
            error => panic!("{error}"),
        }
        let text = error.to_string();
        assert!(text.contains(&format!("{}.{}", version.0, version.1)));
    }
    for (i, version) in [(1, 109), (2, 0), (2, 99)].into_iter().enumerate() {
        let path = stub::build(dir.path(), &format!("ok{i}"), version, &stub::symbols());
        let lib = loader(&[&path]);
        let found = lib.get().unwrap().version;
        assert_eq!((found.major, found.minor), version);
    }
}

#[test]
fn an_old_library_then_a_good_one() {
    let dir = tempfile::tempdir().unwrap();
    let old = stub::build(dir.path(), "old", (1, 50), &[]);
    let good = stub::build(dir.path(), "good", GOOD, &stub::symbols());
    // One after the other, from paths.
    let paths = loader(&[]);
    assert!(paths.load_from(&old).is_err());
    assert!(paths.load_from(&old).is_err());
    assert_eq!(paths.load_from(&good).unwrap().path, good);
    // In one search.
    assert_eq!(loader(&[&old, &good]).get().unwrap().path, good);
    // An unusable one is what is reported, rather than that others are absent.
    let error = loader(&[&old, Path::new("/nonexistent/libmpv.so.1")])
        .get()
        .unwrap_err();
    assert!(
        matches!(error, LibmpvError::UnsupportedVersion { .. }),
        "{error}"
    );
}

#[test]
fn a_relative_path_is_refused_even_with_a_library_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let good = stub::build(dir.path(), "good", GOOD, &stub::symbols());
    let loader = loader(&[]);
    let refused = || {
        for path in ["", "libmpv.so.2", "./libmpv.so.2", "../libmpv.so.2"] {
            assert_eq!(
                loader.load_from(path.as_ref()).unwrap_err(),
                LibmpvError::RelativePath(path.into())
            );
        }
    };
    refused();
    loader.load_from(&good).unwrap();
    refused();
}

#[test]
fn the_first_library_stays() {
    let dir = tempfile::tempdir().unwrap();
    let first = stub::build(dir.path(), "first", GOOD, &stub::symbols());
    let second = stub::build(dir.path(), "second", GOOD, &stub::symbols());
    let loader = loader(&[&second]);
    let lib = loader.load_from(&first).unwrap();
    assert!(std::ptr::eq(lib, loader.get().unwrap()), "not the system's");
    assert!(std::ptr::eq(lib, loader.load_from(&first).unwrap()));
    for path in [second, dir.path().join("missing")] {
        assert_eq!(
            loader.load_from(&path).unwrap_err(),
            LibmpvError::AlreadyLoaded {
                loaded: first.clone(),
                requested: path,
            }
        );
    }
    #[cfg(unix)]
    {
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&first, &link).unwrap();
        assert!(std::ptr::eq(lib, loader.load_from(&link).unwrap()));
    }
}

#[test]
fn threads_loading_at_once_load_once() {
    static SEARCHES: AtomicUsize = AtomicUsize::new(0);
    static GOOD_PATH: OnceLock<PathBuf> = OnceLock::new();
    let dir = tempfile::tempdir().unwrap();
    GOOD_PATH
        .set(stub::build(dir.path(), "good", GOOD, &stub::symbols()))
        .unwrap();
    let loader = Loader::new(|| {
        SEARCHES.fetch_add(1, Ordering::SeqCst);
        // Long enough for the others to arrive.
        std::thread::sleep(std::time::Duration::from_millis(100));
        vec![GOOD_PATH.get().unwrap().clone()]
    });
    let barrier = Barrier::new(8);
    let libs: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    std::ptr::from_ref(loader.get().unwrap()).addr()
                })
            })
            .collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert!(libs.iter().all(|lib| *lib == libs[0]));
    assert_eq!(SEARCHES.load(Ordering::SeqCst), 1);
}

#[test]
fn threads_loading_different_libraries_agree_on_one() {
    let dir = tempfile::tempdir().unwrap();
    let paths: Vec<_> = (0..4)
        .map(|i| stub::build(dir.path(), &format!("lib{i}"), GOOD, &stub::symbols()))
        .collect();
    let loader = loader(&[]);
    let barrier = Barrier::new(paths.len());
    let results: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = paths
            .iter()
            .map(|path| {
                scope.spawn(|| {
                    barrier.wait();
                    loader.load_from(path).map(|lib| lib.path.clone())
                })
            })
            .collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let winner = loader.get().unwrap().path.clone();
    let mut wins = 0;
    for (path, result) in paths.into_iter().zip(results) {
        match result {
            Ok(loaded) => {
                assert_eq!((&loaded, &path), (&winner, &winner));
                wins += 1;
            }
            Err(error) => assert_eq!(
                error,
                LibmpvError::AlreadyLoaded {
                    loaded: winner.clone(),
                    requested: path,
                }
            ),
        }
    }
    assert_eq!(wins, 1);
}

#[test]
fn macos_is_searched_by_absolute_path_only() {
    let exe = Path::new("/Applications/A.app/Contents/MacOS/a");
    let found = search::macos_candidates(Some(exe));
    assert!(found[0].starts_with("/Applications/A.app/Contents/Frameworks"));
    for exe in [None, Some(exe), Some(Path::new("a")), Some(Path::new("/a"))] {
        for path in search::macos_candidates(exe) {
            // Not `is_absolute`, which asks for a drive on Windows.
            assert!(path.has_root(), "{exe:?}: {}", path.display());
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn linux_is_searched_by_soname() {
    let names = search::candidates();
    assert_eq!(names, ["libmpv.so.2", "libmpv.so.1"].map(PathBuf::from));
}
