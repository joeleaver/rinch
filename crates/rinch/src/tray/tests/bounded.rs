use super::*;

/// Issue #1057: `run_bounded` returns within its bound when the work
/// hangs, and hands the result the work produces afterwards to `on_late`
/// instead of dropping it unseen (which, for a ksni handle, would leave a
/// late icon on the panel with its callbacks already released).
#[test]
fn a_bounded_run_that_outlasts_its_bound_times_out_and_hands_the_result_on() {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (late_tx, late_rx) = mpsc::channel::<u32>();
    let (ret_tx, ret_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let t0 = Instant::now();
        let r = run_bounded(
            "bounded-test",
            Duration::from_millis(200),
            move || {
                let _ = release_rx.recv();
                7u32
            },
            move |late| {
                let _ = late_tx.send(late);
            },
        );
        let _ = ret_tx.send((r, t0.elapsed()));
    });
    let (r, took) = ret_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("run_bounded returned while the work was still blocked");
    assert!(matches!(r, Err(BoundedError::TimedOut(_))), "{r:?}");
    assert!(took >= Duration::from_millis(200), "{took:?}");
    assert!(late_rx.try_recv().is_err(), "nothing is late yet");
    release_tx.send(()).unwrap();
    assert_eq!(
        late_rx.recv_timeout(Duration::from_secs(5)),
        Ok(7),
        "the late result reaches on_late"
    );
}

/// Issue #1057: work that finishes inside the bound is returned, not handed
/// to `on_late`, and a panic is reported at once rather than at the bound.
#[test]
fn a_bounded_run_returns_a_prompt_result_and_a_prompt_panic() {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let (late_tx, late_rx) = mpsc::channel::<u32>();
    let r = run_bounded(
        "bounded-test",
        Duration::from_secs(5),
        || {
            std::thread::sleep(Duration::from_millis(50));
            11u32
        },
        move |late| {
            let _ = late_tx.send(late);
        },
    );
    assert_eq!(r.ok(), Some(11));
    assert!(late_rx.recv_timeout(Duration::from_millis(200)).is_err());

    let t0 = Instant::now();
    let r = run_bounded(
        "bounded-test",
        Duration::from_secs(5),
        || -> u32 { panic!("expected panic in a bounded-run test") },
        |_| {},
    );
    assert!(matches!(r, Err(BoundedError::Panicked)), "{r:?}");
    assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
}

/// Issue #1057, review F1: a tray service whose setup finishes after the
/// build gave up is shut down, not merely dropped — ksni's handle does not
/// stop the service on drop, so dropping it left the icon up with its
/// callbacks already released (measured live on a private bus).
#[test]
fn a_tray_service_that_arrives_after_the_build_gave_up_is_shut_down() {
    use std::sync::mpsc;
    use std::time::Duration;

    struct Late(mpsc::Sender<()>);
    impl TrayService for Late {
        fn shutdown(&self) -> Shutdown {
            let _ = self.0.send(());
            Shutdown::Closed
        }
    }

    let (shut_tx, shut_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let r = spawn_bounded(Duration::from_millis(50), move || {
        let _ = release_rx.recv();
        Ok::<_, ()>(Late(shut_tx))
    });
    assert!(
        matches!(r, Err(BoundedError::TimedOut(w)) if w == Duration::from_millis(50)),
        "{:?}",
        r.as_ref().err()
    );
    assert_eq!(
        r.err().map(|e| e.to_string()).as_deref(),
        Some("the status notifier watcher did not answer within 0.1 s")
    );
    assert!(shut_rx.try_recv().is_err(), "nothing has arrived yet");
    release_tx.send(()).unwrap();
    assert_eq!(
        shut_rx.recv_timeout(Duration::from_secs(5)),
        Ok(()),
        "the late service was not shut down"
    );
}

/// Issue #1057, live on a private bus: building a tray while the watcher
/// holds its name but never answers `RegisterStatusNotifierItem` returns
/// an error within the bound, and keeps none of the menu's callbacks. At
/// 2fa50a2f `build()` never returned (the watchdog below fired).
///
/// Recipe as for the drop test above, with the watcher started as
/// `hung_sni_watcher.py --hang-first`. On a healthy session bus it fails
/// (the build succeeds), which is its positive control.
#[test]
#[ignore = "needs a private bus running tests/fixtures/hung_sni_watcher.py --hang-first"]
fn live_building_a_tray_under_a_hung_watcher_is_bounded() {
    use std::time::{Duration, Instant};

    let before = crate::menu::callback_count();
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(12));
        eprintln!("HUNG: build() is still blocked after 12 s");
        std::process::exit(3);
    });
    let t0 = Instant::now();
    let built = TrayIconBuilder::new()
        .with_menu(Menu::new().item(MenuItem::new("p").on_click(|| {})))
        .build();
    let took = t0.elapsed();
    eprintln!("build returned after {took:?}: {:?}", built.as_ref().err());
    assert!(
        built.is_err(),
        "the build cannot succeed under a hung watcher"
    );
    assert!(took < BUILD_WAIT + Duration::from_secs(1), "{took:?}");
    assert_eq!(
        crate::menu::callback_count(),
        before,
        "a failed build keeps no callbacks"
    );
}
