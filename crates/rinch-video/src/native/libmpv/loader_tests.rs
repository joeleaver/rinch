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

use stub::Fails;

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
    let dir = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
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
    for (i, version) in [(2, 0), (2, 99)].into_iter().enumerate() {
        let path = stub::build(dir.path(), &format!("ok{i}"), version, &stub::symbols());
        let lib = loader(&[&path]);
        let found = lib.get().unwrap().version;
        assert_eq!((found.major, found.minor), version);
    }
}

/// Client API 1.109 is that of mpv 0.33 and of 0.34, and only the second is
/// accepted. The stub answers `mpv-version` as mpv does.
#[test]
fn a_release_before_0_34_is_an_error_naming_it() {
    let dir = tempfile::tempdir().unwrap();
    for (i, (text, accepted)) in [
        ("mpv 0.33.1", false),
        ("mpv 0.33.0-310-gc9b6bee2a7", false),
        ("mpv UNKNOWN", false),
        ("mpv 0.34.1", true),
        ("mpv v0.34.0-1ubuntu3", true),
    ]
    .into_iter()
    .enumerate()
    {
        let path = stub::build_release(dir.path(), &format!("r{i}"), (1, 109), text);
        let loader = loader(&[&path]);
        match loader.get() {
            Ok(lib) if accepted => assert_eq!(lib.version, MINIMUM),
            Err(LibmpvError::UnsupportedRelease { found, minimum, .. }) if !accepted => {
                assert_eq!((found.as_str(), minimum), (text, (0, 34)));
                let message = loader.get().unwrap_err().to_string();
                assert!(
                    message.contains(text) && message.contains("0.34"),
                    "{message}"
                );
            }
            result => panic!("{text}: {result:?}"),
        }
    }
    // API 2 is not asked: this stub would abort.
    let path = stub::build(dir.path(), "two", (2, 0), &stub::symbols());
    assert!(loader(&[&path]).get().is_ok());
}

/// A library that cannot make or initialize the core it is asked through, or
/// whose core does not answer, is not taken for an unknown release: the error
/// says which step failed and why (#3123). The process's `LC_NUMERIC` is "C",
/// so a core that is not made is not the locale's doing.
#[test]
fn a_library_that_cannot_say_its_release_says_why() {
    let dir = tempfile::tempdir().unwrap();
    for (name, text, fails, expected) in [
        (
            "none",
            "",
            Fails::Nothing,
            "mpv_create failed (out of memory",
        ),
        (
            "init",
            "mpv 0.34.1",
            Fails::Initialize(-1),
            "mpv_initialize failed: error -1",
        ),
        (
            "prop",
            "mpv 0.34.1",
            Fails::GetProperty(-8),
            "mpv-version could not be read: error -8",
        ),
    ] {
        let path = stub::build_release_failing(dir.path(), name, (1, 109), text, fails);
        match loader(&[&path]).get().unwrap_err() {
            LibmpvError::CannotStart { path: of, reason } => {
                assert_eq!(of, path);
                assert!(reason.starts_with(expected), "{name}: {reason}");
            }
            error => panic!("{name}: {error}"),
        }
        let message = loader(&[]).load_from(&path).unwrap_err().to_string();
        assert!(message.contains(expected), "{message}");
    }
}

/// Whether a library at `path` is mapped into this process.
#[cfg(target_os = "linux")]
fn is_mapped(path: &Path) -> bool {
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
    maps.lines()
        .any(|line| line.ends_with(path.to_str().unwrap()))
}

/// A library refused after mpv's code ran (a core was made and destroyed to
/// ask its release) is not unloaded: something it left behind could call into
/// it (#3123). One refused before any of it ran is.
#[cfg(target_os = "linux")]
#[test]
fn a_library_whose_code_ran_is_not_unloaded() {
    let dir = tempfile::tempdir().unwrap();
    // The control: refused by its client API alone, and unloaded.
    let old = stub::build(dir.path(), "unloaded", (1, 50), &[]);
    assert!(loader(&[]).load_from(&old).is_err());
    assert!(!is_mapped(&old), "the control");
    for (name, text, fails) in [
        ("released", "mpv 0.33.1", Fails::Nothing),
        ("failed", "mpv 0.34.1", Fails::Initialize(-1)),
    ] {
        let path = stub::build_release_failing(dir.path(), name, (1, 109), text, fails);
        assert!(loader(&[]).load_from(&path).is_err());
        assert!(is_mapped(&path), "{name}");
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
        // ci-reads: not a read: library names the loader must refuse.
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

/// Opened by name, it is the library of that path. glibc answers a name with a
/// library that is open and has it as its soname, which stands in for one
/// found in a system directory.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn a_library_opened_by_name_is_the_one_at_its_path() {
    let dir = tempfile::tempdir().unwrap();
    let soname = format!("librinch_video_by_name_{}.so.2", std::process::id());
    let path = stub::build_with(
        dir.path(),
        "by_name",
        GOOD,
        &stub::symbols(),
        &[&format!("-Clink-arg=-Wl,-soname,{soname}")],
    );
    let other = stub::build(dir.path(), "other", GOOD, &stub::symbols());
    let loader = loader(&[Path::new(&soname)]);
    assert!(loader.get().is_err(), "control: not found by name yet");
    // SAFETY: its initialisers are those of an empty Rust library.
    let _open = unsafe { libloading::Library::new(&path) }.unwrap();
    let lib = loader.get().unwrap();
    assert_eq!(lib.path, Path::new(&soname));
    assert!(std::ptr::eq(lib, loader.load_from(&path).unwrap()));
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert!(std::ptr::eq(lib, loader.load_from(&link).unwrap()));
    assert!(matches!(
        loader.load_from(&other),
        Err(LibmpvError::AlreadyLoaded { .. })
    ));
}

/// The system's, which is opened by its soname.
#[cfg(target_os = "linux")]
#[test]
fn the_systems_library_is_the_one_at_its_path() {
    let loader = Loader::new(search::candidates);
    let Ok(lib) = loader.get() else {
        assert!(std::env::var_os("RINCH_REQUIRE_LIBMPV").is_none());
        eprintln!("SKIPPED: no libmpv");
        return;
    };
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
    let name = lib.path.to_str().unwrap();
    let path = maps
        .lines()
        .filter_map(|line| line.split_once('/'))
        .map(|(_, path)| PathBuf::from(format!("/{path}")))
        .find(|path| {
            let file = path.file_name().and_then(|n| n.to_str());
            file.is_some_and(|file| file.starts_with(name))
        })
        .expect("the library is mapped");
    let same = loader.load_from(&path);
    assert!(std::ptr::eq(lib, same.unwrap()));
}

/// Each candidate's own reason, not the last one's: a library that is there
/// but lacks a dependency is not "no such file".
#[test]
fn every_candidate_that_cannot_be_opened_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let broken = dir.path().join("broken.so.2");
    std::fs::write(&broken, "not a library").unwrap();
    let missing = dir.path().join("missing.so.1");
    let alone = |path: &Path| match loader(&[]).load_from(path).unwrap_err() {
        LibmpvError::CannotOpen { reason, .. } => reason,
        error => panic!("{error}"),
    };
    let reasons = [alone(&broken), alone(&missing)];
    assert_ne!(reasons[0], reasons[1]);
    let error = loader(&[&broken, &missing]).get().unwrap_err();
    let text = error.to_string();
    for reason in &reasons {
        assert!(text.contains(reason), "{text} lacks {reason}");
    }
    match error {
        LibmpvError::NotFound { tried, .. } => assert_eq!(tried, [broken, missing]),
        error => panic!("{error}"),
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
    // Only a bundle's layout: `Frameworks` beside any other folder a program
    // is in can be anyone's.
    for exe in [
        "/Users/a/Downloads/bin/a",
        "/Users/a/Contents/a",
        "/Users/a/MacOS/a",
        "/Users/a/Contents/MacOS/b/a",
        "/Users/a/Contents/macos/a",
        // A bundle's layout, in a folder that is not an application's (#3123).
        "/Users/a/Downloads/x.zip/Contents/MacOS/a",
        "/Users/a/Downloads/A.bundle/Contents/MacOS/a",
        "/Users/a/Downloads/A.app.d/Contents/MacOS/a",
    ] {
        for path in search::macos_candidates(Some(Path::new(exe))) {
            assert!(!path.starts_with("/Users"), "{exe}: {}", path.display());
        }
    }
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
