//! `on_frame_composited_on_presenter`'s handlers on a thread of their own, and
//! in line with the other form's.

use std::sync::atomic::AtomicU32;

use super::super::{PresenterHandlers, hand_over_copy, hand_over_frame, on_frame_composited};
use super::*;
use crate::render_surface::free_answers_3894_tests::noop_gpu;

fn texture(device: &wgpu::Device) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 4,
            height: 2,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

/// Hand a frame over as a presenter thread does, on one.
fn present_elsewhere(handlers: &PresenterHandlers) -> std::thread::Result<()> {
    let gpu = noop_gpu();
    let sent = handlers.sent.clone();
    let run = move || {
        let picture = texture(&gpu.device);
        sent.hand_over(&gpu.device, &gpu.queue, &picture, FrameAlpha::Straight);
    };
    std::thread::spawn(run).join()
}

fn counting(count: &Arc<AtomicU32>) -> impl FnMut(&mut CompositedFrame<'_>) + Send + use<> {
    let count = count.clone();
    move |frame| {
        assert_eq!(frame.size, (4, 2));
        count.fetch_add(1, Ordering::Relaxed);
    }
}

/// It goes with its component, or its subscription, from any thread.
#[test]
fn a_handler_runs_until_it_is_removed() {
    let handlers = super::super::presenter_handlers();
    let count = Arc::new(AtomicU32::new(0));
    let runs = |want| {
        present_elsewhere(&handlers).unwrap();
        assert_eq!(count.load(Ordering::Relaxed), want);
    };
    let scope = rinch_core::reactive::Scope::new();
    drop(scope.run(|| on_frame_composited_on_presenter(counting(&count))));
    runs(1);
    scope.dispose();
    runs(1);
    let kept = rinch_core::unowned(|| on_frame_composited_on_presenter(counting(&count)));
    runs(2);
    std::thread::spawn(|| kept.cancel()).join().unwrap();
    runs(2);
    drop(rinch_core::unowned(|| {
        on_frame_composited_on_presenter(counting(&count))
    }));
    runs(2);
    assert_eq!(Arc::strong_count(&count), 1, "their captures are dropped");
}

/// One can cancel itself, and another that is to run in the same frame.
#[test]
fn a_handler_can_cancel_itself_and_the_next() {
    let handlers = super::super::presenter_handlers();
    let count = Arc::new(AtomicU32::new(0));
    let subscriptions = Arc::new(Mutex::new(Vec::new()));
    let mut first = counting(&count);
    let to_cancel = subscriptions.clone();
    let of_first = rinch_core::unowned(|| {
        on_frame_composited_on_presenter(move |frame| {
            first(frame);
            to_cancel.lock().unwrap().clear();
        })
    });
    let next = rinch_core::unowned(|| on_frame_composited_on_presenter(counting(&count)));
    subscriptions.lock().unwrap().extend([of_first, next]);
    for _ in 0..2 {
        present_elsewhere(&handlers).unwrap();
        assert_eq!(count.load(Ordering::Relaxed), 1);
    }
    assert_eq!(Arc::strong_count(&count), 1);
}

/// In line both forms run, in the order they were registered; a copy is for
/// the other form alone.
#[test]
fn both_forms_run_in_their_order_in_line() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let note = |name: &'static str| {
        let log = log.clone();
        move |_: &mut CompositedFrame<'_>| log.lock().unwrap().push(name)
    };
    let _kept = rinch_core::unowned(|| {
        [
            on_frame_composited_on_presenter(note("sent")),
            on_frame_composited(note("local")),
            on_frame_composited_on_presenter(note("sent too")),
        ]
    });
    let gpu = noop_gpu();
    let picture = texture(&gpu.device);
    hand_over_frame(&gpu.device, &gpu.queue, &picture, FrameAlpha::Straight);
    assert_eq!(*log.lock().unwrap(), ["sent", "local", "sent too"]);
    log.lock().unwrap().clear();
    hand_over_copy(&gpu.device, &gpu.queue, &picture, FrameAlpha::Straight);
    assert_eq!(*log.lock().unwrap(), ["local"]);
}

/// A panic passes through to the presenter thread's own end.
#[test]
fn a_panic_in_a_handler_goes_on() {
    let handlers = super::super::presenter_handlers();
    let _kept = rinch_core::unowned(|| {
        on_frame_composited_on_presenter(|_| std::panic::panic_any("the app's"))
    });
    let panic = present_elsewhere(&handlers).unwrap_err();
    assert_eq!(*panic.downcast::<&str>().unwrap(), "the app's");
}
