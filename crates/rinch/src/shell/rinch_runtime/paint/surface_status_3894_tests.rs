//! How a surface says its frames reach the screen (`RenderSurfaceHandle::
//! status`, #3894): a window painted on a device that draws nothing, with and
//! without a presenter thread, whose target is not looked at.

use std::cell::RefCell;
use std::sync::Arc;

use super::*;
use crate::render_surface::InSceneReason::{self, *};
use crate::render_surface::SurfaceStatus::{self, *};
use crate::render_surface::compositor_routing_tests::presenting_lock;
use crate::render_surface::free_answers_3894_tests::noop_gpu;
use crate::render_surface::{
    REDRAW_CALLBACK_TEST_LOCK, RenderSurface, RenderSurfaceHandle, SurfaceTexture, TEST_WINDOW,
    clear_redraw_callback, create_render_surface, create_render_surface_with_name,
    create_video_surface, forget_window_surfaces, set_presenter, set_redraw_callback,
    unregister_render_surface,
};
use crate::shell::desktop::{GpuHandle, gpu_generation};
use crate::shell::split_frame::CAP_OVERRIDE;
use rinch_core::Component;

const SIZE: (u32, u32) = (300, 100);
/// A style with this in it has its surface set the pace.
const PACE: &str = "/* pace */";
/// The name of a `GameViewport`: a style with this in it makes one.
const GAME: &str = "status-game-3894";
/// That of a video, likewise.
const VIDEO: &str = "status-video-3894";

thread_local! {
    /// The style of each surface's box, and the surface; a box with none is
    /// just a box.
    static BOXES: RefCell<Vec<(String, Option<RenderSurfaceHandle>)>> =
        const { RefCell::new(Vec::new()) };
    static NODES: RefCell<Vec<NodeHandle>> = const { RefCell::new(Vec::new()) };
}

fn component(scope: &mut RenderScope) -> NodeHandle {
    let root = scope.create_element("div");
    root.set_attribute("style", "position: fixed; inset: 0; background: #204060");
    for (style, surface) in BOXES.with(|b| b.borrow().clone()) {
        let node = scope.create_element("div");
        node.set_attribute("style", &style);
        if let Some(game) = surface
            .as_ref()
            .filter(|s| [GAME, VIDEO].contains(&s.viewport_name()))
        {
            node.set_attribute("data-viewport", game.viewport_name());
        } else if surface.is_some() {
            let surface = RenderSurface {
                surface,
                pace: style.contains(PACE),
            };
            node.append_child(&surface.render(scope, &[]));
        }
        root.append_child(&node);
        NODES.with(|n| n.borrow_mut().push(node));
    }
    root
}

/// A 60×60 box at `x`, with more style.
fn at(x: u32, more: &str) -> String {
    format!("position: absolute; left: {x}px; top: 10px; width: 60px; height: 60px; {more}")
}

/// The main window on the test's thread.
struct Window {
    rt: RinchRuntime,
    surfaces: Vec<RenderSurfaceHandle>,
    gpu: GpuHandle,
    _redraw: std::sync::MutexGuard<'static, ()>,
}

impl Window {
    /// A window with a surface in a box of each style, and, over them, a box
    /// with no surface of each of `over`. Each surface has a CPU frame.
    fn new(styles: &[String], over: &[String]) -> Self {
        let window = Self::without_frames(styles, over);
        window.surfaces.iter().for_each(submit);
        window
    }

    fn without_frames(styles: &[String], over: &[String]) -> Self {
        let redraw = REDRAW_CALLBACK_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        crate::shell::renderer::set_gpu_presenting(true);
        let surfaces: Vec<_> = styles
            .iter()
            .map(|style| {
                if style.contains(GAME) {
                    create_render_surface_with_name(GAME)
                } else if style.contains(VIDEO) {
                    create_video_surface(VIDEO)
                } else {
                    create_render_surface()
                }
            })
            .collect();
        let with = styles
            .iter()
            .cloned()
            .zip(surfaces.iter().cloned().map(Some));
        let without = over.iter().map(|style| (style.clone(), None));
        BOXES.with(|b| *b.borrow_mut() = with.chain(without).collect());
        for surface in &surfaces {
            // One with a name counts as mounted.
            assert_eq!(surface.status(), Hidden, "not mounted");
        }
        let mut rt = RinchRuntime::new("t", SIZE.0, SIZE.1, component, &[]);
        rt.main.facts_key = TEST_WINDOW;
        rt.main.app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
        for surface in &surfaces {
            assert_eq!(surface.status(), Hidden, "not painted yet");
        }
        set_redraw_callback(TEST_WINDOW, Arc::new(|| {}));
        let gpu = noop_gpu();
        let mut window = Self {
            rt,
            surfaces,
            gpu,
            _redraw: redraw,
        };
        window.new_renderer();
        window
    }

    fn new_renderer(&mut self) {
        let mut r = WgpuRenderer::offscreen(
            self.gpu.device.clone(),
            self.gpu.queue.clone(),
            SIZE.0,
            SIZE.1,
            wgpu::TextureFormat::Rgba8Unorm,
        );
        r.presenter.stand_in = Some(Vec::new());
        self.rt.main.renderer = Some(r);
    }

    fn start_thread(&mut self) {
        let r = self.rt.main.renderer.as_mut().unwrap();
        r.start_presenter(None, None, Box::new(|| {}));
        let mailbox = r.thread.as_ref().unwrap().mailbox().clone();
        set_presenter(TEST_WINDOW, Some(mailbox));
        self.rt.main.app.request_repaint();
    }

    fn paint(&mut self) {
        let (w, h) = (SIZE.0 as f32, SIZE.1 as f32);
        self.rt.main.app.resolve_and_repaint(w, h);
        self.rt.main.paint_gpu_at(1.0, SIZE).unwrap();
    }

    /// A box's new style, painted.
    fn restyle(&mut self, index: usize, style: &str) {
        NODES.with(|n| n.borrow()[index].set_attribute("style", style));
        self.paint();
    }

    fn status(&self) -> Vec<SurfaceStatus> {
        let each = self.surfaces.iter();
        each.map(|s| {
            let status = s.status();
            assert_eq!(s.writer().status(), status);
            assert_eq!(s.gpu_registrar().status(), status);
            status
        })
        .collect()
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        CAP_OVERRIDE.with(|c| c.set(None));
        self.rt.main.stop_presenting();
        clear_redraw_callback(TEST_WINDOW);
        forget_window_surfaces(TEST_WINDOW);
        BOXES.with(|b| b.borrow_mut().clear());
        NODES.with(|n| n.borrow_mut().clear());
        for surface in &self.surfaces {
            unregister_render_surface(surface.id());
        }
        crate::shell::renderer::set_gpu_presenting(false);
    }
}

fn submit(surface: &RenderSurfaceHandle) {
    surface.writer().submit_frame(&[200; 60 * 60 * 4], 60, 60);
}

fn publish(window: &Window, surface: usize, format: wgpu::TextureFormat) {
    let texture = window.gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 60,
            height: 60,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let published = window.surfaces[surface]
        .gpu_registrar()
        .publish(SurfaceTexture {
            view: texture.create_view(&Default::default()),
            texture,
            size: (60, 60),
            generation: gpu_generation(),
            token: 0,
        });
    assert!(published.is_ok());
}

/// A surface in a box that gives `why`, beside one shown by the thread; and
/// back, as the box is an ordinary one again.
fn refused(style: &str, why: InSceneReason) {
    let _p = presenting_lock();
    let mut window = Window::new(&[at(0, ""), at(100, style)], &[]);
    window.start_thread();
    window.paint();
    assert_eq!(window.status(), [Presented, InScene(why)]);
    // A paint of the other alone says nothing new of it.
    window.restyle(0, &at(2, ""));
    assert_eq!(window.status(), [Presented, InScene(why)]);
    window.restyle(1, &at(100, ""));
    assert_eq!(window.status(), [Presented, Presented]);
    window.restyle(1, &at(100, style));
    assert_eq!(window.status(), [Presented, InScene(why)]);
}

#[test]
fn a_surface_in_a_group_effect_says_so() {
    refused("opacity: 0.5", GroupEffect);
}

#[test]
fn a_rotated_surface_says_so() {
    refused("transform: rotate(10deg)", Transform);
}

#[test]
fn an_overlapping_surface_says_so() {
    let _p = presenting_lock();
    let mut window = Window::new(&[at(0, ""), at(30, "")], &[]);
    window.start_thread();
    window.paint();
    assert_eq!(window.status(), [Presented, InScene(Overlap)]);
    window.restyle(1, &at(100, ""));
    assert_eq!(window.status(), [Presented, Presented]);
}

#[test]
fn a_surface_over_the_memory_cap_says_so() {
    let _p = presenting_lock();
    let mut window = Window::new(&[at(0, "")], &[at(10, "background: red")]);
    CAP_OVERRIDE.with(|c| c.set(Some(1)));
    window.start_thread();
    window.paint();
    assert_eq!(window.status(), [InScene(MemoryCap)]);
}

#[test]
fn a_filter_over_a_surface_suspends_it() {
    let _p = presenting_lock();
    let filter = at(10, "background: red; filter: grayscale(1)");
    let mut window = Window::new(&[at(0, "")], &[filter]);
    window.start_thread();
    window.paint();
    assert_eq!(window.status(), [InScene(Suspended)]);
}

/// A viewport that cannot be split is a layer under the interface, which the
/// thread shows; nothing else is then split.
#[test]
fn a_viewport_in_a_group_suspends_the_others() {
    let _p = presenting_lock();
    let boxes = [
        at(0, ""),
        at(70, &format!("transform: rotate(1deg); /* {GAME} */")),
        at(140, &format!("/* {VIDEO} */")),
        at(210, ""),
        at(1000, ""),
    ];
    let mut window = Window::new(&boxes, &[]);
    publish(&window, 3, wgpu::TextureFormat::Rgba8Unorm);
    window.start_thread();
    let suspended = InScene(Suspended);
    let all = [suspended, Presented, suspended, suspended, Hidden];
    window.paint();
    assert_eq!(window.status(), all);
    // The next paints try no split.
    window.surfaces.iter().for_each(submit);
    window.paint();
    assert_eq!(window.status(), all);
    window.restyle(
        1,
        &at(72, &format!("transform: rotate(1deg); /* {GAME} */")),
    );
    assert_eq!(window.status(), all);
}

/// Whatever it gives, and split or a layer; and what is out of view does not
/// set the pace.
#[test]
fn a_viewport_out_of_view_is_hidden() {
    let _p = presenting_lock();
    for texture in [false, true] {
        for more in ["", "transform: rotate(1deg)"] {
            let what = format!("texture {texture}, {more:?}");
            let place = |x: u32| at(x, &format!("{more}; /* {GAME} */"));
            let mut window = Window::new(&[place(0)], &[]);
            if texture {
                publish(&window, 0, wgpu::TextureFormat::Rgba8Unorm);
            }
            window.surfaces[0].set_pace(true);
            window.start_thread();
            let pacer = |window: &Window| {
                let renderer = window.rt.main.renderer.as_ref().unwrap();
                renderer.thread.as_ref().unwrap().mailbox().pacer()
            };
            for _ in 0..2 {
                window.paint();
                assert_eq!(window.status(), [Presented], "{what}");
                assert_eq!(pacer(&window), Some(window.surfaces[0].id()), "{what}");
            }
            window.restyle(0, &place(1000));
            window.paint();
            assert_eq!(window.status(), [Hidden], "{what}");
            assert_eq!(pacer(&window), None, "{what}");
        }
    }
}

/// No texture can hold a viewport's frame, split or a layer.
#[test]
fn a_viewports_frame_that_is_too_large_says_so() {
    let _p = presenting_lock();
    for name in [GAME, VIDEO] {
        for more in ["", "transform: rotate(1deg)"] {
            let mut window = Window::new(&[at(0, &format!("{more}; /* {name} */"))], &[]);
            let side = window.gpu.device.limits().max_texture_dimension_2d + 1;
            let writer = window.surfaces[0].writer();
            writer.submit_frame(&vec![200; side as usize * 4], side, 1);
            window.start_thread();
            for _ in 0..2 {
                window.paint();
                let what = format!("{name}, {more:?}");
                assert_eq!(window.status(), [InScene(UnsuitableFrame)], "{what}");
            }
        }
    }
}

#[test]
fn a_surface_without_a_frame_says_so() {
    let _p = presenting_lock();
    let mut window = Window::without_frames(&[at(0, "")], &[]);
    window.start_thread();
    window.paint();
    assert_eq!(window.status(), [InScene(NoFrame)]);
    submit(&window.surfaces[0]);
    window.paint();
    assert_eq!(window.status(), [Presented]);
}

#[test]
fn a_surface_with_a_render_callback_says_so() {
    let _p = presenting_lock();
    let mut window = Window::new(&[at(0, "")], &[]);
    window.surfaces[0].set_render_callback(|writer, _, _| {
        writer.submit_frame(&[90; 60 * 60 * 4], 60, 60);
    });
    window.start_thread();
    window.paint();
    assert_eq!(window.status(), [InScene(RenderCallback)]);
}

#[test]
fn a_texture_that_cannot_be_drawn_as_it_is_says_so() {
    let _p = presenting_lock();
    let mut window = Window::new(&[at(0, "")], &[]);
    publish(&window, 0, wgpu::TextureFormat::Bgra8Unorm);
    window.start_thread();
    window.paint();
    assert_eq!(window.status(), [InScene(UnsuitableFrame)]);
    publish(&window, 0, wgpu::TextureFormat::Rgba8Unorm);
    window.paint();
    assert_eq!(window.status(), [Presented]);
}

#[test]
fn a_window_without_a_presenter_thread_says_so() {
    let _p = presenting_lock();
    let mut window = Window::new(&[at(0, "")], &[]);
    window.paint();
    assert_eq!(window.status(), [InScene(NoPresenterThread)]);
}

#[test]
fn a_surface_out_of_view_is_hidden() {
    let _p = presenting_lock();
    let mut window = Window::new(&[at(0, ""), at(100, "opacity: 0.5")], &[]);
    window.start_thread();
    window.paint();
    assert_eq!(window.status(), [Presented, InScene(GroupEffect)]);
    window.restyle(0, "display: none");
    window.restyle(1, &at(1000, "opacity: 0.5"));
    assert_eq!(window.status(), [Hidden, Hidden]);
}

/// `RenderSurface { pace: true }`; `false` leaves the handle's setting.
#[test]
fn a_component_that_paces_has_its_surface_do_so() {
    let _p = presenting_lock();
    let mut window = Window::new(&[at(0, PACE), at(100, "")], &[]);
    window.start_thread();
    window.paint();
    let pacer = |window: &Window| {
        let renderer = window.rt.main.renderer.as_ref().unwrap();
        renderer.thread.as_ref().unwrap().mailbox().pacer()
    };
    assert_eq!(pacer(&window), Some(window.surfaces[0].id()));
    window.surfaces[0].set_pace(false);
    assert_eq!(pacer(&window), None);
    window.surfaces[1].set_pace(true);
    window.restyle(1, &at(110, ""));
    assert_eq!(pacer(&window), Some(window.surfaces[1].id()));
}

/// Each change counts at once, with no paint: a stuck interface makes none.
#[test]
fn a_status_follows_the_window_without_a_paint() {
    let _p = presenting_lock();
    let mut window = Window::new(&[at(0, ""), at(100, "")], &[]);
    window.start_thread();
    window.paint();
    assert_eq!(window.status(), [Presented, Presented]);

    // Minimised or covered, as the event thread says it.
    let mailbox = || {
        let main = &window.rt.main;
        let renderer = main.renderer.as_ref().unwrap();
        renderer.thread.as_ref().unwrap().mailbox().clone()
    };
    mailbox().set_visible(false);
    assert_eq!(window.status(), [Hidden, Hidden]);
    mailbox().set_visible(true);
    assert_eq!(window.status(), [Presented, Presented]);

    // Unmounted.
    unregister_render_surface(window.surfaces[1].id());
    assert_eq!(window.status(), [Presented, Hidden]);

    // The device is lost, and the window has a new thread on another.
    mailbox().note_done();
    assert_eq!(window.status()[0], InScene(NoPresenterThread));
    window.rt.main.stop_presenting();
    assert_eq!(window.status()[0], InScene(NoPresenterThread));
    window.new_renderer();
    window.start_thread();
    window.paint();
    assert_eq!(window.status()[0], Presented);

    // Hidden, and shown.
    clear_redraw_callback(TEST_WINDOW);
    assert_eq!(window.status()[0], Hidden);
    set_redraw_callback(TEST_WINDOW, Arc::new(|| {}));
    assert_eq!(window.status()[0], Presented);

    // Closed, the surface still mounted.
    window.rt.main.stop_presenting();
    forget_window_surfaces(TEST_WINDOW);
    assert_eq!(window.status()[0], Hidden);
}
