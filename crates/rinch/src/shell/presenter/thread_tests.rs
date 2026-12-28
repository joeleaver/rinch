//! What a presenter thread does with each message, in order, on a target the
//! test leads (`test_target`): no window and no GPU.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::frame_copies::FrameCopier;
use super::mailbox::Reports;
use super::test_target::{Did, LONG, Led, frame, picture};
use super::thread::{PARKED_FREE, Presented, RESIZE_WAIT};
use super::{UiFrame, resume_panic};
use crate::composited_frame::FrameAlpha;
use crate::render_surface::compositor_routing_tests::presenting_lock;
use crate::render_surface::free_answers_3894_tests::{noop_gpu, texture};
use crate::render_surface::{
    FrameKind, GpuTextureRegistrar, RenderSurfaceHandle, SurfaceTexture, create_render_surface,
    texture_slot_of, unregister_render_surface,
};
use crate::shell::desktop::GpuHandle;

const SIZE: (u32, u32) = (16, 16);

/// Waits for the next message, whatever it is.
const IDLE: Did = Did::Wait(true, None);

/// A present that went out.
fn shown(serial: u64) -> Did {
    Did::Present(serial, vec![], true)
}

/// A mounted surface, gone with the test.
struct Shown(RenderSurfaceHandle);

impl Shown {
    fn new() -> Self {
        let surface = create_render_surface();
        crate::render_surface::mount_render_surface(&surface);
        Self(surface)
    }
    fn registrar(&self) -> GpuTextureRegistrar {
        self.0.gpu_registrar()
    }
    fn frame(&self, gpu: &GpuHandle) -> UiFrame {
        frame(gpu, SIZE, &[texture_slot_of(self.0.id()).unwrap()])
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        unregister_render_surface(self.0.id());
    }
}

fn publish(registrar: &GpuTextureRegistrar, frame: SurfaceTexture) {
    assert!(registrar.publish(frame).is_ok());
}

fn sized(gpu: &GpuHandle, size: (u32, u32), token: u64) -> SurfaceTexture {
    let texture = picture(gpu, size);
    SurfaceTexture {
        view: texture.create_view(&Default::default()),
        texture,
        size,
        generation: crate::shell::desktop::gpu_generation(),
        token,
    }
}

fn free(registrar: &GpuTextureRegistrar) -> Vec<u64> {
    registrar.take_free().iter().map(|t| t.token).collect()
}

#[test]
fn only_the_newest_frame_is_presented_and_only_it_is_answered() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let mut led = Led::start();
    led.thread.put_frame(frame(&gpu, SIZE, &[]));
    led.thread.put_frame(frame(&gpu, SIZE, &[]));
    assert!(led.thread.mailbox().frame_waits());
    assert_eq!(led.thread.reports().taken(), 0);
    assert_eq!(led.step(), [shown(2), IDLE]);
    assert!(!led.thread.mailbox().frame_waits());
    assert_eq!(led.thread.reports().taken(), 2);
    assert_eq!(led.step(), [IDLE], "nothing new, nothing presented");
}

/// While the compositor has not asked for a frame, the newest one stays in
/// its place, so the interface paints no other.
#[test]
fn a_frame_waits_for_the_compositor() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let mut led = Led::start();
    led.set(|a| a.ready = false);
    led.thread.put_frame(frame(&gpu, SIZE, &[]));
    assert_eq!(led.step(), [Did::Wait(false, None)]);
    assert!(led.thread.mailbox().frame_waits());
    led.set(|a| a.ready = true);
    assert_eq!(led.step(), [shown(1), IDLE]);
}

/// A surface's new texture presents the frame again, with no new one.
#[test]
fn a_new_texture_is_presented_with_the_frame_there_is() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let surface = Shown::new();
    let registrar = surface.registrar();
    publish(&registrar, texture(&gpu, 1));
    let mut led = Led::start();
    led.thread.put_frame(surface.frame(&gpu));
    assert_eq!(led.step(), [Did::Present(1, vec![(4, 4)], true), IDLE]);

    publish(&registrar, texture(&gpu, 2));
    let id = surface.0.id();
    let placed_as = 0;
    assert!(
        !led.thread
            .mailbox()
            .surface_frame(id + 1_000, FrameKind::Texture),
        "not a surface of the frame"
    );
    assert_eq!(led.step(), [IDLE]);
    assert!(
        led.thread
            .mailbox()
            .surface_frame(placed_as, FrameKind::Texture)
    );
    assert_eq!(led.step(), [Did::Present(1, vec![(4, 4)], true), IDLE]);

    // One of another size is shown at once too, and asks for a paint.
    publish(&registrar, sized(&gpu, (8, 2), 3));
    assert!(
        !led.thread
            .mailbox()
            .surface_frame(placed_as, FrameKind::Texture)
    );
    assert_eq!(led.step(), [Did::Present(1, vec![(8, 2)], true), IDLE]);
}

/// A new size waits a little for a frame of that size, and goes out with the
/// old frame when none comes.
#[test]
fn a_new_size_waits_for_a_frame_but_not_for_long() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let mut led = Led::start();
    led.thread.put_frame(frame(&gpu, SIZE, &[]));
    led.step();

    led.thread.mailbox().set_size(20, 20);
    led.thread.mailbox().set_size(30, 20);
    assert_eq!(
        led.step(),
        [Did::Resize(30, 20), Did::Wait(true, Some(RESIZE_WAIT))]
    );
    led.thread.put_frame(frame(&gpu, (30, 20), &[]));
    assert_eq!(led.step(), [shown(2), IDLE], "at once, with its frame");

    led.thread.mailbox().set_size(40, 20);
    led.step();
    let part = Duration::from_millis(60);
    led.later(part);
    // A second size does not put the first one off.
    led.thread.mailbox().set_size(50, 20);
    assert_eq!(
        led.step(),
        [
            Did::Resize(50, 20),
            Did::Wait(true, Some(RESIZE_WAIT - part))
        ]
    );
    led.later(RESIZE_WAIT - part);
    assert_eq!(led.step(), [shown(2), IDLE], "the old frame, at the size");
}

#[test]
fn a_surface_that_gives_no_texture_is_asked_again() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let again = Duration::from_millis(20);
    let mut led = Led::start();
    led.set(|a| a.presented = Presented::Later(again));
    led.thread.put_frame(frame(&gpu, SIZE, &[]));
    assert_eq!(
        led.step(),
        [Did::Present(1, vec![], false), Did::Wait(true, Some(again))]
    );
    assert_eq!(led.step(), [Did::Wait(true, Some(again))], "not before");
    led.set(|a| a.presented = Presented::Yes);
    led.later(again);
    assert_eq!(led.step(), [shown(1), IDLE]);
}

/// What the event thread staged on the surface goes out with a present, or,
/// when none is due, by itself; and also while nothing may be presented.
#[test]
fn a_commit_goes_with_the_present_or_alone() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let mut led = Led::start();
    led.thread.mailbox().commit();
    assert_eq!(led.step(), [Did::Commit, IDLE]);
    led.thread.put_frame(frame(&gpu, SIZE, &[]));
    led.thread.mailbox().commit();
    assert_eq!(led.step(), [shown(1), IDLE]);
    led.set(|a| a.ready = false);
    led.thread.mailbox().commit();
    assert_eq!(led.step(), [Did::Commit, Did::Wait(false, None)]);
}

/// A window nobody can see is presented nothing: its frame stays in its
/// place, what is replaced comes free one a second, and what is newest is
/// shown at once when it is seen again.
#[test]
fn a_window_that_cannot_be_seen_is_presented_nothing() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let surface = Shown::new();
    let registrar = surface.registrar();
    publish(&registrar, texture(&gpu, 1));
    let mut led = Led::start();
    led.thread.put_frame(surface.frame(&gpu));
    led.step();

    led.thread.mailbox().set_visible(false);
    assert!(!led.thread.mailbox().is_visible());
    assert_eq!(led.step(), [Did::Wait(false, None)]);
    for token in 2..=4 {
        publish(&registrar, texture(&gpu, token));
    }
    led.thread.mailbox().surface_frame(0, FrameKind::Texture);
    led.thread.put_frame(surface.frame(&gpu));
    let parked = Did::Wait(false, Some(PARKED_FREE));
    assert_eq!(led.step(), [parked], "nothing presented");
    assert!(led.thread.mailbox().frame_waits(), "not taken");
    assert!(free(&registrar).is_empty());
    led.later(PARKED_FREE);
    led.step();
    assert_eq!(free(&registrar), [1], "one a second");
    led.step();
    assert!(free(&registrar).is_empty());

    led.thread.mailbox().set_visible(true);
    assert_eq!(led.step(), [Did::Present(2, vec![(4, 4)], true), IDLE]);
    assert_eq!(free(&registrar), [2, 3], "the rest at once; 4 is shown");
}

/// Stopped in any wait, it drops the surface before it says it has ended, and
/// the app's textures it had are free.
#[test]
fn it_stops_in_every_wait() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    // Idle.
    assert_eq!(Led::start().stop(), [Did::Dropped]);
    // With a frame not presented: the compositor has not asked for one.
    let led = Led::start();
    led.set(|a| a.ready = false);
    led.step();
    assert_eq!(led.stop(), [Did::Dropped]);
    // Waiting for a frame of a new size.
    let mut led = Led::start();
    led.thread.put_frame(frame(&gpu, SIZE, &[]));
    led.step();
    led.thread.mailbox().set_size(5, 5);
    led.step();
    assert_eq!(led.stop(), [Did::Dropped]);
    // Not visible, with a frame in its place.
    let surface = Shown::new();
    let registrar = surface.registrar();
    publish(&registrar, texture(&gpu, 1));
    let mut led = Led::start();
    led.thread.mailbox().set_visible(false);
    led.step();
    led.thread.put_frame(surface.frame(&gpu));
    let slot = texture_slot_of(surface.0.id()).unwrap();
    assert!(slot.is_placed());
    assert_eq!(led.stop(), [Did::Dropped]);
    assert!(!slot.is_placed(), "the frame nobody took is gone");
}

/// On a lost device it draws nothing more, lets go of the app's textures,
/// says so, and still stops.
#[test]
fn a_lost_device_ends_the_presenting() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let surface = Shown::new();
    let registrar = surface.registrar();
    publish(&registrar, texture(&gpu, 1));
    let slot = texture_slot_of(surface.0.id()).unwrap();
    let mut led = Led::start();
    led.thread.put_frame(surface.frame(&gpu));
    led.step();
    assert!(slot.is_placed());
    led.set(|a| a.lost = true);
    led.thread.mailbox().commit();
    assert_eq!(led.step(), [IDLE]);
    assert!(led.thread.reports().lost());
    assert!(!slot.is_placed());
    led.thread.put_frame(surface.frame(&gpu));
    assert_eq!(led.step(), [IDLE], "no present");
    assert!(!slot.is_placed(), "a late frame is let go of too");
    assert_eq!(led.stop(), [Did::Dropped]);
}

/// A texture of a device that has been replaced is not composited.
#[test]
fn a_texture_of_another_device_is_not_shown() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    // As if a first device were published: 0 stands for it before it is.
    crate::shell::gpu_device::GPU.retire();
    let surface = Shown::new();
    publish(&surface.registrar(), texture(&gpu, 1));
    let mut led = Led::start();
    let mut old = surface.frame(&gpu);
    old.generation += 1;
    led.thread.put_frame(old);
    assert_eq!(led.step(), [Did::Present(1, vec![], true), IDLE]);
}

/// The last handle's drop leaves the newest texture to the frame that shows
/// it, and the frame that no longer places it gives it back.
#[test]
fn a_closed_surfaces_texture_is_free_when_no_frame_places_it() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let surface = Shown::new();
    let registrar = surface.registrar();
    let calls = Arc::new(AtomicUsize::new(0));
    registrar.on_free({
        let calls = calls.clone();
        move || {
            calls.fetch_add(1, Ordering::SeqCst);
        }
    });
    publish(&registrar, texture(&gpu, 7));
    let mut led = Led::start();
    led.thread.put_frame(surface.frame(&gpu));
    led.step();
    drop(surface);
    assert!(free(&registrar).is_empty(), "still on the screen");
    led.thread.mailbox().surface_frame(0, FrameKind::Texture);
    assert_eq!(led.step(), [Did::Present(1, vec![(4, 4)], true), IDLE]);
    led.thread.put_frame(frame(&gpu, SIZE, &[]));
    assert_eq!(led.step(), [shown(2), IDLE]);
    assert_eq!(free(&registrar), [7]);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

/// A capture gets the frame the interface painted last, in a window that
/// cannot be seen too.
#[test]
fn a_capture_shows_the_newest_frame() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let mut led = Led::start();
    let (to, none) = channel();
    led.thread.mailbox().capture(to);
    led.step();
    assert!(none.recv_timeout(LONG).is_err(), "no frame: no picture");
    led.thread.mailbox().set_visible(false);
    led.step();
    led.thread.put_frame(frame(&gpu, (10, 6), &[]));
    let (to, picture) = channel();
    led.thread.mailbox().capture(to);
    assert_eq!(led.step(), [Did::Capture(1), Did::Wait(false, None)]);
    let picture = picture.recv_timeout(LONG).unwrap();
    assert_eq!((picture.texture.width(), picture.texture.height()), (10, 6));
}

/// The app's `on_free` runs on the presenter thread too. Its panic ends that
/// thread, which still lets go of the surface, and goes on in the interface.
#[test]
fn a_panic_ends_the_thread_and_goes_on_in_the_interface() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let surface = Shown::new();
    let registrar = surface.registrar();
    publish(&registrar, texture(&gpu, 1));
    let mut led = Led::start();
    led.thread.put_frame(surface.frame(&gpu));
    led.step();
    drop(surface);
    let on = std::thread::current().id();
    registrar.on_free(move || {
        if std::thread::current().id() != on {
            std::panic::resume_unwind(Box::new("the app's own"));
        }
    });
    led.thread.put_frame(frame(&gpu, SIZE, &[]));
    assert_eq!(led.step(), [Did::Dropped]);
    let reports = led.thread.reports().clone();
    assert!(reports.wait_ended(LONG));
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| resume_panic(&reports)))
        .unwrap_err();
    assert_eq!(*panic.downcast::<&str>().unwrap(), "the app's own");
    resume_panic(&reports);
}

/// The handlers' copies: three, none written while the interface has it, the
/// oldest given up for a new one, and none without a handler.
#[test]
fn composited_copies_are_dropped_and_never_overwritten() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let wanted = Arc::new(AtomicBool::new(false));
    let wakes = Arc::new(Mutex::new(0));
    let reports = Arc::new(Reports::new({
        let wakes = wakes.clone();
        Box::new(move || *wakes.lock().unwrap() += 1)
    }));
    let mut copier = FrameCopier::new(wanted.clone(), reports.clone());
    let picture = picture(&gpu, SIZE);
    let mut present = || -> bool {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let alpha = FrameAlpha::Premultiplied;
        let copy = copier.copy(&gpu.device, &mut encoder, &picture, alpha);
        copy.map(|copy| copier.hand_over(copy)).is_some()
    };
    assert!(!present(), "no handler, no copy");
    // Registered after the presenter started.
    wanted.store(true, Ordering::Release);
    assert!(present());
    assert_eq!(*wakes.lock().unwrap(), 1);
    // A handler works on this one while five more frames go by.
    let held = reports.next_copy().expect("handed over");
    for _ in 0..5 {
        assert!(present());
    }
    assert_eq!(reports.take_copies_dropped(), 3);
    assert_eq!(reports.take_copies_dropped(), 0, "since last asked");
    let queued: Vec<_> = std::iter::from_fn(|| reports.next_copy()).collect();
    assert_eq!(queued.len(), 2);
    assert!(queued.iter().all(|copy| copy.texture != held.texture));
    // All three are in the interface's hands: this frame gets no copy.
    assert!(!present());
    drop(held);
    assert!(present());
    drop(queued);
    wanted.store(false, Ordering::Release);
    assert!(!present());
}
