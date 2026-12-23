use super::*;

/// #1788 review: a rebuild whose first device request fails (a driver
/// reset still recovering) tries again after the first delay, and the
/// window is rebuilt then; nothing is decided by the startup rule.
#[test]
fn a_rebuild_whose_first_try_fails_tries_again_and_succeeds() {
    let t0 = Instant::now();
    let mut rebuild = GpuRebuild::new(vec![WindowRole::Main], vec![WindowRole::Main], t0);
    let mut tries = Vec::new();
    // The injected failure: the first request finds no device.
    let mut device_back = false;
    let mut try_window = |role: WindowRole, last: bool, tries: &mut Vec<_>| {
        tries.push((role, last));
        let ok = device_back;
        device_back = true;
        ok
    };
    assert!(!rebuild.run(t0, |r, l| try_window(r, l, &mut tries)));
    assert!(
        rebuild.awaits(WindowRole::Main),
        "it waits, painting nothing"
    );
    assert_eq!(rebuild.next(), t0 + GPU_REBUILD_FIRST_DELAY);
    // Not before its time.
    assert!(
        !rebuild.run(t0 + Duration::from_millis(50), |r, l| try_window(
            r, l, &mut tries
        ))
    );
    assert!(rebuild.run(t0 + GPU_REBUILD_FIRST_DELAY, |r, l| try_window(
        r, l, &mut tries
    )));
    assert!(!rebuild.awaits(WindowRole::Main));
    assert_eq!(
        tries,
        [(WindowRole::Main, false), (WindowRole::Main, false)],
        "two tries, neither by the startup rule"
    );
}

/// A device that never comes back: the waits double up to a second, and
/// once the limit has passed the last try is by the startup rule, which
/// settles the window.
#[test]
fn a_rebuild_that_keeps_failing_ends_with_the_startup_rule_at_the_limit() {
    let t0 = Instant::now();
    let mut rebuild = GpuRebuild::new(vec![WindowRole::Main], Vec::new(), t0);
    let mut waits = Vec::new();
    let mut now = t0;
    let mut lasts = Vec::new();
    loop {
        let done = rebuild.run(now, |_, last| {
            lasts.push(last);
            last
        });
        if done {
            break;
        }
        waits.push(rebuild.next() - now);
        now = rebuild.next();
        assert!(waits.len() < 20, "the rebuild ends");
    }
    let ms = |v: u64| Duration::from_millis(v);
    assert_eq!(
        waits,
        [
            ms(100),
            ms(200),
            ms(400),
            ms(800),
            ms(1000),
            ms(1000),
            ms(1000),
            ms(500)
        ]
    );
    assert_eq!(now, t0 + GPU_REBUILD_LIMIT, "the last try is at the limit");
    assert_eq!(lasts.iter().filter(|l| **l).count(), 1);
    assert!(*lasts.last().unwrap(), "and it is the startup rule's");
}

/// #1788 re-review: a window shown during the recovery (a tray app hidden
/// at the loss) whose first device request fails does not take the
/// startup rule (a panic, or software for good): it waits, the rebuild
/// takes it, and it is built on the new device at the rebuild's next try.
#[test]
fn a_window_shown_during_the_recovery_waits_and_is_rebuilt_on_the_new_device() {
    fn component(scope: &mut RenderScope) -> NodeHandle {
        scope.create_element("div")
    }
    let mut rt = RinchRuntime::new("t", 800, 600, component, &[]);
    let t0 = Instant::now();
    note_retired(t0);
    let shown = t0 + Duration::from_millis(300);
    // The show's request: the driver is still resetting.
    let started = rt.main.start_renderer_with(
        shown,
        |_| Err::<&str, _>("no adapter yet".to_string()),
        |_| panic!("the startup rule decided during the recovery"),
        "waiting",
    );
    assert_eq!(started, "waiting");
    assert!(rt.awaits_gpu(WindowRole::Main), "it paints nothing");

    rt.adopt_waiting_windows(shown);
    let rebuild = rt.gpu_rebuild.as_mut().expect("the rebuild takes it");
    assert!(rebuild.awaits(WindowRole::Main));
    assert_eq!(rebuild.next(), shown + GPU_REBUILD_FIRST_DELAY);
    let mut tries = Vec::new();
    // The device is back at the next try.
    let done = rebuild.run(shown + GPU_REBUILD_FIRST_DELAY, |role, last| {
        tries.push((role, last));
        true
    });
    assert!(done);
    assert_eq!(
        tries,
        [(WindowRole::Main, false)],
        "tried, not by the startup rule"
    );
    assert!(!rt.main.awaits_gpu, "taken by the rebuild");
}

/// Outside a recovery the startup rule is the one that decides.
#[test]
fn outside_a_recovery_a_window_takes_the_startup_rule() {
    fn component(scope: &mut RenderScope) -> NodeHandle {
        scope.create_element("div")
    }
    let mut rt = RinchRuntime::new("t", 800, 600, component, &[]);
    let t0 = Instant::now();
    note_retired(t0);
    let started = rt.main.start_renderer_with(
        t0 + GPU_REBUILD_LIMIT,
        |_| -> Result<&str, String> { panic!("tried during no recovery") },
        |_| "startup rule",
        "waiting",
    );
    assert_eq!(started, "startup rule");
    assert!(!rt.awaits_gpu(WindowRole::Main));
}

/// #2824: a hidden window the app prepares during the recovery
/// (`prepare_current_window`) whose first device request fails does not
/// take the startup rule (a frame prepared with software, or none where
/// the show would panic): it waits, the rebuild takes it, a later try
/// builds its renderer, and the rebuild's end prepares it again on it.
#[test]
fn a_window_prepared_during_the_recovery_waits_and_is_rebuilt_on_the_new_device() {
    use super::super::main_window::OffscreenStart;
    use crate::shell::renderer::Renderer;
    fn component(scope: &mut RenderScope) -> NodeHandle {
        scope.create_element("div")
    }
    // `Auto` (the startup rule falls back) and `Gpu` (it panics at the
    // show) alike.
    for choice in [Renderer::Auto, Renderer::Gpu] {
        let mut rt = RinchRuntime::new("t", 800, 600, component, &[]);
        let t0 = Instant::now();
        note_retired(t0);
        let prepared = t0 + Duration::from_millis(300);
        // The preparation's request: the driver is still resetting.
        let started = rt.main.start_offscreen_with(prepared, choice, false, |_| {
            Err::<&str, _>("no adapter yet".to_string().into())
        });
        assert_eq!(started, OffscreenStart::Waits, "{choice:?}");
        assert!(rt.awaits_gpu(WindowRole::Main), "{choice:?}");
        // What `prepare_hidden_as` records after it.
        rt.main.prepared = Some((1.5, 0));

        rt.adopt_waiting_windows(prepared);
        let mut rebuild = rt.gpu_rebuild.take().expect("the rebuild takes it");
        assert!(rebuild.awaits(WindowRole::Main), "{choice:?}");
        assert!(!rt.main.awaits_gpu, "taken by the rebuild");
        // The rebuild's first try fails too; the second finds the device.
        let mut sizes = Vec::new();
        let mut device_back = false;
        let mut try_hidden = |w: &mut ShellWindow, last: bool| {
            let back = std::mem::replace(&mut device_back, true);
            match w.rebuild_hidden_with(last, |physical| {
                sizes.push(physical);
                if back {
                    Ok("renderer")
                } else {
                    Err("still resetting".to_string().into())
                }
            }) {
                Ok(built) => {
                    assert_eq!(built, Some("renderer"), "{choice:?}");
                    true
                }
                Err(_) => false,
            }
        };
        let at = rebuild.next();
        assert!(!rebuild.run(at, |_, last| try_hidden(&mut rt.main, last)));
        assert!(rebuild.awaits(WindowRole::Main), "it waits again");
        let at = rebuild.next();
        assert!(rebuild.run(at, |_, last| try_hidden(&mut rt.main, last)));
        assert_eq!(sizes.len(), 2, "two tries, {choice:?}");
        // At the scale the preparation was painted at.
        let laid_out = rt.main.laid_out_size().unwrap_or((1, 1));
        let expect = (
            ((laid_out.0 as f64 * 1.5).round() as u32).max(1),
            ((laid_out.1 as f64 * 1.5).round() as u32).max(1),
        );
        assert_eq!(sizes[1], expect);
    }
}

/// #2824: outside a recovery the preparation keeps the startup rule: with
/// software where the show falls back, nothing where it panics; and a
/// hidden window that was not prepared waits for no renderer.
#[test]
fn outside_a_recovery_the_preparation_takes_the_startup_rule() {
    use super::super::main_window::OffscreenStart;
    use crate::shell::renderer::Renderer;
    fn component(scope: &mut RenderScope) -> NodeHandle {
        scope.create_element("div")
    }
    let mut rt = RinchRuntime::new("t", 800, 600, component, &[]);
    let t0 = Instant::now();
    note_retired(t0);
    let after = t0 + GPU_REBUILD_LIMIT;
    let fail = |_: &mut ShellWindow| Err::<&str, _>("no adapter".to_string().into());
    assert_eq!(
        rt.main
            .start_offscreen_with(after, Renderer::Auto, false, fail),
        OffscreenStart::Software
    );
    assert_eq!(
        rt.main
            .start_offscreen_with(after, Renderer::Gpu, false, fail),
        OffscreenStart::Nothing
    );
    assert_eq!(
        rt.main
            .start_offscreen_with(after, Renderer::Auto, true, fail),
        OffscreenStart::Nothing,
        "a device the app configured"
    );
    assert!(!rt.awaits_gpu(WindowRole::Main));
    // Never prepared: settled at once, nothing built.
    let built = rt
        .main
        .rebuild_hidden_with(false, |_| -> Result<&str, _> { panic!("built") });
    assert_eq!(built, Ok(None));
}

/// #2891: a window closed while the rebuild still waits for it (pending,
/// and among the lost frames) is skipped; it used to panic in
/// `RinchRuntime::w` ("an event for an open window").
#[test]
fn a_window_closed_during_the_rebuild_is_skipped() {
    fn component(scope: &mut RenderScope) -> NodeHandle {
        scope.create_element("div")
    }
    let mut rt = RinchRuntime::new("t", 800, 600, component, &[]);
    let t0 = Instant::now();
    let gone = WindowRole::Other(4242);
    rt.gpu_rebuild = Some(GpuRebuild::new(
        vec![gone],
        vec![gone, WindowRole::DevTools],
        t0,
    ));
    rt.run_gpu_rebuild(t0);
    assert!(rt.gpu_rebuild.is_none(), "settled");
    // And a closed main window.
    rt.main_closed = true;
    rt.gpu_rebuild = Some(GpuRebuild::new(
        vec![WindowRole::Main],
        vec![WindowRole::Main],
        t0,
    ));
    rt.main.prepared = Some((1.0, 0));
    rt.run_gpu_rebuild(t0);
    assert!(rt.gpu_rebuild.is_none(), "settled");
}

/// #2891: the rebuild's end prepares a hidden window again on the
/// renderer the rebuild built it, though no window published a device
/// (`try_new_offscreen` publishes none, and every window is hidden).
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_device_loss_a_prepared_hidden_window_is_prepared_again_on_its_rebuilt_renderer_2891() {
    use crate::shell::renderer::Renderer;
    fn component(scope: &mut RenderScope) -> NodeHandle {
        scope.create_element("div")
    }
    let prepared_frames = |rt: &RinchRuntime| {
        rt.main
            .app
            .doc
            .as_ref()
            .expect("mounted")
            .borrow()
            .tree
            .perf
            .prepared()
    };
    let mut rt = RinchRuntime::new("t", 800, 600, component, &[]);
    rt.main.app.mount_component(800.0, 600.0);
    // As a preparation during the recovery leaves it: waiting, nothing
    // parked (the request for a device failed).
    rt.main.prepared = Some((1.0, 0));
    rt.main.prepared_with = Renderer::Gpu;
    rt.main.awaits_gpu = true;
    let now = Instant::now();
    note_retired(now);
    rt.adopt_waiting_windows(now);
    let before = prepared_frames(&rt);
    rt.run_gpu_rebuild(now + Duration::from_millis(200));
    assert!(rt.gpu_rebuild.is_none(), "rebuilt");
    assert!(rt.main.parked_renderer.is_some(), "on the GPU, parked");
    assert_eq!(prepared_frames(&rt), before + 1, "prepared again");
}

/// #2896: a hidden prepared window is rebuilt only after the shown ones
/// (whatever their order of roles), so it shares the device a shown
/// window publishes; while a shown window still waits for the GPU, the
/// hidden one is not tried, and at the limit both are.
#[test]
fn hidden_windows_are_rebuilt_after_the_shown_ones() {
    let t0 = Instant::now();
    let shown = WindowRole::Other(7);
    let hidden = WindowRole::Main;
    let mut rebuild = GpuRebuild::new(vec![hidden, shown], vec![hidden, shown], t0);
    let mut tries = Vec::new();
    // The first try: the GPU is not back for the shown window.
    assert!(!rebuild.run_shown_first(t0, &[shown], |role, last| {
        tries.push((role, last));
        false
    }));
    assert_eq!(tries, [(shown, false)], "the hidden one is not tried");
    assert!(rebuild.awaits(hidden) && rebuild.awaits(shown));
    // The second: back; the shown window publishes, then the hidden one.
    tries.clear();
    let at = rebuild.next();
    assert!(rebuild.run_shown_first(at, &[shown], |role, last| {
        tries.push((role, last));
        true
    }));
    assert_eq!(tries, [(shown, false), (hidden, false)]);

    // At the limit every window is tried, by the startup rule.
    let mut rebuild = GpuRebuild::new(vec![hidden, shown], Vec::new(), t0);
    tries.clear();
    assert!(
        rebuild.run_shown_first(t0 + GPU_REBUILD_LIMIT, &[shown], |role, last| {
            tries.push((role, last));
            role == hidden || last
        })
    );
    assert_eq!(tries, [(shown, true), (hidden, true)]);
}

/// Takes the device other tests published out of the way, so that a renderer
/// makes its own, and publishes it again when dropped.
struct NoSharedDevice(Option<(wgpu::Instance, crate::shell::desktop::GpuHandle)>);

impl NoSharedDevice {
    fn new() -> Self {
        let stack = GPU.stack();
        GPU.retire();
        Self(stack)
    }
}

impl Drop for NoSharedDevice {
    fn drop(&mut self) {
        if let Some((instance, handle)) = self.0.take() {
            GPU.publish(instance, handle);
        }
        GPU.take_announcement();
    }
}

/// A hidden window prepared on a device of its own, which only its renderer's
/// watch hears of: once that is lost the loop's look at the window's frames
/// leaves the device alone and waits for nothing, and the next preparation
/// builds another renderer.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_device_loss_of_a_prepared_windows_own_device() {
    use crate::device_life::probe;
    use crate::shell::renderer::Renderer;
    use std::sync::atomic::Ordering;
    let _presenting = crate::render_surface::compositor_routing_tests::presenting_lock();
    let _alone = NoSharedDevice::new();
    let mut rt = RinchRuntime::new("t", 800, 600, |s| s.create_element("div"), &[]);
    rt.main.app.mount_component(800.0, 600.0);
    rt.main.prepare_hidden_as(Renderer::Gpu, Some(1.0));
    assert!(GPU.handle().is_none(), "published nowhere");
    let parked = rt.main.parked_renderer.as_ref().expect("prepared");
    let (device, queue) = (parked.device.clone(), parked.queue.clone());
    assert!(!parked.lost_its_own_device());

    // For real: rinch's callback on the device marks the renderer's life.
    device.destroy();
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    assert!(parked.lost_its_own_device(), "the renderer knows");
    let polled = probe::polled(&device, &queue);
    let again = rt.check_vello_frames();
    assert_eq!(again, None, "nothing comes back from it");
    assert!(!polled.load(Ordering::SeqCst), "polled by the look");

    rt.main.prepare_hidden_as(Renderer::Gpu, Some(1.0));
    assert!(!polled.load(Ordering::SeqCst), "polled by the preparation");
    let parked = rt.main.parked_renderer.as_ref().expect("prepared again");
    assert!(!std::sync::Arc::ptr_eq(&parked.device, &device));
    assert!(!parked.lost_its_own_device(), "on a device that works");
}

/// A window on an app's own device, reported lost, paints nothing and asks
/// for no redraws (nothing would pace them) until the app's replacement.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_device_loss_a_window_waits_for_the_apps_replacement() {
    let _presenting = crate::render_surface::compositor_routing_tests::presenting_lock();
    let _alone = NoSharedDevice::new();
    let mut rt = RinchRuntime::new("t", 800, 600, |s| s.create_element("div"), &[]);
    let choice = crate::shell::renderer::Renderer::Gpu;
    let renderer = WgpuRenderer::try_new_offscreen(8, 8, choice).expect("a renderer");
    let life = renderer.life.clone();
    rt.main.renderer = Some(renderer);
    assert!(!rt.awaits_gpu(WindowRole::Main));
    life.note_lost();
    assert!(rt.awaits_gpu(WindowRole::Main));
    rt.replace_gpu_device(&GPU, Due::Handover, Instant::now());
    assert!(rt.main.renderer.is_none(), "dropped for the replacement");
}
