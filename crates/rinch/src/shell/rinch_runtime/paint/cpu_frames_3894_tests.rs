//! #3894 on a real adapter (CI's `test-gpu (lavapipe)`): the CPU frames of a
//! `GameViewport`, a video and a `RenderSurface` in a window with a presenter
//! thread. That thread shows them as in line, half-transparent texels too,
//! and the next ones with no paint.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use super::*;
use crate::render_surface::compositor_routing_tests::{clear_to, presenting_lock, test_gpu};
use crate::render_surface::read_probe::{self, Point};
use crate::render_surface::{
    REDRAW_CALLBACK_TEST_LOCK, RenderSurface, RenderSurfaceHandle, SurfaceTexture, SurfaceWriter,
    TEST_WINDOW, clear_redraw_callback, create_render_surface, create_render_surface_with_name,
    create_video_surface, forget_gpu_device, forget_window_surfaces, set_presenter,
    set_redraw_callback, unregister_render_surface,
};
use crate::shell::desktop::gpu_generation;
use crate::shell::gpu_device::GPU;
use rinch_core::Component;

const SIZE: (u32, u32) = (300, 100);
/// Longer than any picture takes.
const LONG: Duration = Duration::from_secs(20);
const GAME: &str = "cpu-game-picture-3894";
const VIDEO: &str = "cpu-video-picture-3894";
/// The left edge of each surface's 80×80 box, 10 from the top.
const BOXES: [u32; 3] = [10, 110, 210];

thread_local! {
    static INLINE: RefCell<Option<RenderSurfaceHandle>> = const { RefCell::new(None) };
    /// The game is in a group that no base layer can be split out of.
    static GROUPED: Cell<bool> = const { Cell::new(false) };
}

/// A game, a video and a `RenderSurface` side by side over a colour, with
/// rounded corners; a translucent box over all three.
fn component(scope: &mut RenderScope) -> NodeHandle {
    let root = scope.create_element("div");
    root.set_attribute("style", "position: fixed; inset: 0; background: #204060");
    let place = |x: u32| {
        format!(
            "position: absolute; left: {x}px; top: 10px; width: 80px; height: 80px; \
             border-radius: 12px; overflow: hidden"
        )
    };
    let group = scope.create_element("div");
    if GROUPED.with(|g| g.get()) {
        group.set_attribute("style", "transform: rotate(1deg)");
    }
    for (name, x) in [(GAME, BOXES[0]), (VIDEO, BOXES[1])] {
        let viewport = scope.create_element("div");
        viewport.set_attribute("data-viewport", name);
        viewport.set_attribute("style", &place(x));
        if name == GAME {
            group.append_child(&viewport);
        } else {
            root.append_child(&viewport);
        }
    }
    root.append_child(&group);
    let right = scope.create_element("div");
    right.set_attribute("style", &place(BOXES[2]));
    let surface = RenderSurface {
        surface: INLINE.with(|s| s.borrow().clone()),
        ..Default::default()
    };
    right.append_child(&surface.render(scope, &[]));
    root.append_child(&right);
    let over = scope.create_element("div");
    over.set_attribute(
        "style",
        "position: absolute; left: 40px; top: 40px; width: 220px; height: 20px; \
         background: rgba(255, 255, 0, 0.5)",
    );
    root.append_child(&over);
    root
}

/// A frame no two texels of which are placed or coloured alike, some of them
/// half there, some hardly and some not at all. `seed` tells frames apart.
fn frame(size: (u32, u32), seed: u8) -> Vec<u8> {
    let (w, h) = size;
    (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let alpha = [255, 128, 40, 0][((x * 4 / w + y * 3 / h) % 4) as usize];
            [(x * 255 / w) as u8, (y * 255 / h) as u8, seed, alpha]
        })
        .collect()
}

fn submit(writer: &SurfaceWriter, size: (u32, u32), seed: u8) {
    writer.submit_frame(&frame(size, seed), size.0, size.1);
}

type Picture = Vec<[u8; 4]>;

fn read(texture: &wgpu::Texture) -> Picture {
    let gpu = test_gpu();
    crate::shell::screenshot::capture_live_texture_rgba(
        &crate::device_life::DeviceLife::default(),
        &gpu.device,
        &gpu.queue,
        texture,
        SIZE.0,
        SIZE.1,
        wgpu::TextureFormat::Rgba8Unorm,
    )
    .unwrap()
    .as_chunks::<4>()
    .0
    .to_vec()
}

/// Where and by how much the pictures differ the most.
fn furthest(a: &Picture, b: &Picture) -> (u8, usize) {
    let apart = |(a, b): (&[u8; 4], &[u8; 4])| (0..4).map(|i| a[i].abs_diff(b[i])).max().unwrap();
    (0..a.len())
        .map(|at| (apart((&a[at], &b[at])), at))
        .max_by_key(|(by, _)| *by)
        .unwrap()
}

/// The first of the next pictures that is `want`, within rounding.
fn until(shown: &Receiver<wgpu::Texture>, want: &Picture, what: &str) {
    let mut last = None;
    loop {
        let Ok(texture) = shown.recv_timeout(LONG) else {
            let (by, at) = last.expect("a picture");
            let (x, y) = (at as u32 % SIZE.0, at as u32 / SIZE.0);
            panic!("{what}: the last picture is {by} off at {x}, {y}");
        };
        let apart = furthest(&read(&texture), want);
        if apart.0 <= 2 {
            return;
        }
        last = Some(apart);
    }
}

/// The main window, on the test's thread, which is the interface's.
struct Window {
    rt: RinchRuntime,
    surfaces: [RenderSurfaceHandle; 3],
    /// The paints asked for.
    asked: Arc<AtomicUsize>,
    _redraw: std::sync::MutexGuard<'static, ()>,
}

impl Window {
    fn new(grouped: bool) -> Self {
        let redraw = REDRAW_CALLBACK_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        crate::shell::renderer::set_gpu_presenting(true);
        GROUPED.with(|g| g.set(grouped));
        let surfaces = [
            create_render_surface_with_name(GAME),
            create_video_surface(VIDEO),
            create_render_surface(),
        ];
        INLINE.with(|s| *s.borrow_mut() = Some(surfaces[2].clone()));
        let mut rt = RinchRuntime::new("t", SIZE.0, SIZE.1, component, &[]);
        rt.main.facts_key = TEST_WINDOW;
        let (w, h) = (SIZE.0 as f32, SIZE.1 as f32);
        rt.main.app.mount_component(w, h);
        rt.main.app.resolve_and_repaint(w, h);
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        set_redraw_callback(
            TEST_WINDOW,
            Arc::new(move || {
                count.fetch_add(1, Ordering::SeqCst);
            }),
        );
        let mut window = Self {
            rt,
            surfaces,
            asked,
            _redraw: redraw,
        };
        window.new_renderer();
        window
    }

    /// A renderer that presents in line, on the test's device.
    fn new_renderer(&mut self) {
        let gpu = test_gpu();
        let mut r = WgpuRenderer::offscreen(
            gpu.device.clone(),
            gpu.queue.clone(),
            SIZE.0,
            SIZE.1,
            wgpu::TextureFormat::Rgba8Unorm,
        );
        r.presenter.stand_in = Some(Vec::new());
        self.rt.main.renderer = Some(r);
    }

    fn renderer(&mut self) -> &mut WgpuRenderer {
        self.rt.main.renderer.as_mut().unwrap()
    }

    fn paint(&mut self) {
        self.asked.store(0, Ordering::SeqCst);
        self.rt.main.paint_gpu_at(1.0, SIZE).unwrap();
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }

    /// Submit a frame of every surface, `seed` for the first.
    fn submit_all(&self, size: (u32, u32), seed: u8) {
        for (surface, more) in self.surfaces.iter().zip([0, 60, 120]) {
            submit(&surface.writer(), size, seed + more);
        }
    }

    /// The picture in line of what the surfaces have now.
    fn in_line(&mut self) -> Picture {
        self.rt.main.app.request_repaint();
        self.paint();
        read(
            self.renderer()
                .presenter
                .stand_in
                .as_ref()
                .unwrap()
                .last()
                .unwrap(),
        )
    }

    /// Present from a thread from now on, to what is answered.
    fn start_thread(&mut self) -> Receiver<wgpu::Texture> {
        let (to, shown) = sync_channel(0);
        let r = self.renderer();
        r.presenter.stand_in = Some(Vec::new());
        r.presenter.shown_to = Some(to);
        r.start_presenter(None, None, Box::new(|| {}));
        let mailbox = r.thread.as_ref().unwrap().mailbox().clone();
        set_presenter(TEST_WINDOW, Some(mailbox));
        self.rt.main.app.request_repaint();
        shown
    }

    /// The thread ends, as when the window is hidden.
    fn stop_thread(&mut self, shown: Receiver<wgpu::Texture>) {
        drop(shown);
        let old = self.rt.main.stop_presenting().expect("a presenter");
        assert!(old.wait_ended(LONG));
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        read_probe::set(None);
        self.rt.main.stop_presenting();
        clear_redraw_callback(TEST_WINDOW);
        forget_window_surfaces(TEST_WINDOW);
        INLINE.with(|s| s.borrow_mut().take());
        for surface in &self.surfaces {
            unregister_render_surface(surface.id());
        }
        crate::shell::renderer::set_gpu_presenting(false);
    }
}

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

/// Publish a texture with [`frame`]'s pixels.
fn publish(surface: &RenderSurfaceHandle, size: (u32, u32), seed: u8) {
    let gpu = test_gpu();
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        texture.as_image_copy(),
        &frame(size, seed),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.0 * 4),
            rows_per_image: None,
        },
        texture.size(),
    );
    crate::gpu_submit::submit(&gpu.queue, None);
    let frame = SurfaceTexture {
        view: texture.create_view(&Default::default()),
        texture,
        size,
        generation: gpu_generation(),
        token: 0,
    };
    assert!(surface.gpu_registrar().publish(frame).is_ok());
}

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
