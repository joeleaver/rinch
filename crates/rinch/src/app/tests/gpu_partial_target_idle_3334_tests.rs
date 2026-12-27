//! #3334 on a real adapter: the target a partial frame renders into is not
//! kept for the renderer's lifetime. Its damage reaches from the surface
//! origin, so it is often as large as the UI texture: the `monitor` scene of
//! the memory probe made it in its first frames, which were partial, and kept
//! a second window-sized texture (4.4 MiB of VRAM) while every later frame was
//! full. It is now dropped after [`PARTIAL_TARGET_IDLE_FRAMES`] frames that
//! did not use it, and made again by the next partial frame.
//!
//! `cargo test -p rinch --features gpu --lib -- --ignored gpu_partial_target --test-threads=1`

use super::*;
use crate::shell::desktop::{PARTIAL_TARGET_IDLE_FRAMES, WgpuRenderer};
use rinch_dom::perf::FullRepaintReason;

/// A window whose damage reaches its far corner, so the partial target is
/// the whole window (as in the `monitor` scene).
const SIZE: (u32, u32) = (256, 128);

/// An app with a cell in the window's bottom-right corner that turns red
/// under the pointer, so moving the pointer in and out of it makes partial
/// frames.
fn app() -> RinchApp {
    let mut app = super::perf_expect::new_app(|scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute(
            "style",
            "position: fixed; inset: 0; background: rgb(0, 0, 255)",
        );
        let cell = scope.create_element("div");
        cell.set_attribute("class", "cell");
        root.append_child(&cell);
        root
    });
    app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.load_css(
            ".cell { position: absolute; right: 0; bottom: 0; width: 30px; height: 20px; \
             background: green } .cell:hover { background: red }",
        );
        d.recompute_all_styles_full();
    }
    app.resolve_and_repaint(SIZE.0 as f32, SIZE.1 as f32);
    app
}

struct Window {
    device: std::sync::Arc<wgpu::Device>,
    r: WgpuRenderer,
    app: RinchApp,
    hovered: bool,
}

impl Window {
    fn new() -> Self {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("a GPU adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("a device");
        let device = std::sync::Arc::new(device);
        let mut r = WgpuRenderer::offscreen(
            device.clone(),
            std::sync::Arc::new(queue),
            SIZE.0,
            SIZE.1,
            wgpu::TextureFormat::Bgra8Unorm,
        );
        r.presenter.stand_in = Some(Vec::new());
        let mut w = Self {
            device,
            r,
            app: app(),
            hovered: false,
        };
        let first = w
            .app
            .build_gpu_frame(1.0, SIZE, Some(FullRepaintReason::FirstFrame));
        Self::paint(&mut w.r, first);
        w
    }

    /// Paint `frame` (built from the window's app, so the renderer is
    /// passed alone).
    fn paint(r: &mut WgpuRenderer, frame: GpuFrame<'_>) {
        r.paint_frame(frame, false).unwrap();
        // The stand-in keeps every texture presented; a swapchain does not.
        r.presenter.stand_in.as_mut().unwrap().clear();
    }

    /// A partial frame: the cell changes colour.
    fn partial_frame(&mut self) {
        self.hovered = !self.hovered;
        let (x, y) = if self.hovered {
            (SIZE.0 as f32 - 10.0, SIZE.1 as f32 - 10.0)
        } else {
            (10.0, 10.0)
        };
        self.app
            .handle_event(PlatformEvent::MouseMove { x, y }, SIZE, 1.0);
        self.app.handle_event(PlatformEvent::AboutToWait, SIZE, 1.0);
        self.app.resolve_and_repaint(SIZE.0 as f32, SIZE.1 as f32);
        let frame = self.app.build_gpu_frame(1.0, SIZE, None);
        assert!(
            matches!(frame, GpuFrame::Partial { .. }),
            "the cell's change makes a partial frame"
        );
        Self::paint(&mut self.r, frame);
    }

    fn full_frame(&mut self) {
        let frame = self
            .app
            .build_gpu_frame(1.0, SIZE, Some(FullRepaintReason::Invalidated));
        assert!(matches!(frame, GpuFrame::Full(_)), "a full frame");
        Self::paint(&mut self.r, frame);
    }

    fn unchanged_frame(&mut self) {
        let frame = self.app.build_gpu_frame(1.0, SIZE, None);
        assert!(matches!(frame, GpuFrame::Unchanged), "nothing changed");
        Self::paint(&mut self.r, frame);
    }

    /// The size of the partial target, if there is one.
    fn target(&self) -> Option<(u32, u32)> {
        self.r
            .partial_target
            .as_ref()
            .map(|t| (t.width(), t.height()))
    }

    /// The bytes wgpu's allocator holds for render textures (the UI texture
    /// and the partial target share the label), as the memory probe's
    /// `labels` report them.
    fn render_textures(&self) -> u64 {
        self.device
            .generate_allocator_report()
            .expect("an allocator report")
            .allocations
            .iter()
            .filter(|a| a.name == "rinch-dom render texture")
            .map(|a| a.size)
            .sum()
    }
}

#[test]
#[ignore]
fn gpu_partial_target_is_dropped_once_frames_stop_using_it_3334() {
    let mut w = Window::new();
    assert_eq!(w.target(), None, "no partial frame yet");
    w.partial_frame();
    assert_eq!(
        w.target(),
        Some(SIZE),
        "damage at the far corner makes a window-sized target"
    );
    let with_target = w.render_textures();

    // Full frames and unchanged ones both leave the target unused; one short
    // of the limit, it stays.
    let half = PARTIAL_TARGET_IDLE_FRAMES / 2;
    for _ in 0..half {
        w.full_frame();
    }
    for _ in half..PARTIAL_TARGET_IDLE_FRAMES - 1 {
        w.unchanged_frame();
    }
    assert_eq!(w.target(), Some(SIZE), "kept until the limit");
    // A partial frame within the limit starts the count again.
    w.partial_frame();
    for _ in 0..PARTIAL_TARGET_IDLE_FRAMES - 1 {
        w.unchanged_frame();
    }
    assert_eq!(w.target(), Some(SIZE), "a partial frame restarts the count");

    w.full_frame();
    assert_eq!(w.target(), None, "dropped at the limit");
    let without = w.render_textures();
    let texture = u64::from(SIZE.0 * SIZE.1 * 4);
    eprintln!("#3334 render textures: {with_target} B with the target, {without} B without");
    assert!(
        with_target >= 2 * texture && with_target - without >= texture,
        "dropping the target frees its {texture} B: {with_target} -> {without}"
    );

    // The next partial frame makes it again.
    w.partial_frame();
    assert_eq!(w.target(), Some(SIZE), "made again when needed");
}
