//! The surface that sets the pace of a window (`RenderSurfaceHandle::set_pace`,
//! #3894), on a target and a clock the test leads (`test_target`).

use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::Duration;

use super::UiFrame;
use super::pacing::PACE_WAIT;
use super::test_target::{Did, Led, frame};
use super::thread::Presented;
use crate::render_surface::compositor_routing_tests::presenting_lock;
use crate::render_surface::free_answers_3894_tests::{noop_gpu, texture};
use crate::render_surface::{
    FrameKind, InSceneReason, REDRAW_CALLBACK_TEST_LOCK, RenderSurfaceHandle, SurfaceStatus,
    create_render_surface, forget_window_surfaces, mount_render_surface, note_window_surfaces,
    set_presenter, set_redraw_callback, shared_of, texture_slot_of, unregister_render_surface,
};
use crate::shell::desktop::GpuHandle;

const SIZE: (u32, u32) = (16, 16);
/// Nothing is held back.
const IDLE: Did = Did::Wait(true, None);

/// Everything but the pacing surface's next frame waits, this long.
fn held(for_ms: u64) -> Did {
    Did::Wait(false, Some(ms(for_ms)))
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// Two mounted surfaces, each with a texture shown by frame 1.
struct Two {
    led: Led,
    gpu: GpuHandle,
    surfaces: [RenderSurfaceHandle; 2],
}

impl Two {
    /// `pace`: the first sets the pace.
    fn new(pace: bool) -> Self {
        let gpu = noop_gpu();
        let surfaces = [create_render_surface(), create_render_surface()];
        for surface in &surfaces {
            mount_render_surface(surface);
            assert!(surface.gpu_registrar().publish(texture(&gpu, 1)).is_ok());
        }
        surfaces[0].set_pace(pace);
        let mut two = Self {
            led: Led::start(),
            gpu,
            surfaces,
        };
        two.put(&[0, 1]);
        assert_eq!(two.led.step(), [two.shown(1), IDLE], "the first frame");
        two
    }

    /// An interface frame that places these surfaces.
    fn put(&mut self, placed: &[usize]) {
        let ids: Vec<_> = placed.iter().map(|i| self.surfaces[*i].id()).collect();
        let slots: Vec<_> = ids.iter().map(|id| texture_slot_of(*id).unwrap()).collect();
        let mut frame: UiFrame = frame(&self.gpu, SIZE, &slots);
        for (place, id) in frame.surfaces.iter_mut().zip(ids) {
            place.id = id;
            place.shared = shared_of(id).unwrap();
        }
        let _ = self.led.thread.put_frame(frame);
    }

    /// A surface has a new frame.
    fn news(&self, surface: usize) {
        let id = self.surfaces[surface].id();
        let mailbox = self.led.thread.mailbox();
        assert!(mailbox.surface_frame(id, FrameKind::Texture));
    }

    fn waits(&self) -> bool {
        self.led.thread.mailbox().frame_waits()
    }

    /// Frame `serial` presented with both surfaces.
    fn shown(&self, serial: u64) -> Did {
        Did::Present(serial, vec![(4, 4); 2], true)
    }
}

impl Drop for Two {
    fn drop(&mut self) {
        for surface in &self.surfaces {
            unregister_render_surface(surface.id());
        }
    }
}

#[test]
fn everything_else_goes_out_with_the_pacing_surfaces_next_frame() {
    let _p = presenting_lock();
    let mut two = Two::new(true);
    two.news(0);
    assert_eq!(two.led.step(), [two.shown(1), held(100)]);
    two.led.later(ms(40));
    two.news(1);
    assert_eq!(two.led.step(), [held(60)], "another surface");
    two.put(&[0, 1]);
    assert_eq!(two.led.step(), [held(60)], "the interface");
    assert!(two.waits(), "left there, so the interface paints no other");
    two.led.thread.mailbox().set_vsync(false);
    assert_eq!(two.led.step(), [Did::Vsync(false), held(60)]);
    two.news(0);
    assert_eq!(two.led.step(), [two.shown(2), held(100)], "all at once");
    assert!(!two.waits());
}

#[test]
fn without_one_everything_goes_out_at_once() {
    let _p = presenting_lock();
    let two = Two::new(false);
    for surface in [0, 1, 0] {
        two.news(surface);
        assert_eq!(two.led.step(), [two.shown(1), IDLE]);
    }
}

#[test]
fn a_pacing_surface_without_news_is_waited_for_100_ms() {
    let _p = presenting_lock();
    assert_eq!(PACE_WAIT, ms(100));
    let mut two = Two::new(true);
    two.news(0);
    assert_eq!(two.led.step(), [two.shown(1), held(100)]);
    two.put(&[0, 1]);
    two.news(1);
    two.led.later(ms(99));
    assert_eq!(two.led.step(), [held(1)]);
    two.led.later(ms(1));
    assert_eq!(two.led.step(), [two.shown(2), IDLE]);
    // As with none, until it has a frame again.
    two.news(1);
    assert_eq!(two.led.step(), [two.shown(2), IDLE]);
    two.news(0);
    assert_eq!(two.led.step(), [two.shown(2), held(100)]);
    two.news(1);
    assert_eq!(two.led.step(), [held(100)]);
}

#[test]
fn the_one_asked_last_sets_the_pace_and_turned_off_the_one_before() {
    let _p = presenting_lock();
    let two = Two::new(true);
    two.surfaces[1].set_pace(true);
    two.news(1);
    assert_eq!(two.led.step(), [two.shown(1), held(100)]);
    two.news(0);
    assert_eq!(two.led.step(), [held(100)], "the first no longer does");
    two.surfaces[1].set_pace(false);
    two.news(0);
    assert_eq!(two.led.step(), [two.shown(1), held(100)], "it does again");
    two.news(1);
    assert_eq!(two.led.step(), [held(100)]);
    // Asked again, the first is the last.
    two.surfaces[1].set_pace(true);
    two.surfaces[0].set_pace(true);
    two.news(0);
    assert_eq!(two.led.step(), [two.shown(1), held(100)]);
}

/// Through the window it is in, with no paint: the thread is woken, and shows
/// what waited.
#[test]
fn turned_off_what_waited_goes_out_at_once() {
    let _p = presenting_lock();
    let _redraw = REDRAW_CALLBACK_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let window = Some(3894);
    let mut two = Two::new(true);
    let mailbox = two.led.thread.mailbox().clone();
    note_window_surfaces(window, &two.surfaces.each_ref().map(|s| s.id()));
    set_presenter(window, Some(mailbox.clone()));
    two.news(0);
    assert_eq!(two.led.step(), [two.shown(1), held(100)]);
    two.put(&[0, 1]);
    assert_eq!(two.led.step(), [held(100)]);
    assert!(!mailbox.has_mail(false));
    two.surfaces[0].set_pace(false);
    assert!(mailbox.has_mail(false), "the thread is woken");
    assert_eq!(two.led.step(), [two.shown(2), IDLE]);
    set_presenter(window, None);
    forget_window_surfaces(window);
}

#[test]
fn a_pacing_surface_no_longer_placed_holds_nothing() {
    let _p = presenting_lock();
    let mut two = Two::new(true);
    two.news(0);
    assert_eq!(two.led.step(), [two.shown(1), held(100)]);
    two.put(&[1]);
    assert!(two.led.thread.mailbox().has_mail(false), "it is woken");
    assert_eq!(
        two.led.step(),
        [Did::Present(2, vec![(4, 4)], true), IDLE],
        "the frame without it"
    );
}

/// Its frame is not forgotten while the compositor has asked for none, or
/// while a present is put off.
#[test]
fn a_pacing_frame_waits_for_the_compositor_and_takes_the_rest_along() {
    let _p = presenting_lock();
    let mut two = Two::new(true);
    two.led.set(|a| a.ready = false);
    two.news(0);
    assert_eq!(two.led.step(), [Did::Wait(false, None)]);
    two.put(&[0, 1]);
    assert_eq!(two.led.step(), [Did::Wait(false, None)]);
    two.led.later(ms(10));
    two.led.set(|a| {
        a.ready = true;
        a.presented = Presented::Later(ms(5));
    });
    assert_eq!(
        two.led.step(),
        [
            Did::Present(2, vec![(4, 4); 2], false),
            Did::Wait(true, Some(ms(5)))
        ]
    );
    two.led.later(ms(5));
    two.led.set(|a| a.presented = Presented::Yes);
    assert_eq!(two.led.step(), [two.shown(2), held(85)]);
}

/// Each new size waits for a frame of the interface, which rides along; with
/// no more frames of the surface it is shown after 100 ms.
#[test]
fn a_resized_window_is_shown_with_the_pacing_frame_or_after_100_ms() {
    let _p = presenting_lock();
    let mut two = Two::new(true);
    two.news(0);
    assert_eq!(two.led.step(), [two.shown(1), held(100)]);
    for (serial, width) in [(2, 20), (3, 24)] {
        two.led.later(ms(10));
        two.led.thread.mailbox().set_size(width, 16);
        two.put(&[0, 1]);
        assert_eq!(two.led.step(), [Did::Resize(width, 16), held(90)]);
        two.news(0);
        assert_eq!(two.led.step(), [two.shown(serial), held(100)]);
    }
    two.led.thread.mailbox().set_size(28, 16);
    two.put(&[0, 1]);
    assert_eq!(two.led.step(), [Did::Resize(28, 16), held(100)]);
    two.led.later(ms(100));
    assert_eq!(two.led.step(), [two.shown(4), IDLE]);
}

/// What waits for the pacing frame holds no texture back: producers that draw
/// only into those that came free go on.
#[test]
fn a_held_present_keeps_no_texture() {
    let _p = presenting_lock();
    let _redraw = REDRAW_CALLBACK_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut two = Two::new(true);
    // In a window that is shown.
    let window = Some(3894);
    note_window_surfaces(window, &two.surfaces.each_ref().map(|s| s.id()));
    set_redraw_callback(window, Arc::new(|| {}));
    two.news(0);
    assert_eq!(two.led.step(), [two.shown(1), held(100)]);
    two.put(&[0, 1]);
    for surface in [1, 0] {
        let registrar = two.surfaces[surface].gpu_registrar();
        for token in 2..5 {
            assert!(registrar.publish(texture(&two.gpu, token)).is_ok());
            let free: Vec<_> = registrar.take_free().iter().map(|t| t.token).collect();
            assert_eq!(free, [token - 1]);
        }
        two.news(surface);
        let did = two.led.step();
        let went_out = [two.shown(2), held(100)];
        assert_eq!(
            did,
            if surface == 1 {
                &went_out[1..]
            } else {
                &went_out
            }
        );
    }
    forget_window_surfaces(window);
}

#[test]
fn a_shown_window_a_capture_a_lost_device_and_a_stop_do_not_wait() {
    let _p = presenting_lock();
    let holding = || {
        let mut two = Two::new(true);
        two.news(0);
        assert_eq!(two.led.step(), [two.shown(1), held(100)]);
        two.put(&[0, 1]);
        assert_eq!(two.led.step(), [held(100)]);
        two
    };

    let two = holding();
    two.led.thread.mailbox().set_visible(false);
    assert_eq!(two.led.step(), [Did::Wait(false, None)]);
    two.led.thread.mailbox().set_visible(true);
    assert_eq!(two.led.step(), [two.shown(2), IDLE], "shown again");

    let two = holding();
    let (to, _picture) = channel();
    two.led.thread.mailbox().capture(to);
    assert_eq!(two.led.step(), [Did::Capture(2), held(100)]);

    let two = holding();
    two.led.set(|a| a.lost = true);
    let status = || two.led.thread.mailbox().status(two.surfaces[0].id());
    assert_eq!(status(), SurfaceStatus::Presented);
    assert_eq!(two.led.step(), [IDLE], "the frame is let go");
    assert!(!two.waits());
    let none = SurfaceStatus::InScene(InSceneReason::NoPresenterThread);
    assert_eq!(status(), none);

    let two = holding();
    two.led.thread.mailbox().stop();
    assert_eq!(two.led.step(), [Did::Dropped]);
}

/// `GameViewport { pace: true }`, its surface made before it or after.
#[test]
fn a_viewport_that_paces_has_its_surface_do_so() {
    use crate::render_surface::{
        create_render_surface_with_name, mount_pacing_viewport, unmount_pacing_viewport,
    };
    let paces = |name| {
        let surface = create_render_surface_with_name(name);
        let pace = shared_of(surface.id()).unwrap().pace();
        unregister_render_surface(surface.id());
        pace > 0
    };
    let before = create_render_surface_with_name("pace-before-3894");
    let shared = Arc::clone(&shared_of(before.id()).unwrap());
    assert_eq!(shared.pace(), 0);
    mount_pacing_viewport("pace-before-3894");
    assert!(shared.pace() > 0);
    unregister_render_surface(before.id());
    assert!(!paces("pace-after-3894"));
    mount_pacing_viewport("pace-after-3894");
    assert!(paces("pace-after-3894"));
    unmount_pacing_viewport("pace-after-3894");
    assert!(!paces("pace-after-3894"));
    unmount_pacing_viewport("pace-before-3894");
}
