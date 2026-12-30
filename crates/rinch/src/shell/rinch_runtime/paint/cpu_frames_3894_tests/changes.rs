//! A surface's frames change size or kind, also while the interface paints:
//! the paint asked for makes it right.

use super::*;

/// Every surface gives a frame of another size, and one paint makes it right.
/// Then once more, and while the interface paints for that one, one of the size
/// before: after its paint looked, before the thread has what it painted.
/// Nothing is submitted after it, and the picture ends as it is in line; for
/// CPU frames and for textures.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_frame_that_comes_during_a_paint_ends_up_right_3894() {
    let _p = presenting_lock();
    const FIRST: (u32, u32) = (80, 80);
    const OTHER: (u32, u32) = (60, 20);
    type Give = fn(&RenderSurfaceHandle, (u32, u32), u8);
    let cpu: Give = |surface, size, seed| submit(&surface.writer(), size, seed);
    for (give, what) in [(cpu, "CPU frames"), (publish as Give, "textures")] {
        let mut window = Window::new(false);
        let surfaces = window.surfaces.clone();
        let give_all = move |size: (u32, u32), seed: u8| {
            for (surface, more) in surfaces.iter().zip([0, 60, 120]) {
                give(surface, size, seed + more);
            }
        };
        give_all(OTHER, 30);
        let other = window.in_line();
        give_all(OTHER, 90);
        let last = window.in_line();

        give_all(FIRST, 30);
        let shown = window.start_thread();
        for _ in 0..3 {
            window.paint();
            drop(shown.recv_timeout(LONG).expect("a picture"));
        }
        give_all(OTHER, 30);
        assert!(window.asked() > 0, "{what}: another size takes a paint");
        window.paint();
        until(&shown, &other, &format!("{what} of another size"));
        give_all(FIRST, 30);
        assert!(window.asked() > 0, "{what}: another size takes a paint");
        let done = Arc::new(AtomicBool::new(false));
        read_probe::set(Some(Box::new({
            let done = done.clone();
            move |point| {
                if point == Point::Painted && !done.swap(true, Ordering::SeqCst) {
                    give_all(OTHER, 90);
                }
            }
        })));
        window.paint();
        assert!(done.load(Ordering::SeqCst));
        // What the event loop does.
        let mut paints = 0;
        while window.asked() > 0 {
            window.paint();
            paints += 1;
            assert!(paints < 10, "{what}: it goes on painting");
        }
        until(&shown, &last, what);
        window.stop_thread(shown);
    }
}

/// One `RenderSurface` alone changes size, with nothing else to repaint.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_cpu_frame_of_another_size_takes_one_paint_3894() {
    let _p = presenting_lock();
    let mut window = Window::new(false);
    let inline = window.surfaces[2].writer();
    submit(&inline, (60, 20), 90);
    let last = window.in_line();
    submit(&inline, (80, 80), 30);
    let shown = window.start_thread();
    for _ in 0..3 {
        window.paint();
        drop(shown.recv_timeout(LONG).expect("a picture"));
    }
    submit(&inline, (60, 20), 90);
    assert!(window.asked() > 0);
    window.paint();
    until(&shown, &last, "another size");
    window.stop_thread(shown);
}

/// A surface that gave CPU frames, or textures, gets a GPU render callback:
/// that is what it shows, and its slice was made for colour not multiplied by
/// its alpha, which the callback's is.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_surface_that_changes_to_a_callback_shows_its_frames_3894() {
    let _p = presenting_lock();
    for by_texture in [false, true] {
        let mut window = Window::new(false);
        let inline = window.surfaces[2].clone();
        if by_texture {
            publish(&inline, (80, 80), 30);
        } else {
            submit(&inline.writer(), (80, 80), 30);
        }
        let shown = window.start_thread();
        // More than one: the first repaint everything.
        for _ in 0..3 {
            window.paint();
            drop(shown.recv_timeout(LONG).expect("a picture"));
        }
        assert!(window.renderer().split_surface_ids().contains(&inline.id()));
        // Half of a green.
        inline.set_gpu_render_callback(|f| clear_to(f, [0, 64, 0, 128]));
        window.paint();
        let want = [16u8, 96, 48, 255];
        let mut got = [0u8; 4];
        while got.iter().zip(want).any(|(a, b)| a.abs_diff(b) > 2) {
            let Ok(texture) = shown.recv_timeout(LONG) else {
                panic!("by texture {by_texture}: {got:?}, not {want:?}");
            };
            got = read(&texture)[(80 * SIZE.0 + BOXES[2] + 40) as usize];
        }
        window.stop_thread(shown);
    }
}
