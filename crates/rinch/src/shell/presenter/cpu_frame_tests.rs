//! CPU frames (`SurfaceWriter`) that a presenter thread shows with no help of
//! the interface (#3894): who is woken, what is uploaded, and what a frame
//! that comes while the interface paints leads to. No window and no GPU.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::UiFrame;
use super::test_target::{Did, Led, frame, pixel_place};
use super::uploads::Uploads;
use crate::render_surface::compositor_routing_tests::presenting_lock;
use crate::render_surface::copy_probe::COPIES;
use crate::render_surface::free_answers_3894_tests::{noop_gpu, texture};
use crate::render_surface::{
    PlacedPixels, REDRAW_CALLBACK_TEST_LOCK, RenderSurfaceHandle, SurfaceWriter, TEST_WINDOW,
    clear_redraw_callback, create_render_surface, create_render_surface_with_name,
    create_video_surface, forget_window_surfaces, mount_render_surface, note_window_surfaces,
    pixel_buffer_of, set_presenter, set_redraw_callback, texture_slot_of,
    unregister_render_surface,
};
use crate::shell::desktop::GpuHandle;

const SIZE: (u32, u32) = (16, 16);
const IDLE: Did = Did::Wait(true, None);

fn shown(serial: u64, sizes: &[(u32, u32)]) -> Did {
    Did::Present(serial, sizes.to_vec(), true)
}

/// A mounted surface in the main window, gone with the test.
struct Shown(RenderSurfaceHandle);

impl Shown {
    fn new(surface: RenderSurfaceHandle) -> Self {
        mount_render_surface(&surface);
        Self(surface)
    }
    fn id(&self) -> usize {
        self.0.id()
    }
    /// Submit a frame of `size` from another thread, as a producer does.
    fn submit(&self, size: (u32, u32), value: u8) {
        submit(&self.0.writer(), size, value);
    }
    fn placed(&self) -> PlacedPixels {
        PlacedPixels::new(pixel_buffer_of(self.id()).unwrap())
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        unregister_render_surface(self.id());
    }
}

fn submit(writer: &SurfaceWriter, (width, height): (u32, u32), value: u8) {
    let writer = writer.clone();
    let pixels = vec![value; (width * height * 4) as usize];
    std::thread::spawn(move || writer.submit_frame(&pixels, width, height))
        .join()
        .unwrap();
}

/// A frame that places `surfaces` by their pixels, painted for 4×4 ones.
fn placing(gpu: &GpuHandle, surfaces: &[&Shown]) -> UiFrame {
    let mut frame = frame(gpu, SIZE, &[]);
    frame.surfaces = surfaces.iter().map(|s| pixel_place(s.id())).collect();
    frame
}

/// A window, presented by `led`'s thread; how often it was asked to
/// paint.
struct Window(Arc<AtomicUsize>);

impl Window {
    fn new(led: &Led, surfaces: &[&Shown]) -> Self {
        let paints = Arc::new(AtomicUsize::new(0));
        let asked = paints.clone();
        set_redraw_callback(
            TEST_WINDOW,
            Arc::new(move || {
                asked.fetch_add(1, Ordering::SeqCst);
            }),
        );
        let ids: Vec<usize> = surfaces.iter().map(|s| s.id()).collect();
        note_window_surfaces(TEST_WINDOW, &ids);
        set_presenter(TEST_WINDOW, Some(led.thread.mailbox().clone()));
        Self(paints)
    }
    fn paints(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        set_presenter(TEST_WINDOW, None);
        forget_window_surfaces(TEST_WINDOW);
        clear_redraw_callback(TEST_WINDOW);
    }
}

/// Each kind of surface: the thread presents a writer's frame, and the
/// interface is asked for nothing, however long it is busy.
#[test]
fn a_writers_frame_is_presented_with_no_paint() {
    let _p = presenting_lock();
    let _redraw = REDRAW_CALLBACK_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let gpu = noop_gpu();
    for surface in [
        create_render_surface(),
        create_render_surface_with_name("cpu-game-3894"),
        create_video_surface("cpu-video-3894"),
    ] {
        let surface = Shown::new(surface);
        surface.submit((4, 4), 1);
        let mut led = Led::start();
        assert!(led.thread.put_frame(placing(&gpu, &[&surface])).is_empty());
        assert_eq!(led.step(), [shown(1, &[(4, 4)]), IDLE]);
        let window = Window::new(&led, &[&surface]);
        for value in 2..5 {
            surface.submit((4, 4), value);
            assert_eq!(led.step(), [shown(1, &[(4, 4)]), IDLE]);
        }
        assert_eq!(window.paints(), 0);

        // One of another size is shown, and painted for.
        surface.submit((8, 2), 5);
        assert_eq!(led.step(), [shown(1, &[(8, 2)]), IDLE]);
        assert_eq!(window.paints(), 1);
        // One with nothing in it is painted for too.
        surface.submit((0, 0), 0);
        assert_eq!(window.paints(), 2);
        let _ = led.step();

        // A texture, in a place painted for pixels, is the interface's.
        let next = texture(&gpu, 1);
        assert!(surface.0.gpu_registrar().publish(next).is_ok());
        assert_eq!(window.paints(), 3);
        assert_eq!(led.step(), [IDLE]);

        drop(window);
        // In line every frame takes a paint.
        let asked = Window::new(&led, &[&surface]);
        set_presenter(TEST_WINDOW, None);
        surface.submit((4, 4), 6);
        assert_eq!(asked.paints(), 1);
        assert_eq!(led.step(), [IDLE]);
    }
}

/// A frame that comes after a paint looked at its surface, and before the
/// thread is given what was painted, is judged by the places before. Should
/// the new ones not suit it, the interface is told, or it would stay wrong
/// for good.
#[test]
fn news_during_a_paint_that_no_longer_suits_it_is_painted_for() {
    let _p = presenting_lock();
    let _redraw = REDRAW_CALLBACK_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let gpu = noop_gpu();
    let surface = Shown::new(create_render_surface());
    let id = surface.id();
    surface.submit((4, 4), 1);
    let mut led = Led::start();
    let _ = led.thread.put_frame(placing(&gpu, &[&surface]));
    let window = Window::new(&led, &[&surface]);

    // Painted as before: nothing to do.
    let same = placing(&gpu, &[&surface]);
    surface.submit((4, 4), 2);
    assert!(led.thread.put_frame(same).is_empty());

    // Painted for a frame of another size.
    let mut larger = placing(&gpu, &[&surface]);
    larger.surfaces[0].painted_for = (8, 8);
    surface.submit((4, 4), 3);
    assert_eq!(led.thread.put_frame(larger), [id]);
    // Said once: the paint that comes finds the frame.
    assert!(led.thread.put_frame(placing(&gpu, &[&surface])).is_empty());

    // Not placed any more: drawn in the scene, with the frame before.
    surface.submit((4, 4), 4);
    assert_eq!(led.thread.put_frame(frame(&gpu, SIZE, &[])), [id]);

    // Placed by its texture now.
    let _ = led.thread.put_frame(placing(&gpu, &[&surface]));
    surface.submit((4, 4), 5);
    let mut by_texture = frame(&gpu, SIZE, &[texture_slot_of(id).unwrap()]);
    by_texture.surfaces[0].id = id;
    assert_eq!(led.thread.put_frame(by_texture), [id]);
    assert_eq!(window.paints(), 0, "whoever gives the frame asks");
}

/// The same for textures.
#[test]
fn a_texture_during_a_paint_that_no_longer_suits_it_is_painted_for() {
    let _p = presenting_lock();
    let _redraw = REDRAW_CALLBACK_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let gpu = noop_gpu();
    let surface = Shown::new(create_render_surface());
    let id = surface.id();
    let registrar = surface.0.gpu_registrar();
    let publish = |token| assert!(registrar.publish(texture(&gpu, token)).is_ok());
    let placing = |size| {
        let mut frame = frame(&gpu, SIZE, &[texture_slot_of(id).unwrap()]);
        frame.surfaces[0].id = id;
        frame.surfaces[0].painted_for = size;
        frame
    };
    publish(1);
    let mut led = Led::start();
    let _ = led.thread.put_frame(placing((4, 4)));
    let _window = Window::new(&led, &[&surface]);
    publish(2);
    assert!(led.thread.put_frame(placing((4, 4))).is_empty());
    publish(3);
    assert_eq!(led.thread.put_frame(placing((8, 8))), [id]);
    let _ = led.thread.put_frame(placing((4, 4)));
    publish(4);
    assert_eq!(led.thread.put_frame(frame(&gpu, SIZE, &[])), [id]);
}

/// A frame is uploaded once, whatever is composited; a surface no frame
/// places any more loses its texture, and another device has none.
#[test]
fn a_cpu_frame_is_uploaded_once() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let (a, b) = (
        Shown::new(create_render_surface()),
        Shown::new(create_render_surface()),
    );
    a.submit((4, 4), 1);
    b.submit((4, 4), 1);
    let both = placing(&gpu, &[&a, &b]);
    let mut uploads = Uploads::default();
    let update = |uploads: &mut Uploads, frame: &UiFrame| {
        uploads.update(&gpu.device, &gpu.queue, frame);
        uploads.made
    };
    assert_eq!(update(&mut uploads, &both), 2);
    assert_eq!(update(&mut uploads, &both), 2, "the same frames");
    a.submit((4, 4), 1);
    assert_eq!(update(&mut uploads, &both), 3, "equal pixels are a new one");
    // Another interface frame, the same surfaces.
    assert_eq!(update(&mut uploads, &placing(&gpu, &[&a, &b])), 3);
    b.submit((2, 8), 1);
    assert_eq!(update(&mut uploads, &both), 4);
    assert_eq!(uploads.get(b.id()).unwrap().1, (2, 8));

    let only_b = placing(&gpu, &[&b]);
    assert_eq!(update(&mut uploads, &only_b), 4);
    assert!(uploads.get(a.id()).is_none(), "let go of");
    assert_eq!(update(&mut uploads, &both), 5, "shown again");

    // One no texture can hold: the last stays until the interface painted.
    let side = gpu.device.limits().max_texture_dimension_2d;
    b.submit((side + 1, 1), 1);
    assert_eq!(update(&mut uploads, &both), 5);
    assert_eq!(uploads.get(b.id()).unwrap().1, (2, 8));

    b.submit((0, 0), 0);
    assert_eq!(update(&mut uploads, &both), 5);
    assert!(uploads.get(b.id()).is_none(), "nothing in it");

    // The presenter of another device.
    assert_eq!(update(&mut Uploads::default(), &both), 1);
}

/// While a presenter reads the buffer a frame is copied with the lock free,
/// into the memory of the one before the last; else as ever, in place.
#[test]
fn a_placed_surfaces_writer_copies_outside_the_lock() {
    let _p = presenting_lock();
    let surface = Shown::new(create_render_surface());
    let writer = surface.0.writer();
    let write = |value: u8| {
        writer.submit_frame(&[value; 4 * 4 * 4], 4, 4);
        let buffer = pixel_buffer_of(surface.id()).unwrap();
        let probe = PlacedPixels::new(buffer);
        let pixels = probe.newest(None).1.unwrap().pixels;
        assert_eq!(*pixels, [value; 64]);
        pixels.as_ptr() as usize
    };
    COPIES.with(|c| c.set((0, 0)));
    let copies = || COPIES.with(|c| c.get());
    let first = write(1);
    assert_eq!(write(2), first, "in line: in place");
    assert_eq!(copies(), (0, 0));

    let placed = surface.placed();
    let second = write(3);
    assert_ne!(second, first, "the presenter may read the first");
    assert_eq!(write(4), first);
    assert_eq!(write(5), second);
    assert_eq!(copies(), (3, 0), "never with the lock held");

    // One frame replaces another: the second buffer stays.
    let next = surface.placed();
    drop(placed);
    assert_eq!(write(6), first);
    // Read meanwhile: not written into.
    let reading = next.newest(None).1.unwrap();
    write(7);
    write(8);
    assert_eq!(*reading.pixels, [6; 64]);
    drop(reading);

    // Placed no more: one buffer again.
    let before = Arc::downgrade(&next.newest(None).1.unwrap().pixels);
    let last = write(9);
    assert!(before.upgrade().is_some(), "kept for the next frame");
    drop(next);
    assert!(before.upgrade().is_none(), "freed");
    let copied = copies();
    assert_eq!(write(10), last);
    assert_eq!(write(11), last);
    assert_eq!(copies(), copied);
}

/// Writers on several threads, and a reader: every frame seen is a whole one.
#[test]
fn frames_of_two_writers_at_once_are_whole() {
    let _p = presenting_lock();
    let surface = Shown::new(create_render_surface());
    surface.submit((4, 4), 0);
    let placed = surface.placed();
    std::thread::scope(|s| {
        for start in [0, 100] {
            let writer = surface.0.writer();
            s.spawn(move || {
                for n in 0..200u8 {
                    // The size goes with the value.
                    let value = start + n % 100;
                    let side = u32::from(value % 7) + 1;
                    let pixels = vec![value; (side * side * 4) as usize];
                    writer.submit_frame(&pixels, side, side);
                }
            });
        }
        let mut serial = 0;
        while serial < 401 {
            let (now, newest) = placed.newest(Some(serial));
            assert!(now >= serial);
            serial = now;
            if let Some(frame) = newest {
                let value = frame.pixels[0];
                let side = if now == 1 {
                    4
                } else {
                    u32::from(value % 7) + 1
                };
                assert_eq!(frame.size, (side, side));
                assert_eq!(*frame.pixels, vec![value; (side * side * 4) as usize]);
            }
            std::thread::yield_now();
        }
    });
}
