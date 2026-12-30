//! #3894 on a real adapter (CI's `test-gpu (lavapipe)`): a texture published
//! to a `GameViewport` is free once the composite that reads it is submitted.

use std::sync::{Arc, Mutex};

use super::*;
use crate::render_surface::compositor_routing_tests::{presenting_lock, test_gpu};
use crate::render_surface::free_answers_3894_tests::texture;
use crate::render_surface::read_probe::{self, Point};
use crate::render_surface::{
    REDRAW_CALLBACK_TEST_LOCK, SurfaceTexture, TEST_WINDOW, clear_redraw_callback,
    create_render_surface_with_name, forget_window_surfaces, set_redraw_callback,
    unregister_render_surface,
};
use crate::shell::desktop::GpuHandle;

/// A window all of whose content is the viewport.
fn window(size: (u32, u32)) -> RinchRuntime {
    fn component(scope: &mut RenderScope) -> NodeHandle {
        let root = scope.create_element("div");
        root.set_attribute("data-viewport", "free-answers-3894");
        root.set_attribute("style", "position: fixed; inset: 0");
        root
    }
    let mut rt = RinchRuntime::new("t", size.0, size.1, component, &[]);
    rt.main.facts_key = TEST_WINDOW;
    rt.main.app.mount_component(size.0 as f32, size.1 as f32);
    rt.main
        .app
        .resolve_and_repaint(size.0 as f32, size.1 as f32);
    rt
}

/// A new window's renderer, presenting to a stand-in swapchain paced by
/// frame callbacks.
fn show(rt: &mut RinchRuntime, gpu: &GpuHandle, size: (u32, u32)) {
    let mut r = WgpuRenderer::offscreen(
        gpu.device.clone(),
        gpu.queue.clone(),
        size.0,
        size.1,
        wgpu::TextureFormat::Rgba8Unorm,
    );
    r.presenter.stand_in = Some(Vec::new());
    r.presenter.pacing.gate.by_callbacks = true;
    rt.main.renderer = Some(r);
}

fn renderer(rt: &mut RinchRuntime) -> &mut WgpuRenderer {
    rt.main.renderer.as_mut().expect("shown")
}

const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

fn fill(gpu: &GpuHandle, t: &SurfaceTexture, color: [u8; 4]) {
    gpu.queue.write_texture(
        t.texture.as_image_copy(),
        &color.repeat(16),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(16),
            rows_per_image: None,
        },
        t.texture.size(),
    );
    gpu.queue.submit([]);
}

/// The middle pixel of the newest frame presented to the stand-in swapchain.
fn presented(gpu: &GpuHandle, r: &WgpuRenderer) -> [u8; 4] {
    let frame = r
        .presenter
        .stand_in
        .as_ref()
        .unwrap()
        .last()
        .expect("a frame");
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 256,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            origin: wgpu::Origin3d { x: 50, y: 40, z: 0 },
            ..frame.as_image_copy()
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256),
                rows_per_image: None,
            },
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    let data = buffer.slice(..).get_mapped_range().expect("mapped");
    [data[0], data[1], data[2], data[3]]
}

/// A window's paints read the newest texture until their submission is made,
/// past a present held for its frame callback. The producer draws over each
/// texture the moment it is free; no frame shows that.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_published_texture_is_free_after_the_submit_that_reads_it_3894() {
    const SIZE: (u32, u32) = (100, 80);
    let _p = presenting_lock();
    let _redraw = REDRAW_CALLBACK_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    crate::shell::renderer::set_gpu_presenting(true);
    let gpu = test_gpu();
    let surface = create_render_surface_with_name("free-answers-3894");
    let mut rt = window(SIZE);
    show(&mut rt, gpu, SIZE);
    set_redraw_callback(TEST_WINDOW, Arc::new(|| {}));

    let registrar = surface.gpu_registrar();
    let freed: Arc<Mutex<Vec<u64>>> = Arc::default();
    let (f, r) = (freed.clone(), registrar.clone());
    registrar.on_free(move || {
        for t in r.take_free() {
            fill(test_gpu(), &t, RED);
            f.lock().unwrap().push(t.token);
        }
    });
    let give = |token, color| {
        let t = texture(gpu, token);
        fill(gpu, &t, color);
        assert!(registrar.publish(t).is_ok());
    };
    let log = freed.clone();
    let freed = || freed.lock().unwrap().clone();

    give(1, GREEN);
    rt.main.paint_gpu_at(1.0, SIZE).unwrap();
    assert_eq!(presented(gpu, renderer(&mut rt)), GREEN);
    // The present's callback is outstanding: the next frame is held, and
    // reads 1 whenever it goes out.
    rt.main.paint_gpu_at(1.0, SIZE).unwrap();
    assert_eq!(
        renderer(&mut rt).presenter.stand_in.as_ref().unwrap().len(),
        1,
        "held"
    );
    give(2, BLUE);
    assert!(freed().is_empty(), "the held frame reads 1");
    // It is let go of for the newer one by the paint that goes out.
    renderer(&mut rt).presenter.pacing.gate.callback_arrived();
    rt.main.paint_gpu_at(1.0, SIZE).unwrap();
    assert_eq!(freed(), [1]);
    assert_eq!(presented(gpu, renderer(&mut rt)), BLUE);
    // 2 is submitted: replaced now, it is free at once.
    give(3, GREEN);
    assert_eq!(freed(), [1, 2]);

    // Replaced between the paint's hold and its submit: free after the submit, and what the frame shows is 3.
    renderer(&mut rt).presenter.pacing.gate.callback_arrived();
    let (r, f, during) = (registrar.clone(), log, texture(gpu, 4));
    fill(gpu, &during, BLUE);
    let seen: Arc<Mutex<Option<Vec<u64>>>> = Arc::default();
    let (s, during) = (seen.clone(), Mutex::new(Some(during)));
    read_probe::set(Some(Box::new(move |point| {
        if point == Point::Held
            && let Some(t) = during.lock().unwrap().take()
        {
            assert!(r.publish(t).is_ok());
            *s.lock().unwrap() = Some(f.lock().unwrap().clone());
        }
    })));
    rt.main.paint_gpu_at(1.0, SIZE).unwrap();
    read_probe::set(None);
    assert_eq!(seen.lock().unwrap().take(), Some(vec![1, 2]), "not 3 yet");
    assert_eq!(freed(), [1, 2, 3], "free once submitted");
    assert_eq!(
        presented(gpu, renderer(&mut rt)),
        GREEN,
        "3, not drawn over"
    );

    // Hidden: the parked renderer lets go, and the newest stays the slot's,
    // drawn again by the next window's first paint.
    rt.main.paint_gpu_at(1.0, SIZE).unwrap();
    assert_eq!(renderer(&mut rt).texture_holds.len(), 1, "a held frame");
    clear_redraw_callback(TEST_WINDOW);
    renderer(&mut rt).detach_surface();
    assert!(renderer(&mut rt).texture_holds.is_empty());
    set_redraw_callback(TEST_WINDOW, Arc::new(|| {}));
    show(&mut rt, gpu, SIZE);
    rt.main.paint_gpu_at(1.0, SIZE).unwrap();
    assert_eq!(presented(gpu, renderer(&mut rt)), BLUE, "4 again");
    assert_eq!(freed(), [1, 2, 3]);

    // No surface: no composite will read what a paint holds.
    renderer(&mut rt).presenter.stand_in = None;
    rt.main.paint_gpu_at(1.0, SIZE).unwrap();
    assert!(renderer(&mut rt).texture_holds.is_empty(), "no surface");

    forget_window_surfaces(TEST_WINDOW);
    unregister_render_surface(surface.id());
    crate::shell::renderer::set_gpu_presenting(false);
}
