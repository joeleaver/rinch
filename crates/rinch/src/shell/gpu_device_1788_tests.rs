//! #1788: the shared device's slot, on slots of the tests' own (the process's
//! is shared by every GPU test). The loss itself is real: `Device::destroy`
//! loses a device, and wgpu calls its device-lost callback at the next poll.
//! An app's own devices are no-op ones. The other GPU tests are `#[ignore]`d:
//! they need an adapter (lavapipe will do,
//! `cargo test -p rinch --features gpu --lib -- --ignored gpu_device`).
use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::device_life::DeviceLife;
use crate::device_life::probe;
use crate::shell::desktop::ExternalGpu;

fn leaked_slot() -> &'static GpuSlot {
    Box::leak(Box::new(GpuSlot::new()))
}

fn new_device() -> (Instance, GpuHandle) {
    device_of(Instance::new(
        wgpu::InstanceDescriptor::new_without_display_handle_from_env(),
    ))
}

fn device_of(instance: Instance) -> (Instance, GpuHandle) {
    let adapter =
        pollster::block_on(instance.request_adapter(&Default::default())).expect("a GPU adapter");
    let (device, queue) =
        pollster::block_on(adapter.request_device(&Default::default())).expect("a device");
    let handle = GpuHandle::new(Arc::new(device), Arc::new(queue), Arc::new(adapter));
    (instance, handle)
}

/// Lose `device` as a driver reset would, and let wgpu report it.
fn lose(device: &Device) {
    device.destroy();
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
}

#[test]
fn a_loss_is_due_once_and_a_stale_one_is_not() {
    let slot = leaked_slot();
    slot.lost(7, DeviceLostReason::Unknown, "not this slot's device");
    assert_eq!(slot.take_due(), None, "a device of another generation");
    slot.lost(0, DeviceLostReason::Unknown, "driver reset");
    assert_eq!(
        slot.take_due(),
        Some(Due::Loss),
        "the current device's loss is due"
    );
    assert_eq!(slot.take_due(), None, "and due once");
}

/// A device lost before it is published: the watch keeps the driver's reason,
/// for the setup that asks and for the slot it is published in all the same.
#[test]
fn a_loss_before_the_publish_is_kept_and_reported() {
    let slot = leaked_slot();
    let watch = DeviceWatch::unpublished();
    watch.lost(DeviceLostReason::Unknown, "driver fault".into());
    assert_eq!(slot.take_due(), None, "published nowhere yet");
    watch.published(slot, 0);
    assert_eq!(slot.take_due(), Some(Due::Loss));

    let watch = DeviceWatch::unpublished();
    watch.published(slot, 0);
    assert_eq!(slot.take_due(), None);
    assert!(!watch.life().is_lost());
    watch.lost(DeviceLostReason::Unknown, "driver fault".into());
    assert_eq!(slot.take_due(), Some(Due::Loss), "and one after it");
    assert!(watch.life().is_lost(), "what draws on it is told as well");
}

/// wgpu gives no error scope a device-lost error, so only the watch tells the
/// setup of a renderer that its device died under it.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_device_loss_during_setup_is_known_before_the_publish() {
    let (_instance, handle) = new_device();
    let watch = DeviceWatch::new(&handle.device);
    assert_eq!(watch.loss(), None);
    let validation = handle
        .device
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let memory = handle
        .device
        .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    handle.device.destroy();
    let _ = handle.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d::default(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    assert!(pollster::block_on(memory.pop()).is_none());
    assert!(pollster::block_on(validation.pop()).is_none());
    // A destroyed device reports itself at a poll; a driver's loss needs none.
    let _ = handle.device.poll(wgpu::PollType::Poll);
    assert_eq!(watch.loss().as_deref(), Some("Destroyed"));
}

/// wgpu panics when a driver answers a poll with "device lost", so the event
/// loop does not poll a device that reported its loss, by the callback rinch
/// set on it.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_device_known_to_be_lost_is_not_polled() {
    let slot = leaked_slot();
    let (instance, handle) = new_device();
    let watch = DeviceWatch::new(&handle.device);
    let handle = handle.with_life(watch.life().clone());
    let (device, queue) = (handle.device.clone(), handle.queue.clone());
    let generation = slot.publish(instance, handle).expect("the first device");
    slot.watch(&device, &watch, generation);
    let polled = probe::polled(&device, &queue);
    slot.poll_published();
    assert!(polled.load(Ordering::SeqCst), "a live device is polled");
    let polled = probe::polled(&device, &queue);
    watch.lost(DeviceLostReason::Unknown, "driver fault".into());
    slot.poll_published();
    assert!(!polled.load(Ordering::SeqCst), "a lost one is not");
    assert!(slot.handle().is_some(), "published until it is replaced");
}

/// An app's stack, from an instance of its own, on wgpu's no-op backend: it is
/// destroyed, and reports it, as any device, and needs no adapter.
fn external() -> ExternalGpu {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = wgpu::Backends::NOOP;
    descriptor.backend_options.noop.enable = true;
    let (instance, handle) = device_of(Instance::new(descriptor));
    ExternalGpu {
        instance,
        adapter: handle.adapter,
        device: handle.device,
        queue: handle.queue,
    }
}

/// Publish the app's next device, as its first window does; its life.
fn take_up(slot: &GpuSlot, configured: &ExternalGpu) -> DeviceLife {
    let (gpu, life) = slot.external_source(configured);
    publish(slot, gpu, &life);
    life
}

fn publish(slot: &GpuSlot, gpu: ExternalGpu, life: &DeviceLife) {
    let handle = GpuHandle::new(gpu.device, gpu.queue, gpu.adapter).with_life(life.clone());
    slot.publish(gpu.instance, handle).expect("none published");
}

/// Have wgpu report the loss of `gpu`'s device to `slot`, as the callback an
/// app installs reports it to rinch.
fn report_losses(slot: &'static GpuSlot, gpu: &ExternalGpu) {
    let reporter = gpu.loss_reporter();
    gpu.device
        .set_device_lost_callback(move |_, _| slot.external_lost(&reporter.device));
}

/// The app moves from A to B, then destroys A: B is drawn on still. The two
/// come from two instances, whose devices wgpu's `==` takes for one.
#[test]
fn a_late_loss_of_a_replaced_device_spares_its_successor() {
    let slot = leaked_slot();
    let (a, b) = (external(), external());
    assert!(*a.device == *b.device, "told apart by their `Arc`s only");
    report_losses(slot, &a);
    report_losses(slot, &b);
    let life_a = take_up(slot, &a);

    slot.replace_external(b.clone());
    lose(&a.device);
    assert!(life_a.is_lost(), "drawn on until the move");
    slot.retire();
    let life_b = take_up(slot, &a);
    assert!(!life_b.is_lost(), "A's loss, before B was taken up");
    slot.external_lost(&a.loss_reporter().device);
    assert!(!life_b.is_lost(), "and after");

    lose(&b.device);
    assert!(life_b.is_lost(), "its own");
}

/// A replacement lost before rinch takes it up, and one lost before the app
/// even hands it over, are known to be lost when they are taken up.
#[test]
fn a_loss_of_a_replacement_not_taken_up_yet_is_kept() {
    let slot = leaked_slot();
    let (a, b, c) = (external(), external(), external());
    report_losses(slot, &b);
    report_losses(slot, &c);
    let life_a = take_up(slot, &a);

    slot.replace_external(b.clone());
    lose(&b.device);
    assert!(!life_a.is_lost(), "A is still drawn on");
    slot.retire();
    assert!(take_up(slot, &a).is_lost(), "handed over, then lost");

    lose(&c.device);
    slot.replace_external(c);
    slot.retire();
    assert!(take_up(slot, &a).is_lost(), "lost, then handed over");

    slot.replace_external(external());
    slot.retire();
    assert!(!take_up(slot, &a).is_lost(), "a live one ends it");
}

/// The device in use, handed over once more, has one life still: its loss
/// reaches the windows drawing on it before the handover is dealt with.
#[test]
fn a_device_handed_over_again_keeps_its_life() {
    let slot = leaked_slot();
    let a = external();
    report_losses(slot, &a);
    let life = take_up(slot, &a);
    slot.replace_external(a.clone());
    lose(&a.device);
    assert!(life.is_lost(), "what is drawn on now");
    assert!(slot.external_source(&a).1.is_lost(), "and taken up next");
}

/// The public reporter reaches the process's slot. Safe beside the other GPU
/// tests: it only lists a device of its own there.
#[test]
fn report_lost_marks_the_device_in_the_process_slot() {
    let gpu = external();
    assert!(!GPU.external_source(&gpu).1.is_lost());
    gpu.loss_reporter().clone().report_lost();
    assert!(GPU.external_source(&gpu).1.is_lost());
}

/// The first device's loss before any window asked for it (the callback is
/// installed before `App::run`).
#[test]
fn a_loss_before_the_first_window_is_kept() {
    let slot = leaked_slot();
    let configured = external();
    report_losses(slot, &configured);
    lose(&configured.device);
    assert!(slot.external_source(&configured).1.is_lost());
}

/// The callback's reporter does not keep its device alive, and a device that
/// is gone is forgotten.
#[test]
fn a_reporter_holds_no_device() {
    let slot = leaked_slot();
    let a = external();
    let reporter = a.loss_reporter();
    report_losses(slot, &a);
    slot.external_lost(&reporter.device);
    drop(a);
    assert_eq!(reporter.device.strong_count(), 0);
    slot.external_source(&external());
    let known = slot.external.lock().unwrap().known_devices();
    assert_eq!(known, 1, "the live one only");
}

/// Building a renderer on a device already lost reports no error (wgpu gives
/// a device-lost one to no scope): a lost replacement is taken up, its windows
/// wait on it for the next one, and the startup rule does not panic.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_device_a_renderer_starts_on_a_lost_device() {
    let (_instance, gpu) = new_device();
    lose(&gpu.device);
    let memory = gpu.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let validation = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let renderer =
        crate::gpu_init::new_renderer(&gpu.device, crate::gpu_antialiasing::scene_aa_support());
    let validation = pollster::block_on(validation.pop());
    let memory = pollster::block_on(memory.pop());
    assert!(renderer.is_ok(), "{:?}", renderer.err());
    assert!(validation.is_none(), "{validation:?}");
    assert!(memory.is_none(), "{memory:?}");
}

/// The deprecated `note_external_gpu_lost` marks the device the app's windows draw on:
/// the published one, or the one configured while none is published (a hidden
/// window's renderer draws on it all the same). Never a replacement that
/// waits to be taken up, whose predecessor may report late.
#[test]
fn gpu_device_an_app_reports_lost_is_the_one_drawn_on() {
    let configured = external();

    let slot = leaked_slot();
    let (_, life) = slot.external_source(&configured);
    slot.note_external_lost(&configured);
    assert!(life.is_lost(), "drawn on, though not published");

    let slot = leaked_slot();
    let (gpu, life) = slot.external_source(&configured);
    publish(slot, gpu, &life);
    slot.replace_external(external());
    slot.note_external_lost(&configured);
    assert!(life.is_lost(), "the published one");
    slot.retire();
    let (gpu, next) = slot.external_source(&configured);
    slot.note_external_lost(&configured);
    assert!(!next.is_lost(), "a late report of the one before");
    publish(slot, gpu.clone(), &next);
    slot.note_external_lost(&configured);
    assert!(next.is_lost(), "published now");

    // It may have been another's loss: handed over again, it is drawn on.
    slot.replace_external(gpu);
    slot.retire();
    assert!(!take_up(slot, &configured).is_lost());
}

#[test]
fn listeners_hear_each_replacement_and_may_add_listeners() {
    let heard: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let h = heard.clone();
    on_gpu_device_replaced(move |handle| {
        h.borrow_mut().push(if handle.is_some() {
            "first: some"
        } else {
            "first: none"
        });
        let again = h.clone();
        on_gpu_device_replaced(move |_| again.borrow_mut().push("added"));
    });
    announce(None);
    assert_eq!(*heard.borrow(), ["first: none"]);
    announce(None);
    assert_eq!(*heard.borrow(), ["first: none", "first: none", "added"]);
    LISTENERS.with(|l| l.borrow_mut().clear());
}

#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_device_loss_is_detected_and_the_device_replaced_1788() {
    let slot = leaked_slot();
    let (instance, first) = new_device();
    let device = first.device.clone();
    let watch = DeviceWatch::new(&device);
    let generation = slot.publish(instance, first).expect("the first device");
    slot.watch(&device, &watch, generation);
    assert_eq!(generation, 1);
    assert!(
        slot.take_announcement().is_none(),
        "the first device is no news"
    );

    lose(&device);
    assert_eq!(
        slot.take_due(),
        Some(Due::Loss),
        "the loss reached the slot"
    );

    slot.retire();
    assert!(slot.handle().is_none(), "the lost device is not handed out");
    assert!(
        matches!(slot.take_announcement(), Some(None)),
        "between the two, the app hears of no device"
    );
    #[cfg(surface_worker)]
    assert!(slot.gave_up(), "and a surface worker of the same");
    let (instance, second) = new_device();
    let replacement = second.device.clone();
    let generation = slot.publish(instance, second).expect("the next device");
    assert_eq!(generation, 3, "a retirement and a publish later");
    #[cfg(surface_worker)]
    assert!(!slot.gave_up(), "there is one again");
    let Some(Some(announced)) = slot.take_announcement() else {
        panic!("the replacement is announced");
    };
    assert!(Arc::ptr_eq(&announced.device, &replacement));
    assert_eq!(
        announced.generation(),
        3,
        "the handle names its own generation"
    );
    assert!(Arc::ptr_eq(&slot.handle().unwrap().device, &replacement));
}

#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_device_loss_of_a_retired_device_is_ignored_1788() {
    let slot = leaked_slot();
    let (instance, first) = new_device();
    let device = first.device.clone();
    let watch = DeviceWatch::new(&device);
    let generation = slot.publish(instance, first).expect("the first device");
    slot.watch(&device, &watch, generation);
    slot.retire();
    lose(&device);
    assert_eq!(
        slot.take_due(),
        None,
        "a device already replaced reports late"
    );
}

#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_device_an_external_replacement_is_due_and_presented_with_1788() {
    let slot = leaked_slot();
    let (instance, handle) = new_device();
    let configured = ExternalGpu {
        instance,
        adapter: handle.adapter,
        device: handle.device,
        queue: handle.queue,
    };
    assert!(Arc::ptr_eq(
        &slot.external_source(&configured).0.device,
        &configured.device
    ));
    let (instance, handle) = new_device();
    let replacement = handle.device.clone();
    slot.replace_external(ExternalGpu {
        instance,
        adapter: handle.adapter,
        device: handle.device,
        queue: handle.queue,
    });
    assert_eq!(
        slot.take_due(),
        Some(Due::Handover),
        "the app's replacement is due, and is no loss"
    );
    assert!(Arc::ptr_eq(
        &slot.external_source(&configured).0.device,
        &replacement
    ));
}

/// Map a buffer made on `device`: a validation error once the device is
/// gone (the buffer is invalid), which wgpu's default handler panics on.
fn provoke_error(device: &Device) {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("made on a lost device"),
        size: 256,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
}

/// A frame drawn on the device between its loss and its replacement makes
/// errors; they are dropped, not a panic. `destroy` without a poll is the
/// hard case: the device reports its loss only at a poll, which the error
/// handler gives it.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_device_errors_on_a_lost_device_do_not_panic_1788() {
    let slot = leaked_slot();
    let (instance, first) = new_device();
    let device = first.device.clone();
    let watch = DeviceWatch::new(&device);
    let generation = slot.publish(instance, first).expect("the first device");
    slot.watch(&device, &watch, generation);
    device.destroy();
    provoke_error(&device);
    assert_eq!(
        slot.take_due(),
        Some(Due::Loss),
        "the handler's poll let the loss be reported"
    );
    provoke_error(&device);
}
