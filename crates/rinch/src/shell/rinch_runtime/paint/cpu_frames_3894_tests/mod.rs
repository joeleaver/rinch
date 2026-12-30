//! #3894 on a real adapter (CI's `test-gpu (lavapipe)`): the CPU frames of a
//! `GameViewport`, a video and a `RenderSurface` in a window with a presenter
//! thread. That thread shows them as in line, half-transparent texels too,
//! and the next ones with no paint.

mod as_in_line;
mod changes;
mod viewports;

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use super::*;
use crate::render_surface::compositor_routing_tests::{clear_to, presenting_lock, test_gpu};
use crate::render_surface::read_probe::{self, Point};
use crate::render_surface::{
    REDRAW_CALLBACK_TEST_LOCK, RenderSurface, RenderSurfaceHandle, SurfaceTexture, SurfaceWriter,
    TEST_WINDOW, clear_redraw_callback, create_render_surface, create_render_surface_with_name,
    create_video_surface, forget_gpu_device, forget_window_surfaces, set_presenter,
    set_redraw_callback, unregister_render_surface,
};
use crate::shell::desktop::gpu_generation;
use crate::shell::gpu_device::GPU;
use rinch_core::Component;

const SIZE: (u32, u32) = (300, 100);
/// Longer than any picture takes.
const LONG: Duration = Duration::from_secs(20);
const GAME: &str = "cpu-game-picture-3894";
const VIDEO: &str = "cpu-video-picture-3894";
/// The left edge of each surface's 80×80 box, 10 from the top.
const BOXES: [u32; 3] = [10, 110, 210];

thread_local! {
    static INLINE: RefCell<Option<RenderSurfaceHandle>> = const { RefCell::new(None) };
    /// The game is in a group that no base layer can be split out of.
    static GROUPED: Cell<bool> = const { Cell::new(false) };
}

/// A game, a video and a `RenderSurface` side by side over a colour, with
/// rounded corners; a translucent box over all three.
fn component(scope: &mut RenderScope) -> NodeHandle {
    let root = scope.create_element("div");
    root.set_attribute("style", "position: fixed; inset: 0; background: #204060");
    let place = |x: u32| {
        format!(
            "position: absolute; left: {x}px; top: 10px; width: 80px; height: 80px; \
             border-radius: 12px; overflow: hidden"
        )
    };
    let group = scope.create_element("div");
    if GROUPED.with(|g| g.get()) {
        group.set_attribute("style", "transform: rotate(1deg)");
    }
    for (name, x) in [(GAME, BOXES[0]), (VIDEO, BOXES[1])] {
        let viewport = scope.create_element("div");
        viewport.set_attribute("data-viewport", name);
        viewport.set_attribute("style", &place(x));
        if name == GAME {
            group.append_child(&viewport);
        } else {
            root.append_child(&viewport);
        }
    }
    root.append_child(&group);
    let right = scope.create_element("div");
    right.set_attribute("style", &place(BOXES[2]));
    let surface = RenderSurface {
        surface: INLINE.with(|s| s.borrow().clone()),
        ..Default::default()
    };
    right.append_child(&surface.render(scope, &[]));
    root.append_child(&right);
    let over = scope.create_element("div");
    over.set_attribute(
        "style",
        "position: absolute; left: 40px; top: 40px; width: 220px; height: 20px; \
         background: rgba(255, 255, 0, 0.5)",
    );
    root.append_child(&over);
    root
}

/// A frame no two texels of which are placed or coloured alike, some of them
/// half there, some hardly and some not at all. `seed` tells frames apart.
fn frame(size: (u32, u32), seed: u8) -> Vec<u8> {
    let (w, h) = size;
    (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let alpha = [255, 128, 40, 0][((x * 4 / w + y * 3 / h) % 4) as usize];
            [(x * 255 / w) as u8, (y * 255 / h) as u8, seed, alpha]
        })
        .collect()
}

fn submit(writer: &SurfaceWriter, size: (u32, u32), seed: u8) {
    writer.submit_frame(&frame(size, seed), size.0, size.1);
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

/// Where and by how much the pictures differ the most.
fn furthest(a: &Picture, b: &Picture) -> (u8, usize) {
    let apart = |(a, b): (&[u8; 4], &[u8; 4])| (0..4).map(|i| a[i].abs_diff(b[i])).max().unwrap();
    (0..a.len())
        .map(|at| (apart((&a[at], &b[at])), at))
        .max_by_key(|(by, _)| *by)
        .unwrap()
}

/// The first of the next pictures that is `want`, within rounding.
fn until(shown: &Receiver<wgpu::Texture>, want: &Picture, what: &str) {
    let mut last = None;
    loop {
        let Ok(texture) = shown.recv_timeout(LONG) else {
            let (by, at) = last.expect("a picture");
            let (x, y) = (at as u32 % SIZE.0, at as u32 / SIZE.0);
            panic!("{what}: the last picture is {by} off at {x}, {y}");
        };
        let apart = furthest(&read(&texture), want);
        if apart.0 <= 2 {
            return;
        }
        last = Some(apart);
    }
}

/// The main window, on the test's thread, which is the interface's.
struct Window {
    rt: RinchRuntime,
    surfaces: [RenderSurfaceHandle; 3],
    /// The paints asked for.
    asked: Arc<AtomicUsize>,
    _redraw: std::sync::MutexGuard<'static, ()>,
}

impl Window {
    fn new(grouped: bool) -> Self {
        let redraw = REDRAW_CALLBACK_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        crate::shell::renderer::set_gpu_presenting(true);
        GROUPED.with(|g| g.set(grouped));
        let surfaces = [
            create_render_surface_with_name(GAME),
            create_video_surface(VIDEO),
            create_render_surface(),
        ];
        INLINE.with(|s| *s.borrow_mut() = Some(surfaces[2].clone()));
        let mut rt = RinchRuntime::new("t", SIZE.0, SIZE.1, component, &[]);
        rt.main.facts_key = TEST_WINDOW;
        let (w, h) = (SIZE.0 as f32, SIZE.1 as f32);
        rt.main.app.mount_component(w, h);
        rt.main.app.resolve_and_repaint(w, h);
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        set_redraw_callback(
            TEST_WINDOW,
            Arc::new(move || {
                count.fetch_add(1, Ordering::SeqCst);
            }),
        );
        let mut window = Self {
            rt,
            surfaces,
            asked,
            _redraw: redraw,
        };
        window.new_renderer();
        window
    }

    /// A renderer that presents in line, on the test's device.
    fn new_renderer(&mut self) {
        let gpu = test_gpu();
        let mut r = WgpuRenderer::offscreen(
            gpu.device.clone(),
            gpu.queue.clone(),
            SIZE.0,
            SIZE.1,
            wgpu::TextureFormat::Rgba8Unorm,
        );
        r.presenter.stand_in = Some(Vec::new());
        self.rt.main.renderer = Some(r);
    }

    fn renderer(&mut self) -> &mut WgpuRenderer {
        self.rt.main.renderer.as_mut().unwrap()
    }

    fn paint(&mut self) {
        self.asked.store(0, Ordering::SeqCst);
        self.rt.main.paint_gpu_at(1.0, SIZE).unwrap();
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }

    /// Submit a frame of every surface, `seed` for the first.
    fn submit_all(&self, size: (u32, u32), seed: u8) {
        for (surface, more) in self.surfaces.iter().zip([0, 60, 120]) {
            submit(&surface.writer(), size, seed + more);
        }
    }

    /// The picture in line of what the surfaces have now.
    fn in_line(&mut self) -> Picture {
        self.rt.main.app.request_repaint();
        self.paint();
        read(
            self.renderer()
                .presenter
                .stand_in
                .as_ref()
                .unwrap()
                .last()
                .unwrap(),
        )
    }

    /// Present from a thread from now on, to what is answered.
    fn start_thread(&mut self) -> Receiver<wgpu::Texture> {
        let (to, shown) = sync_channel(0);
        let r = self.renderer();
        r.presenter.stand_in = Some(Vec::new());
        r.presenter.shown_to = Some(to);
        r.start_presenter(None, None, Box::new(|| {}));
        let mailbox = r.thread.as_ref().unwrap().mailbox().clone();
        set_presenter(TEST_WINDOW, Some(mailbox));
        self.rt.main.app.request_repaint();
        shown
    }

    /// The thread ends, as when the window is hidden.
    fn stop_thread(&mut self, shown: Receiver<wgpu::Texture>) {
        drop(shown);
        let old = self.rt.main.stop_presenting().expect("a presenter");
        assert!(old.wait_ended(LONG));
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        read_probe::set(None);
        self.rt.main.stop_presenting();
        clear_redraw_callback(TEST_WINDOW);
        forget_window_surfaces(TEST_WINDOW);
        INLINE.with(|s| s.borrow_mut().take());
        for surface in &self.surfaces {
            unregister_render_surface(surface.id());
        }
        crate::shell::renderer::set_gpu_presenting(false);
    }
}

/// Publish a texture with [`frame`]'s pixels.
fn publish(surface: &RenderSurfaceHandle, size: (u32, u32), seed: u8) {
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
    gpu.queue.write_texture(
        texture.as_image_copy(),
        &frame(size, seed),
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
    assert!(surface.gpu_registrar().publish(frame).is_ok());
}
