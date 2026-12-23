//! #1788: the shared device's slot, on slots of the tests' own (the process's
//! is shared by every GPU test). The loss itself is real: `Device::destroy`
//! loses a device, and wgpu calls its device-lost callback at the next poll.
//! The GPU tests are `#[ignore]`d: they need an adapter (lavapipe will do,
//! `cargo test -p rinch --features gpu --lib -- --ignored gpu_device`).
use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::device_life::probe;

fn leaked_slot() -> &'static GpuSlot {
    Box::leak(Box::new(GpuSlot::new()))
}

fn new_device() -> (Instance, GpuHandle) {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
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

/// `note_external_gpu_lost` marks the device the app's windows draw on:
/// the published one, or the one configured while none is published (a hidden
/// window's renderer draws on it all the same). Never a replacement that
/// waits to be taken up, whose predecessor may report late.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_device_an_app_reports_lost_is_the_one_drawn_on() {
    let external = || {
        let (instance, handle) = new_device();
        ExternalGpu {
            instance,
            adapter: handle.adapter,
            device: handle.device,
            queue: handle.queue,
        }
    };
    let publish = |slot: &GpuSlot, gpu: ExternalGpu, life: &DeviceLife| {
        let handle = GpuHandle::new(gpu.device, gpu.queue, gpu.adapter).with_life(life.clone());
        slot.publish(gpu.instance, handle).expect("none published");
    };
    let configured = external();

    let slot = leaked_slot();
    let (_, life) = slot.external_source(&configured);
    slot.note_external_lost();
    assert!(life.is_lost(), "drawn on, though not published");

    let slot = leaked_slot();
    let (gpu, life) = slot.external_source(&configured);
    publish(slot, gpu, &life);
    slot.replace_external(external());
    slot.note_external_lost();
    assert!(life.is_lost(), "the published one");
    slot.retire();
    let (gpu, next) = slot.external_source(&configured);
    slot.note_external_lost();
    assert!(!next.is_lost(), "a late report of the one before");
    publish(slot, gpu, &next);
    slot.note_external_lost();
    assert!(next.is_lost(), "published now");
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
    let (instance, second) = new_device();
    let replacement = second.device.clone();
    let generation = slot.publish(instance, second).expect("the next device");
    assert_eq!(generation, 3, "a retirement and a publish later");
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
