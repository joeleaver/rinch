//! #3929 on a real adapter (CI's `test-gpu (lavapipe)`): the window's own
//! picture, every frame, with something over or around a `GameViewport` that
//! draws every frame.

use std::cell::RefCell;
use std::sync::Arc;

use super::surface_edges_3927_tests::{near, publish, read};
use super::*;
use crate::render_surface::compositor_routing_tests::{presenting_lock, test_gpu};
use crate::render_surface::{
    GpuTextureRegistrar, REDRAW_CALLBACK_TEST_LOCK, clear_redraw_callback,
    create_render_surface_with_name, forget_window_surfaces, set_redraw_callback,
    unregister_render_surface,
};

const NAME: &str = "fallback-3929";

thread_local! {
    static HTML: RefCell<String> = const { RefCell::new(String::new()) };
    static ROOT: RefCell<Option<NodeHandle>> = const { RefCell::new(None) };
}

fn component(scope: &mut RenderScope) -> NodeHandle {
    let root = scope.create_element("div");
    root.set_inner_html(&HTML.with(|h| h.borrow().clone()));
    ROOT.with(|r| *r.borrow_mut() = Some(root.clone()));
    root
}

fn style(id: &str, style: &str) {
    ROOT.with(|r| r.borrow().as_ref().unwrap().query_selector(id).unwrap())
        .set_attribute("style", style);
}

/// A window of `size` showing `html`, and the game in it.
struct Page {
    rt: RinchRuntime,
    registrar: GpuTextureRegistrar,
    surface: usize,
    size: (u32, u32),
}

impl Page {
    fn new(size: (u32, u32), html: &str) -> Self {
        crate::shell::renderer::set_gpu_presenting(true);
        let gpu = test_gpu();
        HTML.with(|h| *h.borrow_mut() = html.to_string());
        let surface = create_render_surface_with_name(NAME);
        let mut rt = RinchRuntime::new("t", size.0, size.1, component, &[]);
        rt.main.app.mount_component(size.0 as f32, size.1 as f32);
        set_redraw_callback(None, Arc::new(|| {}));
        let mut r = WgpuRenderer::offscreen(
            gpu.device.clone(),
            gpu.queue.clone(),
            size.0,
            size.1,
            wgpu::TextureFormat::Rgba8Unorm,
        );
        r.presenter.stand_in = Some(Vec::new());
        rt.main.renderer = Some(r);
        Self {
            rt,
            registrar: surface.gpu_registrar(),
            surface: surface.id(),
            size,
        }
    }

    /// The game draws `color` and the window a frame: how many times the
    /// document was painted for it.
    fn frame(&mut self, color: [u8; 4]) -> u32 {
        publish(&self.registrar, color);
        let app = &mut self.rt.main.app;
        app.resolve_and_repaint(self.size.0 as f32, self.size.1 as f32);
        let before = app.split_paint_passes();
        self.rt.main.paint_gpu_at(1.0, self.size).unwrap();
        self.rt.main.app.split_paint_passes() - before
    }

    fn layered(&self) -> bool {
        self.rt
            .main
            .renderer
            .as_ref()
            .unwrap()
            .has_composite_layers()
    }

    fn picture(&self) -> Vec<[u8; 4]> {
        let shown = self.rt.main.renderer.as_ref().unwrap();
        let shown = shown.presenter.stand_in.as_ref().unwrap();
        read(shown.last().unwrap(), self.size)
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        clear_redraw_callback(None);
        forget_window_surfaces(None);
        ROOT.with(|r| r.borrow_mut().take());
        unregister_render_surface(self.surface);
        crate::shell::renderer::set_gpu_presenting(false);
    }
}

const GLASS: &str = "position: absolute; left: 40px; top: 40px; width: 100px; height: 80px; \
                     background: rgba(0,0,0,0.5)";
/// With a size: only such a box's `filter` raster is kept between frames.
const BOX: &str = "position: absolute; inset: 0";
const TICK: &str = "position: absolute; left: 150px; top: 150px; width: 20px; height: 20px";

/// The game shows on every frame, at the brightness what is over it leaves
/// it: through glass, with what is behind the glass changing; and in a box
/// with a `filter`, while it lasts and after it goes. Only the lasting
/// `filter` makes the window layer its games, once.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_game_under_glass_or_in_a_filter_shows_on_every_frame_3929() {
    let _p = presenting_lock();
    let _redraw = REDRAW_CALLBACK_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    for (label, wrap, glass) in [
        ("glass", "", "; backdrop-filter: blur(4px)"),
        ("filter", "filter: blur(1px)", ""),
    ] {
        let lasts = !wrap.is_empty();
        let html = format!(
            "<div id=\"wrap\" style=\"{BOX}; {wrap}\"><div data-viewport=\"{NAME}\" \
             style=\"position: absolute; left: 20px; top: 20px; width: 200px; height: 160px\">\
             </div></div><div id=\"under\" style=\"{TICK}\"></div>\
             <div id=\"glass\" style=\"{GLASS}{glass}\"></div>\
             <div id=\"tick\" style=\"{TICK}\"></div>"
        );
        let mut page = Page::new((240, 200), &html);
        let (mut built_twice, mut layered) = (0, 0);
        for i in 0..180u32 {
            if i % 3 == 0 {
                style("#tick", &format!("{TICK}; background: rgb(0,{},0)", i));
            }
            if i % 5 == 0 {
                // Under the glass's edge.
                let at = "position: absolute; left: 130px; top: 60px; width: 20px; height: 20px";
                style("#under", &format!("{at}; background: rgb(0,0,{i})"));
            }
            if lasts && i == 150 {
                style("#wrap", BOX);
            }
            let red = if i % 2 == 0 { 220 } else { 160 };
            built_twice += u32::from(page.frame([red, 0, 0, 255]) > 1);
            layered += u32::from(page.layered());
            let shown = page.picture();
            let at = |x: usize, y: usize| shown[y * 240 + x];
            assert!(
                near(at(190, 100), [red, 0, 0, 255]),
                "{label}, frame {i}: the game is {:?}",
                at(190, 100)
            );
            assert!(
                near(at(80, 90), [red / 2, 0, 0, 255]),
                "{label}, frame {i}: the game under the panel is {:?}",
                at(80, 90)
            );
        }
        let settle = crate::shell::base_fallback::BASE_SETTLE_FRAMES;
        // Frame 150 paints the box without it, and is layered still.
        let expected = if lasts { (1, 151 + settle) } else { (0, 0) };
        assert_eq!((built_twice, layered), expected, "{label}");
    }
}
