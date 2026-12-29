//! No platform cast is made outside `event_host/`.
//!
//! winit's `…Ext…` traits cast a window or an event loop to the backend's own
//! type, and a raw handle names a window only while it lives, on its own
//! thread on some systems. Both fail on a stand-in, silently at run time on
//! the one platform that has the code, so this reads the source of all of
//! them.

use std::path::{Path, PathBuf};

/// The winit types whose extension traits are casts. (`PhysicalKeyExtScancode`
/// is arithmetic on a key code.)
const CAST_TRAITS: &[&str] = &[
    "ActiveEventLoopExt",
    "EventLoopBuilderExt",
    "EventLoopExt",
    "MonitorHandleExt",
    "WindowExt",
];

/// Names of raw handles, and winit's own casts.
const CASTS: &[&str] = &[
    "HasDisplayHandle",
    "HasWindowHandle",
    "RawDisplayHandle",
    "RawWindowHandle",
    "cast_mut",
    "cast_ref",
    "raw_window_handle",
    "rwh_06",
    "rwh_06_display_handle",
    "rwh_06_handle",
    "rwh_06_window_handle",
];

/// What of `line` is a cast that belongs in `event_host/`.
fn cast_in(line: &str) -> Option<&str> {
    let code = line.split("//").next().unwrap_or_default();
    if code.contains("winit::platform::") && code.contains("::*") {
        return Some("a glob import of a platform module");
    }
    code.split(|c: char| !c.is_alphanumeric() && c != '_')
        .find(|word| {
            CASTS.contains(word)
                || CAST_TRAITS.iter().any(|t| {
                    word.strip_prefix(t)
                        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_uppercase()))
                })
        })
}

/// Whether `path` (from `src/`) is code the rule is for: not a test, whose
/// fakes implement winit's traits, nor the Android runtime, which has no
/// winit and keeps its one thread.
fn is_covered(path: &Path) -> bool {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let in_dir = |dir: &str| path.components().any(|c| c.as_os_str() == dir);
    !(name.ends_with("tests")
        || ["fake_os_window", "recording_loop"].contains(&&*name)
        || in_dir("tests")
        || in_dir("event_host")
        || in_dir("android_runtime"))
}

fn sources(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("the source directory") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            sources(&path, into);
        } else if path.extension().is_some_and(|e| e == "rs") {
            into.push(path);
        }
    }
}

/// The text of every file the rule is for.
pub(super) fn covered_sources() -> Vec<String> {
    let src = rinch_core::test_program::manifest_dir().join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    files.retain(|file| is_covered(file.strip_prefix(&src).unwrap()));
    assert!(files.len() > 100, "only {} files read", files.len());
    let read = |file| std::fs::read_to_string(file).expect("a source file");
    files.into_iter().map(read).collect()
}

#[test]
fn no_platform_cast_is_left_outside_the_seam() {
    let src = rinch_core::test_program::manifest_dir().join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    let mut found = Vec::new();
    let mut covered = 0;
    let mut in_the_seam = 0;
    for file in files {
        let path = file.strip_prefix(&src).unwrap();
        let text = std::fs::read_to_string(&file).expect("a source file");
        let casts = text
            .lines()
            .enumerate()
            .filter_map(|(n, line)| Some((n + 1, cast_in(line)?)));
        if is_covered(path) {
            covered += 1;
            found.extend(casts.map(|(n, what)| format!("{}:{n}: {what}", path.display())));
        } else if path.starts_with("shell/event_host/platform") || path.ends_with("platform.rs") {
            in_the_seam += casts.count();
        }
    }
    // Positive controls: the crate was read, and the casts there are were
    // recognised.
    assert!(covered > 100, "only {covered} files read");
    assert!(
        in_the_seam > 20,
        "only {in_the_seam} casts seen in the seam"
    );
    assert!(
        found.is_empty(),
        "make these through `shell::event_host::platform`:\n{}",
        found.join("\n")
    );
}

#[test]
fn a_cast_is_recognised() {
    for cast in [
        "use winit::platform::wayland::WindowExtWayland;",
        "    use winit::platform::x11::{ActiveEventLoopExtX11 as _, X11WindowType};",
        "use winit::platform::startup_notify::WindowExtStartupNotify;",
        "use winit::platform::windows::*;",
        "match window.window_handle().map(HasWindowHandle::window_handle) {",
        "let raw = window.rwh_06_window_handle();",
        "window.cast_ref::<winit_x11::Window>()",
    ] {
        assert!(cast_in(cast).is_some(), "{cast}");
    }
    for plain in [
        "use winit::platform::scancode::PhysicalKeyExtScancode;",
        "use winit::platform::wayland::WindowAttributesWayland;",
        "// winit's `WindowExtWayland` casts",
        "let e = error.downcast_ref::<std::io::Error>();",
        "struct WindowExtra;",
    ] {
        assert_eq!(cast_in(plain), None, "{plain}");
    }
}
