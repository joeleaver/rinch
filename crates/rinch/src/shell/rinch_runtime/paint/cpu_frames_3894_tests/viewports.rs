//! What is a `GameViewport`'s alone: the layer under the UI, a render callback
//! beside a writer, textures, and a frame too large for any.

use super::*;

/// A `GameViewport` that cannot be split is composited as a layer under the
/// UI: its frames are placed there, over their black backdrop, and go on
/// without a paint too.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_layered_viewports_cpu_frames_need_no_paint_3894() {
    let _p = presenting_lock();
    let mut window = Window::new(true);
    let game = window.surfaces[0].writer();
    for size in [(80, 80), (60, 20)] {
        window.submit_all(size, 90);
        window.in_line();
        // The layers go with a change of path: the second paint has them.
        let second = window.in_line();
        assert!(window.renderer().has_composite_layers(), "layered");
        submit(&game, size, 30);
        let first = window.in_line();
        assert!(furthest(&first, &second).0 > 20, "two pictures");

        let shown = window.start_thread();
        window.paint();
        assert!(window.renderer().has_composite_layers(), "layered");
        until(&shown, &first, &format!("{size:?} painted"));
        submit(&game, size, 90);
        assert_eq!(window.asked(), 0);
        until(&shown, &second, &format!("{size:?} with no paint"));
        window.stop_thread(shown);
        window.new_renderer();
    }
}

/// A `GameViewport` that gives CPU frames, and whose first texture
/// comes while the interface paints: after its paint looked, before what it
/// places is looked up. Until the paint asked for, which shows the texture, the
/// layer goes on with the CPU frames: another one is shown. Split, the same;
/// one that comes before the paint looks for textures is shown by that paint.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_viewport_that_changes_to_a_texture_during_a_paint_3894() {
    let _p = presenting_lock();
    for (grouped, when) in [
        (true, Point::Placing),
        (false, Point::Placing),
        (false, Point::Collected),
    ] {
        let last = {
            let mut window = Window::new(grouped);
            window.submit_all((80, 80), 60);
            window.in_line();
            window.in_line();
            publish(&window.surfaces[0], (80, 80), 90);
            window.in_line()
        };
        let mut window = Window::new(grouped);
        let game = window.surfaces[0].clone();
        let writer = game.writer();
        window.submit_all((80, 80), 60);
        submit(&writer, (80, 80), 150);
        window.in_line();
        let still = window.in_line();
        window.submit_all((80, 80), 60);
        submit(&writer, (80, 80), 30);
        window.in_line();
        let before = window.in_line();
        for (a, b) in [(&before, &last), (&before, &still), (&still, &last)] {
            assert!(furthest(a, b).0 > 20, "three pictures");
        }

        let shown = window.start_thread();
        for _ in 0..2 {
            window.paint();
        }
        until(&shown, &before, "CPU frames");
        assert_eq!(window.renderer().has_composite_layers(), grouped);
        let given = Arc::new(AtomicBool::new(false));
        read_probe::set(Some(Box::new({
            let given = given.clone();
            move |point| {
                if point == when && !given.swap(true, Ordering::SeqCst) {
                    publish(&game, (80, 80), 90);
                }
            }
        })));
        window.rt.main.app.request_repaint();
        window.paint();
        assert!(given.load(Ordering::SeqCst));
        assert!(
            window.asked() > 0,
            "grouped {grouped}: a texture takes a paint"
        );
        if when == Point::Placing {
            submit(&writer, (80, 80), 150);
            until(
                &shown,
                &still,
                &format!("grouped {grouped}: the CPU frame until then"),
            );
            window.paint();
        }
        until(&shown, &last, &format!("grouped {grouped}: the texture"));
        window.stop_thread(shown);
    }
}

/// A `GameViewport` with a GPU render callback and a writer shows what it does
/// in line: the callback's frame when it is split, the writer's in a layer.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_viewport_with_a_callback_and_a_writer_is_as_in_line_3894() {
    let _p = presenting_lock();
    for grouped in [true, false] {
        let mut window = Window::new(grouped);
        window.surfaces[0].set_gpu_render_callback(|f| clear_to(f, [0, 64, 0, 128]));
        window.submit_all((80, 80), 30);
        window.in_line();
        let want = window.in_line();
        let shown = window.start_thread();
        for _ in 0..2 {
            window.paint();
        }
        until(&shown, &want, &format!("grouped {grouped}"));
        window.stop_thread(shown);
    }
}

/// No texture can hold a `GameViewport`'s frame: the viewport is black, split
/// or a layer, until its next frame, and the presenter goes on.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_viewports_frame_that_is_too_large_leaves_it_black_3894() {
    let _p = presenting_lock();
    for grouped in [true, false] {
        let mut window = Window::new(grouped);
        window.submit_all((80, 80), 30);
        window.in_line();
        let want = window.in_line();
        window.new_renderer();
        let writer = window.surfaces[0].writer();
        let side = test_gpu().device.limits().max_texture_dimension_2d + 1;
        writer.submit_frame(&vec![200; side as usize * 4], side, 1);
        let shown = window.start_thread();
        for _ in 0..2 {
            window.paint();
        }
        let mut got = [1; 4];
        while got != [0, 0, 0, 255] {
            let Ok(texture) = shown.recv_timeout(LONG) else {
                panic!("grouped {grouped}: {got:?}, not black");
            };
            got = read(&texture)[(20 * SIZE.0 + BOXES[0] + 40) as usize];
        }
        submit(&writer, (80, 80), 30);
        assert!(window.asked() > 0, "grouped {grouped}");
        window.paint();
        until(&shown, &want, &format!("grouped {grouped}"));
        window.stop_thread(shown);
    }
}
