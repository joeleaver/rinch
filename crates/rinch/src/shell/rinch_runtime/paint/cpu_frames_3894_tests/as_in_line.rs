//! A presenter thread's pictures are those painted in line: the screenshot,
//! the time of a split paint, and producers beside a stuck interface.

use super::*;

/// The slices drawn around split surfaces are in the paint's time, apart from
/// the window's picture: what is uploaded between the two is not.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_split_paints_slices_are_in_its_time_3894() {
    use crate::paint_gpu_time::tests::{Measuring, measured};
    let _p = presenting_lock();
    let mut window = Window::new(false);
    window.submit_all((80, 80), 30);
    let _on = Measuring::start();
    window.paint();
    assert!(!window.renderer().split_surface_ids().is_empty());
    let wait = wgpu::PollType::wait_indefinitely();
    test_gpu().device.poll(wait).unwrap();
    measured();
    assert_eq!(window.renderer().paint_timer.last_spans, 2);
}

/// The debug server's screenshot is the presenter's picture, with the surfaces'
/// newest frames, also in a window that is minimised and shows none; before
/// the first there is none, which is an error and no wait.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_screenshot_is_the_presenters_picture_3894() {
    let _p = presenting_lock();
    let mut window = Window::new(false);
    let size = (80, 80);
    window.submit_all(size, 90);
    let second = window.in_line();
    window.submit_all(size, 30);
    let first = window.in_line();
    assert!(furthest(&first, &second).0 > 20, "two pictures");
    let screenshot = |window: &mut Window| {
        let r = window.renderer();
        let (w, h, rgba) = r.capture_from(r.thread.as_ref().unwrap())?;
        assert_eq!((w, h), SIZE);
        Ok::<Picture, rinch_platform::RenderError>(rgba.as_chunks::<4>().0.to_vec())
    };
    let shown = window.start_thread();
    let asked = std::time::Instant::now();
    assert!(screenshot(&mut window).is_err());
    assert!(asked.elapsed() < crate::shell::presenter::PRESENTER_LIMIT);
    let thread = window.renderer().thread.as_ref().unwrap();
    thread.mailbox().set_visible(false);
    window.paint();
    let painted = screenshot(&mut window).expect("the frame just painted");
    assert!(furthest(&painted, &first).0 <= 1);
    window.submit_all(size, 90);
    let with_news = screenshot(&mut window).unwrap();
    assert!(furthest(&with_news, &second).0 <= 1, "with no paint");
    assert!(shown.try_recv().is_err(), "nothing was presented");
}

/// At the boxes' size, smaller, and of another shape: the first frame, and the
/// next with no paint. Then a window hidden and shown, and one whose device was
/// replaced, show the last frame though nobody submits it again.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_cpu_frames_on_a_presenter_thread_are_as_in_line_3894() {
    let _p = presenting_lock();
    let mut window = Window::new(false);
    for size in [(80, 80), (40, 40), (60, 20)] {
        window.submit_all(size, 30);
        let first = window.in_line();
        window.submit_all(size, 90);
        let second = window.in_line();
        assert!(furthest(&first, &second).0 > 20, "two pictures");

        window.submit_all(size, 30);
        let shown = window.start_thread();
        window.paint();
        assert_eq!(window.renderer().split_surface_ids().len(), 3);
        until(&shown, &first, &format!("{size:?} painted"));
        assert_eq!(window.asked(), 0);
        window.submit_all(size, 90);
        until(&shown, &second, &format!("{size:?} with no paint"));
        assert_eq!(window.asked(), 0);

        window.stop_thread(shown);
        let shown = window.start_thread();
        window.paint();
        until(&shown, &second, &format!("{size:?} shown again"));

        window.stop_thread(shown);
        let (instance, handle) = GPU.stack().expect("the test device is published");
        GPU.retire();
        forget_gpu_device();
        GPU.publish(instance, handle).expect("published again");
        window.new_renderer();
        let shown = window.start_thread();
        window.paint();
        until(&shown, &second, &format!("{size:?} on another device"));
        window.stop_thread(shown);
        window.new_renderer();
    }
}

/// Three producers and an interface that does nothing at all after its one
/// paint: each surface's frames go on, and none asks for a paint.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_writers_go_on_while_the_interface_is_stuck_3894() {
    let _p = presenting_lock();
    let mut window = Window::new(false);
    let plain = |writer: &SurfaceWriter, n: u8| {
        writer.submit_frame(&[n, n, n, 255].repeat(80 * 80), 80, 80);
    };
    for surface in &window.surfaces {
        plain(&surface.writer(), 0);
    }
    let shown = window.start_thread();
    window.paint();
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        for surface in &window.surfaces {
            let (writer, stop) = (surface.writer(), &stop);
            s.spawn(move || {
                let mut n = 0u8;
                while !stop.load(Ordering::SeqCst) {
                    n = n.wrapping_add(1);
                    plain(&writer, n);
                }
            });
        }
        let mut frames = [0; 3];
        let mut before = [0; 3];
        let mut pictures = 0;
        while frames.iter().any(|n| *n < 30) && pictures < 2000 {
            let Ok(texture) = shown.recv_timeout(LONG) else {
                break;
            };
            let picture = read(&texture);
            pictures += 1;
            for (i, x) in BOXES.into_iter().enumerate() {
                let now = picture[(20 * SIZE.0 + x + 40) as usize][0];
                frames[i] += u32::from(now != before[i]);
                before[i] = now;
            }
        }
        stop.store(true, Ordering::SeqCst);
        assert!(frames.iter().all(|n| *n >= 30), "{frames:?} of each");
    });
    assert_eq!(window.asked(), 0);
    window.stop_thread(shown);
}
