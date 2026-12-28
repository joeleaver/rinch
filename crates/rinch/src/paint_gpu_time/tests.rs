//! The numbers, and (`gpu_*`, CI's `test-gpu (lavapipe)`) whole paints on a
//! device that can measure. The lavapipe tier runs one test at a time: the
//! answer is the process's.

use std::sync::mpsc::sync_channel;

use vello::Scene;
use vello::kurbo::{Affine, Rect};
use vello::peniko::{Color, Fill};

use super::*;
use crate::app::GpuFrame;
use crate::render_surface::compositor_routing_tests::{presenting_lock, test_gpu};
use crate::shell::desktop::{WgpuRenderer, request_rinch_device};
use crate::shell::renderer::set_gpu_presenting;

const SIZE: (u32, u32) = (300, 200);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// Only a device that can measure, and has, answers with a time; the newest
/// paint wins, whatever order the answers come in; a lost device's are gone.
#[test]
fn the_newest_paint_of_the_device_in_use_is_answered() {
    let mut newest = Newest {
        device: None,
        paints: 0,
        measured: None,
    };
    assert_eq!(newest.answer(), PaintGpuTime::Pending);
    let old = DeviceLife::default();
    assert_eq!((newest.paint(&old, true), newest.paint(&old, true)), (1, 2));
    assert_eq!(newest.answer(), PaintGpuTime::Pending);
    newest.note(&old, 1, Duration::ZERO);
    assert_eq!(newest.answer(), PaintGpuTime::Pending, "zero is no time");
    let measured = |paint, time| PaintGpuTime::Measured { paint, time };
    newest.note(&old, 2, ms(5));
    newest.note(&old, 1, ms(9));
    assert_eq!(newest.answer(), measured(2, ms(5)));

    old.note_lost();
    assert_eq!(newest.answer(), PaintGpuTime::Pending);
    let new = DeviceLife::default();
    assert_eq!(newest.paint(&new, true), 3);
    newest.note(&old, 2, ms(5));
    assert_eq!(newest.answer(), PaintGpuTime::Pending, "of the old device");
    newest.note(&new, 3, ms(1));
    assert_eq!(newest.answer(), measured(3, ms(1)));
    newest.paint(&DeviceLife::default(), false);
    assert_eq!(newest.answer(), PaintGpuTime::NotAvailable);
}

/// The spans are added up in the queue's ticks, at any size; one that ends
/// before it begins makes the whole untrue.
#[test]
fn spans_are_added_and_a_wrong_one_is_no_time() {
    let late = u64::MAX - 100;
    let stamps = [late, late + 30, late + 50, late + 70];
    assert_eq!(span_time(&stamps, 2.0), Duration::from_nanos(100));
    assert_eq!(span_time(&[10, 40, 50, 49], 2.0), Duration::ZERO);
}

/// An app that did not ask: no feature, no query set, no answer.
#[test]
fn off_it_makes_nothing() {
    let gpu = crate::render_surface::free_answers_3894_tests::noop_gpu();
    assert_eq!(wanted_features(), wgpu::Features::empty());
    let mut timer = PaintTimer::default();
    let life = DeviceLife::default();
    timer.open(&life, &gpu.device, &gpu.queue);
    assert!(timer.current.is_none());
    timer.close(&life, &gpu.device, &gpu.queue);
    timer.finish(&life, &gpu.device, &gpu.queue);
    assert!(timer.slots.is_empty());
    assert_eq!(paint_gpu_time(), PaintGpuTime::NotAvailable);
}

/// Measuring is on, in an app that presents on the GPU, while this lives.
pub(crate) struct Measuring;

impl Measuring {
    pub(crate) fn start() -> Self {
        set_on(true);
        set_gpu_presenting(true);
        let mut newest = newest();
        newest.device = None;
        newest.measured = None;
        Self
    }
}

impl Drop for Measuring {
    fn drop(&mut self) {
        set_on(false);
        set_gpu_presenting(false);
    }
}

/// A renderer with no window, on a device requested as rinch does.
fn renderer() -> WgpuRenderer {
    let (device, queue) =
        request_rinch_device(&test_gpu().adapter, wgpu::TextureFormat::Rgba8Unorm, None).unwrap();
    on(Arc::new(device), Arc::new(queue))
}

fn on(device: Arc<wgpu::Device>, queue: Arc<wgpu::Queue>) -> WgpuRenderer {
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut r = WgpuRenderer::offscreen(device, queue, SIZE.0, SIZE.1, format);
    r.presenter.stand_in = Some(Vec::new());
    r
}

fn paint(r: &mut WgpuRenderer) {
    let mut scene = Scene::new();
    let rect = Rect::new(20.0, 20.0, 200.0, 150.0);
    let color = Color::from_rgb8(200, 40, 90);
    scene.fill(Fill::NonZero, Affine::IDENTITY, color, None, &rect);
    r.paint_frame(GpuFrame::Full(&scene), false).unwrap();
}

/// The GPU finishes, and its answers are heard.
fn settle(r: &WgpuRenderer) {
    r.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
}

/// The number of the paint measured last.
pub(crate) fn measured() -> u64 {
    match std::thread::spawn(paint_gpu_time).join().unwrap() {
        PaintGpuTime::Measured { paint, time } => {
            assert!(!time.is_zero());
            paint
        }
        other => panic!("{other:?}"),
    }
}

/// A paint has a time, read on another thread; a present that paints
/// nothing, in line or on a presenter thread, leaves it. A lost device's is
/// forgotten, and the next device's paint has its own.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_paint_has_a_time_and_a_present_has_none_3894() {
    let _p = presenting_lock();
    let _on = Measuring::start();
    assert_eq!(paint_gpu_time(), PaintGpuTime::Pending);
    let mut r = renderer();
    paint(&mut r);
    settle(&r);
    let first = measured();
    r.paint_frame(GpuFrame::Unchanged, false).unwrap();
    settle(&r);
    assert_eq!(measured(), first);

    let (to, shown) = sync_channel(0);
    r.presenter.shown_to = Some(to);
    r.presenter.stand_in = Some(Vec::new());
    r.start_presenter(None, None, Box::new(|| {}));
    r.paint_frame(GpuFrame::Unchanged, false).unwrap();
    shown.recv_timeout(Duration::from_secs(60)).unwrap();
    settle(&r);
    assert_eq!(measured(), first);
    drop(shown);
    drop(r);

    let mut r = renderer();
    paint(&mut r);
    settle(&r);
    assert_eq!(measured(), first + 1);
    r.device.destroy();
    r.life.note_lost();
    assert_eq!(paint_gpu_time(), PaintGpuTime::Pending);
    paint(&mut r);
    assert_eq!(paint_gpu_time(), PaintGpuTime::Pending);
    assert!(r.paint_timer.current.is_none());
    let mut r = renderer();
    paint(&mut r);
    settle(&r);
    assert_eq!(measured(), first + 2);
}

/// What another thread submits during a paint, or can, is never in a time:
/// that paint has none, and the next one has.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_paint_another_thread_submits_in_is_not_measured_3894() {
    let _p = presenting_lock();
    let _on = Measuring::start();
    let r = renderer();
    let mut timer = PaintTimer::default();
    let mut paint = |during: &dyn Fn()| {
        timer.open(&r.life, &r.device, &r.queue);
        during();
        timer.close(&r.life, &r.device, &r.queue);
        timer.finish(&r.life, &r.device, &r.queue);
        settle(&r);
        assert!(timer.slots.iter().all(|s| !s.busy.load(Ordering::Acquire)));
        assert_eq!(timer.slots.len(), 1, "given back each time");
        newest().paints
    };
    let submit = || {
        gpu_submit::submit(&r.queue, None);
    };
    // This thread's own submissions are the paint's.
    let first = paint(&submit);
    assert_eq!(measured(), first);
    paint(&|| std::thread::scope(|s| s.spawn(submit).join().unwrap()));
    assert_eq!(measured(), first);

    let (held, is_held) = sync_channel(0);
    let (done, is_done) = sync_channel::<()>(0);
    let holder = std::thread::spawn(move || {
        let _guard = gpu_submit::gpu_submit_guard();
        held.send(()).unwrap();
        let _ = is_done.recv();
    });
    is_held.recv().unwrap();
    paint(&|| {});
    assert_eq!(measured(), first, "it held a guard from before");
    drop(done);
    holder.join().unwrap();
    let last = paint(&|| {});
    assert_eq!(measured(), last);
}

/// Without the feature there is no answer and no query set. With every
/// answer still out a paint is not measured, and makes nothing more.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_no_feature_no_time_and_no_more_than_the_limit_out_3894() {
    let _p = presenting_lock();
    let off = renderer();
    assert!(
        !off.device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY)
    );
    let _on = Measuring::start();
    let mut without = on(off.device.clone(), off.queue.clone());
    paint(&mut without);
    settle(&without);
    assert_eq!(paint_gpu_time(), PaintGpuTime::NotAvailable);
    assert!(without.paint_timer.slots.is_empty());

    let mut r = renderer();
    let out: Vec<_> = (0..IN_FLIGHT)
        .map(|_| r.paint_timer.free_slot(&r.device).unwrap())
        .collect();
    paint(&mut r);
    settle(&r);
    assert_eq!(paint_gpu_time(), PaintGpuTime::Pending);
    assert_eq!(r.paint_timer.slots.len(), IN_FLIGHT);
    out[1].busy.store(false, Ordering::Release);
    paint(&mut r);
    settle(&r);
    assert_eq!(measured(), newest().paints);
}
