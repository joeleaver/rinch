//! #3894 on a real adapter (CI's `test-gpu (lavapipe)`): a window shows the
//! same picture with a presenter thread as in line, and that thread shows a
//! surface's next texture with no help of the interface, whatever its size.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use super::*;
use crate::render_surface::compositor_routing_tests::{presenting_lock, test_gpu};
use crate::render_surface::{
    GpuTextureRegistrar, REDRAW_CALLBACK_TEST_LOCK, RenderSurface, RenderSurfaceHandle,
    SurfaceTexture, TEST_WINDOW, clear_redraw_callback, create_render_surface,
    create_render_surface_with_name, forget_window_surfaces, set_presenter, set_redraw_callback,
    unregister_render_surface,
};
use crate::shell::desktop::gpu_generation;
use rinch_core::Component;

const SIZE: (u32, u32) = (200, 100);
const LONG: Duration = Duration::from_secs(60);
const NAME: &str = "picture-3894";

thread_local! {
    static INLINE: RefCell<Option<RenderSurfaceHandle>> = const { RefCell::new(None) };
}

/// A viewport on the left and a `RenderSurface` on the right, with rounded
/// corners and over a colour; a translucent box over both.
fn component(scope: &mut RenderScope) -> NodeHandle {
    let root = scope.create_element("div");
    root.set_attribute("style", "position: fixed; inset: 0; background: #204060");
    let viewport = scope.create_element("div");
    viewport.set_attribute("data-viewport", NAME);
    viewport.set_attribute(
        "style",
        "position: absolute; left: 10px; top: 10px; width: 80px; height: 80px; \
         border-radius: 12px",
    );
    root.append_child(&viewport);
    let right = scope.create_element("div");
    right.set_attribute(
        "style",
        "position: absolute; left: 110px; top: 10px; width: 80px; height: 80px",
    );
    let surface = RenderSurface {
        surface: INLINE.with(|s| s.borrow().clone()),
        ..Default::default()
    };
    right.append_child(&surface.render(scope, &[]));
    root.append_child(&right);
    let over = scope.create_element("div");
    over.set_attribute(
        "style",
        "position: absolute; left: 40px; top: 40px; width: 120px; height: 20px; \
         background: rgba(255, 255, 0, 0.5)",
    );
    root.append_child(&over);
    root
}

/// Publish a texture of `size`: `color` with a lighter diagonal.
fn publish(registrar: &GpuTextureRegistrar, size: (u32, u32), color: [u8; 4]) {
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
    let [r, g, b, a] = color;
    let pixels: Vec<u8> = (0..size.1)
        .flat_map(|y| (0..size.0).map(move |x| (x, y)))
        .flat_map(|(x, y)| if x == y { [255, g, b, a] } else { [r, g, b, a] })
        .collect();
    gpu.queue.write_texture(
        texture.as_image_copy(),
        &pixels,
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
    assert!(registrar.publish(frame).is_ok());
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

fn at(picture: &Picture, x: u32, y: u32) -> [u8; 4] {
    picture[(y * SIZE.0 + x) as usize]
}

fn near(a: [u8; 4], b: [u8; 4], by: u8) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= by)
}

/// The first of the next pictures that `done` accepts.
fn next(shown: &Receiver<wgpu::Texture>, done: impl Fn(&Picture) -> bool) -> Picture {
    loop {
        let picture = read(&shown.recv_timeout(LONG).expect("a picture"));
        if done(&picture) {
            return picture;
        }
    }
}

#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_presenter_thread_shows_what_in_line_shows_3894() {
    let _p = presenting_lock();
    let _redraw = REDRAW_CALLBACK_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    crate::shell::renderer::set_gpu_presenting(true);
    let gpu = test_gpu();
    let (viewport, inline) = (
        create_render_surface_with_name(NAME),
        create_render_surface(),
    );
    INLINE.with(|s| *s.borrow_mut() = Some(inline.clone()));
    let mut rt = RinchRuntime::new("t", SIZE.0, SIZE.1, component, &[]);
    rt.main.facts_key = TEST_WINDOW;
    let (w, h) = (SIZE.0 as f32, SIZE.1 as f32);
    rt.main.app.mount_component(w, h);
    rt.main.app.resolve_and_repaint(w, h);
    set_redraw_callback(TEST_WINDOW, Arc::new(|| {}));
    let (left, right) = (viewport.gpu_registrar(), inline.gpu_registrar());
    const RED: [u8; 4] = [200, 0, 0, 255];
    /// Half there: its colour is not multiplied by its alpha.
    const GLASS: [u8; 4] = [0, 200, 40, 128];
    publish(&left, (80, 80), RED);
    publish(&right, (80, 80), GLASS);

    let mut r = WgpuRenderer::offscreen(
        gpu.device.clone(),
        gpu.queue.clone(),
        SIZE.0,
        SIZE.1,
        wgpu::TextureFormat::Rgba8Unorm,
    );
    r.presenter.stand_in = Some(Vec::new());
    rt.main.renderer = Some(r);
    rt.main.paint_gpu_at(1.0, SIZE).unwrap();
    let r = rt.main.renderer.as_mut().unwrap();
    let in_line = read(r.presenter.stand_in.as_ref().unwrap().last().unwrap());
    assert!(near(at(&in_line, 20, 80), RED, 0), "the viewport");
    let glass = [16, 132, 68, 255];
    assert!(near(at(&in_line, 120, 80), glass, 2), "half over #204060");

    let (to, shown) = sync_channel(0);
    r.presenter.shown_to = Some(to);
    r.start_presenter(None, None, Box::new(|| {}));
    let mailbox = r.thread.as_ref().unwrap().mailbox().clone();
    set_presenter(TEST_WINDOW, Some(mailbox));
    rt.main.app.request_repaint();
    rt.main.paint_gpu_at(1.0, SIZE).unwrap();
    let threaded = next(&shown, |_| true);
    for y in 0..SIZE.1 {
        for x in 0..SIZE.0 {
            let (a, b) = (at(&in_line, x, y), at(&threaded, x, y));
            assert!(near(a, b, 1), "at {x}, {y}: {a:?} in line, {b:?}");
        }
    }

    // No paint from here on.
    const BLUE: [u8; 4] = [0, 0, 220, 255];
    publish(&right, (80, 80), BLUE);
    let picture = next(&shown, |p| near(at(p, 120, 80), BLUE, 0));
    assert_eq!(right.take_free().len(), 1, "the paint keeps none");
    assert!(near(at(&picture, 20, 80), RED, 0), "the other stays");
    // One of another size fills the same place, under the same box and in
    // the same corners.
    publish(&left, (40, 20), BLUE);
    let picture = next(&shown, |p| near(at(p, 80, 50), at(p, 140, 50), 2));
    assert!(!near(at(&picture, 80, 50), at(&in_line, 80, 50), 2));
    assert_eq!(left.take_free().len(), 1, "the paint keeps none");
    for (x, y) in [(12, 50), (87, 30), (50, 12), (50, 87)] {
        let got = at(&picture, x, y);
        assert_eq!((got[1], got[2]), (0, 220), "at {x}, {y}: {got:?}");
    }
    assert_eq!(at(&picture, 10, 10), at(&in_line, 10, 10), "its corner");

    const GREEN: [u8; 4] = [0, 210, 0, 255];
    publish(&right, (20, 40), GREEN);
    let picture = next(&shown, |p| near(at(p, 120, 80), GREEN, 0));
    for (x, y) in [(112, 70), (187, 30), (150, 12), (150, 87)] {
        let got = at(&picture, x, y);
        assert_eq!((got[1], got[2]), (210, 0), "at {x}, {y}: {got:?}");
    }
    // The compositor repeats a texture's edge beyond it, so look inside: the
    // diagonal's pixel 10, 10 is stretched to 4 by 2.
    assert!(at(&picture, 152, 31)[0] > 128, "its diagonal");
    assert_eq!(at(&picture, 120, 20)[0], 0, "not where it was unstretched");

    // The old frame, shown in a window that has been made larger, stays where
    // it was; the rest is the window's colour.
    let r = rt.main.renderer.as_ref().unwrap();
    r.thread.as_ref().unwrap().mailbox().set_size(260, 100);
    let wide = loop {
        let texture = shown.recv_timeout(LONG).expect("a picture");
        if texture.width() == 260 {
            break texture;
        }
    };
    let wide = crate::shell::screenshot::capture_live_texture_rgba(
        &crate::device_life::DeviceLife::default(),
        &gpu.device,
        &gpu.queue,
        &wide,
        260,
        100,
        wgpu::TextureFormat::Rgba8Unorm,
    )
    .unwrap();
    let pixel = |x: usize, y: usize| &wide[(y * 260 + x) * 4..][..4];
    assert_eq!(pixel(80, 50), at(&picture, 80, 50));
    assert_eq!(pixel(5, 5), at(&picture, 5, 5));
    assert_eq!(pixel(230, 50), [255; 4]);

    // A new presenter shows what was published to the last one: nobody
    // publishes it again.
    drop(shown);
    let old = rt.main.stop_presenting().expect("a presenter");
    assert!(old.wait_ended(LONG));
    let (to, shown) = sync_channel(0);
    let r = rt.main.renderer.as_mut().unwrap();
    r.presenter.stand_in = Some(Vec::new());
    r.presenter.shown_to = Some(to);
    r.start_presenter(None, None, Box::new(|| {}));
    rt.main.app.request_repaint();
    rt.main.paint_gpu_at(1.0, SIZE).unwrap();
    let again = next(&shown, |_| true);
    assert_eq!(at(&again, 80, 50), at(&picture, 80, 50));
    // This paint fitted the texture into the box, which it does not fill.
    assert_eq!(at(&again, 150, 80), GREEN);

    // With the device replaced both textures are the producers' again: the
    // frame that was painted with them shows none.
    crate::shell::gpu_device::GPU.retire();
    let r = rt.main.renderer.as_ref().unwrap();
    r.thread.as_ref().unwrap().mailbox().set_size(SIZE.0, 99);
    let texture = shown.recv_timeout(LONG).expect("a picture");
    assert_eq!(texture.height(), 99);
    let without = crate::shell::screenshot::capture_live_texture_rgba(
        &crate::device_life::DeviceLife::default(),
        &gpu.device,
        &gpu.queue,
        &texture,
        SIZE.0,
        99,
        wgpu::TextureFormat::Rgba8Unorm,
    )
    .unwrap();
    for (x, y, published) in [(20, 80, BLUE), (150, 80, GREEN)] {
        let got = &without[(y * SIZE.0 as usize + x) * 4..][..4];
        assert_ne!(got, published, "at {x}, {y}");
    }

    drop(shown);
    rt.main.stop_presenting();
    clear_redraw_callback(TEST_WINDOW);
    forget_window_surfaces(TEST_WINDOW);
    INLINE.with(|s| s.borrow_mut().take());
    for surface in [viewport, inline] {
        unregister_render_surface(surface.id());
    }
    crate::shell::renderer::set_gpu_presenting(false);
}
