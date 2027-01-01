use super::open_url::check_url;
use super::*;
use std::rc::Rc;

/// #2416: a desktop window other than the main one publishes facts of
/// its own, which its document's code reads; the main window's (the
/// thread's) are what everything else reads, and stay as they were.
#[test]
fn a_window_of_its_own_publishes_and_reads_its_own_facts() {
    publish(WindowFacts {
        size: Some((800.0, 600.0)),
        scale: Some(1.0),
        physical_size: Some((800, 600)),
        focused: Some(true),
        ..Default::default()
    });
    publish_for_window(
        5,
        WindowFacts {
            size: Some((480.0, 600.0)),
            scale: Some(2.0),
            physical_size: Some((960, 1200)),
            focused: Some(false),
            ..Default::default()
        },
    );
    assert_eq!(
        window_size(),
        (800.0, 600.0),
        "no document: the main window"
    );
    {
        let _doc = rinch_core::push_dispatching_doc(5);
        assert_eq!(window_size(), (480.0, 600.0));
        assert_eq!(scale_factor(), 2.0);
        assert_eq!(window_physical_size(), (960, 1200));
        assert!(!window_focused());
    }
    {
        let _doc = rinch_core::push_dispatching_doc(4);
        assert_eq!(
            window_size(),
            (800.0, 600.0),
            "a document with no window of its own"
        );
        assert_eq!(window_physical_size(), (800, 600));
    }
    assert!(
        window_focused(),
        "the other window's focus is not the main window's"
    );
    forget_window(5);
    let _doc = rinch_core::push_dispatching_doc(5);
    assert_eq!(window_size(), (800.0, 600.0), "gone: the main window's");
}

/// #2416: a title is the window's whose document's code set it.
#[cfg(feature = "windowing")]
#[test]
fn a_title_is_taken_by_the_window_whose_code_set_it() {
    let _ = take_stored_title(|_| true);
    set_window_title("main");
    {
        let _doc = rinch_core::push_dispatching_doc(6);
        set_window_title("other");
    }
    assert_eq!(
        take_stored_title(|doc| doc == Some(6)).as_deref(),
        Some("other")
    );
    assert_eq!(take_stored_title(|doc| doc == Some(6)), None, "taken once");
    assert_eq!(
        take_stored_title(|doc| doc != Some(6)).as_deref(),
        Some("main")
    );
}

/// #2095: `set_vsync` answers from the outcomes the shell published, is
/// `Pending` before a window, and `presentation` follows the request.
/// One test: the setting is process-wide.
#[cfg(feature = "windowing")]
#[test]
fn set_vsync_answers_what_the_surface_will_do() {
    let _lock = VSYNC_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_vsync(true);
    publish_pacing(None);
    assert!(vsync(), "on by default");
    assert_eq!(presentation(), Presentation::Pending);
    assert_eq!(set_vsync(false), Presentation::Pending, "no window yet");
    assert!(!vsync(), "stored for the window to take");

    // A surface with `Mailbox` and no `Immediate`.
    publish_pacing(Some(PacingOutcomes {
        on: Presentation::Vsync,
        off: Presentation::Mailbox,
    }));
    assert_eq!(presentation(), Presentation::Mailbox, "the stored request");
    assert_eq!(set_vsync(true), Presentation::Vsync);
    assert_eq!(set_vsync(false), Presentation::Mailbox);

    // The software renderer.
    publish_pacing(Some(PacingOutcomes::UNSUPPORTED));
    assert_eq!(presentation(), Presentation::Unsupported);
    assert_eq!(set_vsync(true), Presentation::Unsupported);
    assert!(vsync());

    // Hidden: nothing presents until it is shown.
    publish_pacing(None);
    assert_eq!(presentation(), Presentation::Pending);
    assert_eq!(set_vsync(true), Presentation::Pending);

    // `vsync()` is reactive (review of #2104): an effect reading it runs
    // again on a request made on the UI thread.
    let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = seen.clone();
    let _effect = rinch_core::Effect::new(move || log.borrow_mut().push(vsync()));
    set_vsync(false);
    set_vsync(false);
    set_vsync(true);
    assert_eq!(*seen.borrow(), [true, false, true]);

    // Shutdown forgets the outcomes.
    publish_pacing(Some(PacingOutcomes::UNSUPPORTED));
    clear_pacing();
    assert_eq!(set_vsync(true), Presentation::Pending);
}

#[test]
fn a_url_needs_a_scheme_and_no_leading_dash() {
    for ok in [
        "https://example.com/a?b=c&d",
        "mailto:a@b.c",
        "file:///tmp/x",
        "x-app+v1.2:thing",
        "js:x",
        "datax:y",
    ] {
        assert_eq!(check_url(ok), Ok(()), "{ok}");
    }
    for bad in [
        "",
        "example.com",
        "-https://x",
        "--help",
        "1http://x",
        ":nothing",
        "ht tp://x",
        "https://x\ny",
        "https://x\0",
        "C:\\Windows\\System32\\calc.exe",
        "c:/Windows/notepad.exe",
        "z:thing",
    ] {
        assert_eq!(open_url(bad), Err(OpenUrlError::Invalid), "{bad:?}");
    }
}

#[test]
fn script_schemes_are_refused_in_any_case() {
    for bad in [
        "javascript:alert(1)",
        "JavaScript:alert(localStorage.x)",
        "vbscript:msgbox(1)",
        "VBSCRIPT:x",
        "data:text/html,<script>alert(1)</script>",
        "DATA:text/html;base64,PHNjcmlwdD4=",
    ] {
        assert_eq!(open_url(bad), Err(OpenUrlError::ScriptScheme), "{bad:?}");
    }
}

/// The launcher is started with the URL as its one argument, unquoted and
/// unsplit, and `open_url` returns before it exits.
#[cfg(all(unix, not(target_os = "android"), not(target_os = "macos")))]
#[test]
fn the_launcher_gets_the_url_as_its_one_argument() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("rinch-open-url-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("args");
    let script = dir.join("fake-xdg-open");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nsleep 1\nprintf '%s|' \"$#\" \"$@\" > {}.tmp && mv {0}.tmp {0}\n",
            out.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

    let url = "https://example.com/a b?c=1&d='x'";
    let started = std::time::Instant::now();
    platform::launch(script.as_os_str(), url).unwrap();
    assert!(
        started.elapsed() < std::time::Duration::from_millis(900),
        "open_url waited for the launcher"
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !out.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let args = std::fs::read_to_string(&out).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(args, format!("1|{url}|"));
}

#[cfg(all(unix, not(target_os = "android"), not(target_os = "macos")))]
#[test]
fn a_launcher_that_cannot_start_is_an_error() {
    let missing = std::ffi::OsStr::new("/nonexistent/rinch-no-such-launcher");
    assert!(matches!(
        platform::launch(missing, "https://example.com"),
        Err(OpenUrlError::Launch(_))
    ));
}

/// A reader runs again for a published change, once per batch, and not
/// for an equal value.
#[test]
fn readers_rerun_for_a_change_and_not_for_an_equal_value() {
    let runs = Rc::new(Cell::new(0));
    let seen = Rc::new(Cell::new((0.0, (0.0, 0.0), (1, 1), true)));
    let _effect = {
        let (runs, seen) = (runs.clone(), seen.clone());
        rinch_core::Effect::new(move || {
            runs.set(runs.get() + 1);
            seen.set((
                scale_factor(),
                window_size(),
                window_physical_size(),
                window_focused(),
            ));
        })
    };
    assert_eq!(runs.get(), 1);
    assert_eq!(seen.get(), (1.0, (0.0, 0.0), (0, 0), false));

    publish(WindowFacts {
        scale: Some(1.5),
        size: Some((640.0, 480.0)),
        physical_size: Some((960, 720)),
        focused: Some(true),
        ..Default::default()
    });
    assert_eq!(runs.get(), 2, "one run for four changes in one batch");
    assert_eq!(seen.get(), (1.5, (640.0, 480.0), (960, 720), true));

    publish(WindowFacts {
        scale: Some(1.5),
        size: Some((640.0, 480.0)),
        physical_size: Some((960, 720)),
        focused: Some(true),
        ..Default::default()
    });
    assert_eq!(runs.get(), 2, "equal values wake nothing");

    publish(WindowFacts {
        focused: Some(false),
        ..WindowFacts::default()
    });
    assert_eq!(runs.get(), 3);
    assert_eq!(seen.get(), (1.5, (640.0, 480.0), (960, 720), false));

    publish(WindowFacts {
        physical_size: Some((961, 720)),
        ..WindowFacts::default()
    });
    assert_eq!(runs.get(), 4, "the physical size alone wakes its readers");
    assert_eq!(seen.get(), (1.5, (640.0, 480.0), (961, 720), false));
}

/// A bar that adds the two up must stand on the keyboard, not above it by the
/// home indicator's strip.
#[test]
fn the_keyboard_takes_the_safe_areas_bottom() {
    let phone = SafeAreaInsets {
        top: 62.0,
        bottom: 34.0,
        ..Default::default()
    };
    assert_eq!(phone.above_keyboard(0.0), phone);
    let up = phone.above_keyboard(336.0);
    assert_eq!((up.top, up.bottom), (62.0, 0.0));
    assert_eq!(phone.above_keyboard(20.0).bottom, 14.0);
}

#[test]
fn the_keyboard_inset_is_zero_until_published() {
    assert_eq!(keyboard_inset(), 0.0);
    publish(WindowFacts {
        keyboard: Some(336.0),
        ..Default::default()
    });
    assert_eq!(keyboard_inset(), 336.0);
    publish(WindowFacts::default());
    assert_eq!(keyboard_inset(), 336.0, "left as it is");
    publish(WindowFacts {
        keyboard: Some(0.0),
        ..Default::default()
    });
    assert_eq!(keyboard_inset(), 0.0);
}
