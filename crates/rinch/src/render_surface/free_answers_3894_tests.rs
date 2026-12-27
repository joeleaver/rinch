//! #3894, stage P2: when a published texture may be drawn into again.
//!
//! The slot's rules, on wgpu's no-op backend, which needs no adapter. What a
//! window's composite reads is tested on a real one, in
//! `shell/rinch_runtime/paint/free_answers_3894_tests.rs`. All hold
//! `presenting_lock`: a device replaced by another test would make every
//! texture here a replaced device's.

use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{Receiver, TryRecvError, channel, sync_channel};
use std::time::Duration;

use super::compositor_routing_tests::presenting_lock;
use super::read_probe::{self, Point};
use super::*;
use crate::shell::desktop::{GpuHandle, gpu_generation};
use crate::shell::gpu_device::GPU;

/// The window these tests show surfaces in: no other test's.
const WINDOW: Option<u64> = Some(3_894);

pub(crate) fn noop_gpu() -> GpuHandle {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = wgpu::Backends::NOOP;
    descriptor.backend_options.noop.enable = true;
    let instance = wgpu::Instance::new(descriptor);
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    GpuHandle::new(Arc::new(device), Arc::new(queue), Arc::new(adapter))
}

/// A finished 4×4 texture of the current device's generation.
pub(crate) fn texture(gpu: &GpuHandle, token: u64) -> SurfaceTexture {
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("published"),
        size: wgpu::Extent3d {
            width: 4,
            height: 4,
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
    SurfaceTexture {
        view: texture.create_view(&Default::default()),
        texture,
        size: (4, 4),
        generation: gpu_generation(),
        token,
    }
}

fn tokens(free: Vec<SurfaceTexture>) -> Vec<u64> {
    free.iter().map(|t| t.token).collect()
}

fn publish(registrar: &GpuTextureRegistrar, frame: SurfaceTexture) {
    assert!(registrar.publish(frame).is_ok(), "of the current device");
}

/// `surface` is in [`WINDOW`], which is shown.
fn show(surface: &RenderSurfaceHandle) {
    set_redraw_callback(WINDOW, Arc::new(|| {}));
    note_window_surfaces(WINDOW, &[surface.id()]);
}

/// Count the `on_free` calls.
fn count_calls(registrar: &GpuTextureRegistrar) -> Arc<AtomicUsize> {
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    registrar.on_free(move || {
        c.fetch_add(1, Ordering::SeqCst);
    });
    calls
}

/// The end of a test, a failed one too.
struct Cleanup(usize);
impl Drop for Cleanup {
    fn drop(&mut self) {
        read_probe::set(None);
        unregister_render_surface(self.0);
        forget_window_surfaces(WINDOW);
    }
}

#[test]
fn a_texture_replaced_unseen_is_free_at_once() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let surface = create_render_surface();
    let _c = Cleanup(surface.id());
    mount_render_surface(&surface);
    show(&surface);
    let registrar = surface.gpu_registrar();
    let calls = count_calls(&registrar);
    publish(&registrar, texture(&gpu, 1));
    assert!(registrar.take_free().is_empty(), "the newest is the slot's");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    publish(&registrar, texture(&gpu, 2));
    assert_eq!(calls.load(Ordering::SeqCst), 1, "announced");
    assert_eq!(tokens(registrar.take_free()), [1]);
    assert!(registrar.take_free().is_empty(), "handed back once");
}

/// A texture of `set_texture_source` replaces a published one and never comes
/// back itself.
#[test]
fn a_texture_source_replaces_a_published_texture_and_is_not_handed_back() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let surface = create_render_surface();
    let _c = Cleanup(surface.id());
    mount_render_surface(&surface);
    show(&surface);
    let registrar = surface.gpu_registrar();
    publish(&registrar, texture(&gpu, 1));
    let own = texture(&gpu, 9);
    registrar.set_texture_source(own.texture, own.view, 4, 4);
    assert_eq!(tokens(registrar.take_free()), [1]);
    publish(&registrar, texture(&gpu, 2));
    assert!(registrar.take_free().is_empty());
}

/// Every reader counts: the texture is free after the last lets go.
#[test]
fn a_replaced_texture_waits_for_its_last_hold() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let surface = create_render_surface();
    let _c = Cleanup(surface.id());
    mount_render_surface(&surface);
    show(&surface);
    let registrar = surface.gpu_registrar();
    let calls = count_calls(&registrar);
    publish(&registrar, texture(&gpu, 1));
    let window = surface.texture_slot.hold();
    let readback = surface.texture_slot.hold();
    publish(&registrar, texture(&gpu, 2));
    drop(window);
    assert!(registrar.take_free().is_empty(), "one still reads it");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    drop(readback);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(tokens(registrar.take_free()), [1]);
}

/// The read-back holds the texture until its copy is submitted, and no lock:
/// a thread that publishes meanwhile does not wait, neither before the submit
/// nor while the result is waited for.
#[test]
fn a_texture_replaced_during_a_readback_is_free_after_its_submit() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let surface = create_render_surface();
    let _c = Cleanup(surface.id());
    mount_render_surface(&surface);
    show(&surface);
    let registrar = surface.gpu_registrar();
    publish(&registrar, texture(&gpu, 1));

    type Seen = Vec<(Point, Vec<u64>)>;
    let seen: Arc<Mutex<Seen>> = Arc::default();
    let log = seen.clone();
    let (r, g) = (registrar.clone(), gpu.clone());
    read_probe::set(Some(Box::new(move |point| {
        let next = texture(&g, if point == Point::Held { 2 } else { 3 });
        let free = elsewhere(&r, move |r| {
            publish(r, next);
            tokens(r.take_free())
        });
        log.lock().unwrap().push((point, free));
    })));
    readback_on(&gpu, &[surface.id()]);
    assert_eq!(
        *seen.lock().unwrap(),
        [(Point::Held, vec![]), (Point::Submitted, vec![1, 2])],
        "1 is read by the submission, 2 was replaced unseen"
    );
}

/// Run `f` on another thread, which must finish while this one waits here: a
/// lock this thread holds would keep it from it.
fn elsewhere<R: Send + 'static>(
    registrar: &GpuTextureRegistrar,
    f: impl FnOnce(&GpuTextureRegistrar) -> R + Send + 'static,
) -> R {
    let registrar = registrar.clone();
    let (done, answer) = channel();
    std::thread::spawn(move || drop(done.send(f(&registrar))));
    answer
        .recv_timeout(Duration::from_secs(20))
        .expect("the call waited for this thread")
}

/// Hidden and shown, unmounted and mounted, the surface keeps the one texture
/// it was given, and it is never handed back: it is drawn again.
#[test]
fn the_newest_texture_survives_a_hide_and_an_unmount() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let surface = create_render_surface();
    let _c = Cleanup(surface.id());
    let registrar = surface.gpu_registrar();
    let calls = count_calls(&registrar);
    assert!(!registrar.is_visible(), "not mounted");
    mount_render_surface(&surface);
    assert!(!registrar.is_visible(), "no window has painted it");
    show(&surface);
    assert!(registrar.is_visible());
    publish(&registrar, texture(&gpu, 1));

    clear_redraw_callback(WINDOW);
    assert!(!registrar.is_visible(), "hidden");
    show(&surface);
    assert!(registrar.is_visible(), "shown");
    assert!(surface.texture_slot.hold().is_some(), "drawn again");

    unregister_render_surface(surface.id());
    assert!(!registrar.is_visible(), "unmounted");
    mount_render_surface(&surface);
    show(&surface);
    assert!(registrar.is_visible(), "mounted");
    assert!(surface.texture_slot.hold().is_some(), "drawn again");

    assert!(registrar.take_free().is_empty());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

/// The last handle's drop frees the newest texture, once nothing holds it,
/// and lets go of the callback, whose dropped sender ends a waiting thread.
#[test]
fn dropping_the_last_handle_frees_the_newest_texture() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let surface = create_render_surface();
    let id = surface.id();
    let _c = Cleanup(id);
    mount_render_surface(&surface);
    show(&surface);
    let registrar = surface.gpu_registrar();
    let (freed, wait) = channel();
    // It owns a registrar, as an app's may: that keeps nothing alive.
    let own = registrar.clone();
    registrar.on_free(move || {
        let _own = &own;
        let _ = freed.send(());
    });
    publish(&registrar, texture(&gpu, 1));
    let held = surface.texture_slot.hold();
    drop(surface);
    assert!(registrar.take_free().is_empty(), "mounted: still shown");
    unregister_render_surface(id);
    assert!(
        registrar.take_free().is_empty(),
        "a submission will read it"
    );
    drop(held);
    assert_eq!(tokens(registrar.take_free()), [1]);
    assert_eq!(wait.try_recv(), Ok(()), "announced");
    let gone = Err(TryRecvError::Disconnected);
    assert_eq!(wait.try_recv(), gone, "and the callback is dropped");
}

/// The guide's loop goes on for a moment after the last handle is gone, one
/// texture still held by a present: it runs out of textures and is told.
#[test]
fn a_producer_loop_ends_once_the_surface_is_closed() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let surface = create_render_surface();
    let id = surface.id();
    let _c = Cleanup(id);
    mount_render_surface(&surface);
    show(&surface);
    let registrar = surface.gpu_registrar();
    let (freed, wait) = sync_channel(1);
    registrar.on_free(move || {
        let _ = freed.try_send(());
    });
    let mut free: Vec<_> = (1..=3).map(|token| texture(&gpu, token)).collect();
    // Until the loop would wait, or ends.
    let mut run = |turns: usize| {
        for _ in 0..turns {
            free.extend(registrar.take_free());
            match free.pop() {
                Some(target) => publish(&registrar, target),
                None => match wait.try_recv() {
                    Ok(()) => {}
                    Err(end) => return Some(end),
                },
            }
        }
        None
    };
    assert_eq!(run(5), None, "a visible surface keeps it supplied");
    let held = surface.texture_slot.hold();
    drop(surface);
    unregister_render_surface(id);
    assert_eq!(run(20), Some(TryRecvError::Empty), "one is still read");
    drop(held);
    assert_eq!(run(20), Some(TryRecvError::Disconnected));
}

/// A callback that owns a registrar and publishes what it takes does not keep
/// a closed surface's slot.
#[test]
fn a_republishing_callback_goes_with_its_surface() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let surface = create_render_surface();
    let id = surface.id();
    let _c = Cleanup(id);
    mount_render_surface(&surface);
    show(&surface);
    let registrar = surface.gpu_registrar();
    let slot = Arc::downgrade(&surface.texture_slot.shared());
    let r = registrar.clone();
    registrar.on_free(move || {
        for texture in r.take_free() {
            publish(&r, texture);
        }
    });
    publish(&registrar, texture(&gpu, 1));
    publish(&registrar, texture(&gpu, 2));
    drop(registrar);
    drop(surface);
    unregister_render_surface(id);
    assert_eq!(slot.strong_count(), 0);
}

/// Asking for the live texture never calls the app, which may use the registry
/// the asker has borrowed: the walk over every slot gives a lost one back.
#[test]
fn asking_for_a_lost_texture_does_not_free_it() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let surface = create_render_surface();
    let _c = Cleanup(surface.id());
    mount_render_surface(&surface);
    show(&surface);
    let registrar = surface.gpu_registrar();
    let calls = count_calls(&registrar);
    publish(&registrar, texture(&gpu, 1));
    GPU.retire();
    GPU.retire();
    assert!(!surface.texture_slot.has_texture());
    assert!(surface.texture_slot.hold().is_none());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    drop_lost_textures();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(tokens(registrar.take_free()), [1]);
}

/// Every surface's textures of a replaced device come back, with their old
/// generation, and one that comes late is refused.
#[test]
fn a_replaced_device_returns_every_texture_and_refuses_new_ones_of_it() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let mounted = create_render_surface();
    let _c = Cleanup(mounted.id());
    mount_render_surface(&mounted);
    show(&mounted);
    let unmounted = create_render_surface();
    // As if a first device were published: 0 stands for it before it is.
    GPU.retire();
    let old = gpu_generation();
    let (m, u) = (mounted.gpu_registrar(), unmounted.gpu_registrar());
    let calls = count_calls(&u);
    publish(&m, texture(&gpu, 1));
    // Hidden: 2 waits its second, 3 is the newest.
    publish(&u, texture(&gpu, 2));
    publish(&u, texture(&gpu, 3));
    assert!(u.take_free().is_empty());
    let late = texture(&gpu, 4);

    // What `replace_gpu_device` does, with no device published here.
    GPU.retire();
    forget_gpu_device();
    GPU.take_announcement();

    let from = |r: &GpuTextureRegistrar| {
        let mut back: Vec<_> = r
            .take_free()
            .iter()
            .map(|t| (t.token, t.generation))
            .collect();
        back.sort();
        back
    };
    assert_eq!(from(&m), [(1, old)]);
    assert_eq!(from(&u), [(2, old), (3, old)]);
    assert!(calls.load(Ordering::SeqCst) > 0);
    assert!(mounted.texture_slot.is_empty() && unmounted.texture_slot.is_empty());
    let refused = m.publish(late).expect_err("made on the replaced device");
    assert_eq!(refused.token, 4);
    assert!(!mounted.has_texture_source());
    publish(&m, texture(&gpu, 5));
}

/// A callback may publish: what that frees is there when it returns, and does
/// not call it again from inside itself, which would never end.
#[test]
fn on_free_may_publish() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let surface = create_render_surface();
    let _c = Cleanup(surface.id());
    mount_render_surface(&surface);
    show(&surface);
    let registrar = surface.gpu_registrar();
    let calls = Arc::new(AtomicUsize::new(0));
    let (c, r) = (calls.clone(), registrar.clone());
    registrar.on_free(move || {
        if c.fetch_add(1, Ordering::SeqCst) > 10 {
            return; // called without end
        }
        for frame in r.take_free() {
            publish(&r, frame);
        }
    });
    publish(&registrar, texture(&gpu, 1));
    publish(&registrar, texture(&gpu, 2));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(tokens(registrar.take_free()), [2], "1 replaced it");
    publish(&registrar, texture(&gpu, 3));
    assert_eq!(calls.load(Ordering::SeqCst), 2, "the next is announced");
}

/// A producer of a hidden window that waits for free textures gets one a
/// second, and what still waits when the window is shown at once.
#[test]
fn a_hidden_window_frees_one_replaced_texture_a_second() {
    use rinch_core::timer::virtual_time;
    struct Clock;
    impl Drop for Clock {
        fn drop(&mut self) {
            virtual_time::uninstall();
        }
    }
    let _p = presenting_lock();
    rinch_core::mark_host_thread();
    virtual_time::install();
    let _clock = Clock;
    let gpu = noop_gpu();
    let surface = create_render_surface();
    let _c = Cleanup(surface.id());
    mount_render_surface(&surface);
    show(&surface);
    clear_redraw_callback(WINDOW);
    let registrar = surface.gpu_registrar();
    let calls = count_calls(&registrar);
    for token in 1..=5 {
        publish(&registrar, texture(&gpu, token));
    }
    let start = virtual_time::elapsed().unwrap();
    let at = |ms: u64| {
        let to = start + Duration::from_millis(ms);
        rinch_core::drain_main_callbacks();
        while let Some(id) = virtual_time::take_due(to, u64::MAX) {
            rinch_core::timer::fire_timeout(id);
            rinch_core::drain_main_callbacks();
        }
        virtual_time::advance_to(to);
        rinch_core::drain_main_callbacks();
        tokens(registrar.take_free())
    };
    assert!(at(999).is_empty());
    assert_eq!(at(1000), [1]);
    assert!(at(1999).is_empty());
    assert_eq!(at(2000), [2]);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    show(&surface);
    assert_eq!(tokens(registrar.take_free()), [3, 4]);
    assert!(at(9000).is_empty(), "5 is the newest");
}

/// A surface on an interface thread beside the main one (#3895): `publish`
/// from a worker wakes that thread, and its timer, no other's, frees what was
/// replaced, `on_free` running there.
#[test]
fn a_surface_on_a_second_interface_thread_is_served_by_that_thread() {
    use rinch_core::timer::{fire_timeout, virtual_time};
    let _p = presenting_lock();
    let gpu = noop_gpu();
    std::thread::spawn(move || {
        // Never the main one, which only `register_main_thread` makes.
        rinch_core::mark_host_thread();
        virtual_time::install();
        // Which threads woke this one. Other tests' closures for no thread in
        // particular do too, and the waker is called once until re-armed.
        let wakers = Arc::new(Mutex::new(Vec::new()));
        let w = wakers.clone();
        let _waker = rinch_core::add_host_waker(move || {
            w.lock().unwrap().push(std::thread::current().id());
        });
        let (surface, registrar) = loop {
            let surface = create_render_surface();
            assert!(!surface.home.is_main());
            assert_eq!(surface.texture_slot.home, surface.home, "its timers'");
            let registrar = surface.gpu_registrar();
            rinch_core::main_callbacks_pending(); // re-arms
            wakers.lock().unwrap().clear();
            let g = gpu.clone();
            let publisher = elsewhere(&registrar, move |r| {
                publish(r, texture(&g, 1));
                std::thread::current().id()
            });
            let woken_by = std::mem::take(&mut *wakers.lock().unwrap());
            if woken_by.contains(&publisher) {
                break (surface, registrar);
            }
            // Only another test's wake may have come in its place.
            assert!(!woken_by.is_empty(), "not told of the new texture");
        };
        let (freed, wait) = channel();
        registrar.on_free(move || {
            let _ = freed.send(std::thread::current().id());
        });
        rinch_core::drain_main_callbacks();
        elsewhere(&registrar, move |r| publish(r, texture(&gpu, 2)));
        rinch_core::drain_main_callbacks();
        assert_eq!(wait.try_recv(), Err(TryRecvError::Empty), "in a second");
        let due = virtual_time::elapsed().unwrap() + Duration::from_secs(1);
        // Every timer due: with no main thread in the process, this one also
        // drains what other tests queued for no thread, their timers with it.
        while let Some(id) = virtual_time::take_due(due, u64::MAX) {
            fire_timeout(id);
        }
        assert_eq!(wait.try_recv(), Ok(std::thread::current().id()));
        assert_eq!(tokens(registrar.take_free()), [1]);
        drop(surface);
        virtual_time::uninstall();
    })
    .join()
    .unwrap();
}

/// The four calls from a thread, the surface's own thread waiting outside
/// every one of them.
#[test]
fn the_four_calls_work_from_another_thread() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let surface = create_render_surface();
    let _c = Cleanup(surface.id());
    mount_render_surface(&surface);
    show(&surface);
    let here = std::thread::current().id();
    let (g, (freed, wait)) = (gpu.clone(), channel());
    let wait: Receiver<std::thread::ThreadId> = elsewhere(&surface.gpu_registrar(), move |r| {
        r.on_free(move || {
            let _ = freed.send(std::thread::current().id());
        });
        publish(r, texture(&g, 1));
        assert!(r.is_visible());
        publish(r, texture(&g, 2));
        assert_eq!(wait.try_recv(), Ok(std::thread::current().id()));
        assert_eq!(tokens(r.take_free()), [1]);
        wait
    });
    // The interface reads 2 while the thread replaces it.
    let held = surface.texture_slot.hold();
    let free = elsewhere(&surface.gpu_registrar(), move |r| {
        publish(r, texture(&gpu, 3));
        tokens(r.take_free())
    });
    assert!(free.is_empty(), "read here");
    drop(held);
    assert_eq!(wait.try_recv(), Ok(here), "freed, and told, from here");
    let free = elsewhere(&surface.gpu_registrar(), |r| tokens(r.take_free()));
    assert_eq!(free, [2]);
}
