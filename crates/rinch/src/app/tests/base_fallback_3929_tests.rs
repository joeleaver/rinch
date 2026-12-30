//! How long a window stays on the layered path after a `GameViewport`'s base
//! split is refused (#1883, #3929): as long as the reason lasts.
//!
//! Frames go through the `BaseFallback` that `ShellWindow::paint_gpu` builds
//! every frame with, with no GPU: what is pinned is which frames are layered
//! and how often one is built twice. The pictures are
//! `shell::rinch_runtime::paint::base_fallback_3929_tests`.
//!
//! The renderer never says its texture is stale here, as on a transparent
//! window (its UI base is transparent with layers and without), so only
//! `BaseFallback` can make the frame that ends a fallback a full one.

use super::game_viewport_base_layer_1866_tests::{H, W, page};
use super::*;
use crate::shell::base_fallback::{BASE_SETTLE_FRAMES, BaseFallback};
use rinch_dom::paint::BaseViewport;

const GAME: usize = 4242;

struct Page {
    app: RinchApp,
    root: Rc<RefCell<Option<NodeHandle>>>,
    name: &'static str,
    fallback: BaseFallback,
}

/// What a frame did.
#[derive(Debug, PartialEq)]
struct Frame {
    /// The split was refused: the frame was built twice.
    refused: bool,
    layered: bool,
    /// The game was split out of the scene in this frame.
    split: bool,
    painted: bool,
}

impl Page {
    /// A page with a viewport in `#wrap` and `#tick` over the viewport.
    fn new(name: &'static str, wrap: &str) -> Self {
        let html = format!(
            "<div id=\"wrap\" style=\"position: absolute; inset: 0; {wrap}\">{}</div>\
             <div id=\"over\" style=\"position: absolute; left: 200px; top: 100px; \
             width: 80px; height: 60px\"></div><div id=\"tick\"></div>",
            page(name)
        );
        let root: Rc<RefCell<Option<NodeHandle>>> = Default::default();
        let keep = root.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_inner_html(&html);
            *keep.borrow_mut() = Some(root.clone());
            root
        });
        app.mount_component(W as f32, H as f32);
        let mut page = Self {
            app,
            root,
            name,
            fallback: BaseFallback::default(),
        };
        page.tick(0);
        page
    }

    /// Style the viewport's box, which keeps its size: only such a box's
    /// `filter` raster is kept between frames.
    fn wrap(&mut self, style: &str) {
        self.style("#wrap", &format!("position: absolute; inset: 0; {style}"));
    }

    fn style(&mut self, id: &str, style: &str) {
        let root = self.root.borrow().clone().unwrap();
        root.query_selector(id)
            .unwrap()
            .set_attribute("style", style);
        self.app.resolve_and_repaint(W as f32, H as f32);
    }

    /// A change over the viewport that has nothing to do with the reason.
    fn tick(&mut self, i: u32) {
        self.style(
            "#tick",
            &format!(
                "position: absolute; left: 150px; top: 100px; width: 20px; height: 20px; \
                 background: rgb({}, 0, 0)",
                i % 200
            ),
        );
    }

    fn frame(&mut self) -> Frame {
        let split = self.fallback.try_split(&self.app);
        let mut refused = false;
        self.app
            .install_viewport_holes(Some([self.name.to_string()].into_iter().collect()));
        let base = BaseViewport {
            surface_id: GAME,
            extents: (W, H),
            letterbox: false,
        };
        let change = self.fallback.build(
            &mut self.app,
            1.0,
            (W, H),
            Some([(self.name.to_string(), base)].into_iter().collect()),
            split,
            None,
            || refused = true,
        );
        rinch_dom::paint::set_active_viewports(None);
        Frame {
            refused,
            layered: !split || refused,
            split: change.is_some_and(|c| c.add.iter().any(|s| s.surface_id == GAME)),
            painted: !matches!(self.app.last_gpu_frame(), GpuFrame::Unchanged),
        }
    }
}

const GRAY: &str = "position: absolute; left: 200px; top: 100px; width: 80px; height: 60px; \
                     background: rgb(0,0,255); filter: grayscale(1)";
const NO_GRAY: &str = "position: absolute; left: 200px; top: 100px; width: 80px; \
                        height: 60px; background: rgb(0,0,255)";

/// A reason that lasts costs one refusal however long it lasts, whether the
/// frames paint over the viewport or nothing at all; once it goes the split is
/// back in `BASE_SETTLE_FRAMES`, in a frame that paints the viewport.
#[test]
fn a_lasting_reason_refuses_the_base_split_once() {
    for (label, name, wrap, reason) in [
        ("opacity", "f-opacity", "opacity: 0.5", ""),
        ("filter", "f-filter", "filter: blur(1px)", ""),
        ("grayscale over it", "f-gray", "", GRAY),
    ] {
        let mut page = Page::new(name, wrap);
        if !reason.is_empty() {
            page.style("#over", reason);
        }
        let first = page.frame();
        assert!(first.refused && first.painted, "{label}: {first:?}");
        for i in 1..400 {
            // Runs of frames with a change, and runs without.
            if i % 50 < 25 {
                page.tick(i);
            }
            let frame = page.frame();
            assert!(
                frame.layered && !frame.refused && !frame.split,
                "{label}, frame {i}: {frame:?}"
            );
        }
        if reason.is_empty() {
            page.wrap("");
        } else {
            page.style("#over", NO_GRAY);
        }
        // The first paints the viewport without it, and is layered still.
        for i in 0..=BASE_SETTLE_FRAMES {
            assert!(page.frame().layered, "{label}, {i} after the reason went");
        }
        let back = page.frame();
        assert!(
            !back.layered && back.split && back.painted,
            "{label}: {back:?}"
        );
        // And stays: the slice is kept.
        let next = page.frame();
        assert!(!next.layered && !next.painted, "{label}: {next:?}");
    }
}

/// A reason that comes and goes builds a frame twice a few times, and then
/// not at all: the wait is longer each time. The change that brings it is
/// in the frame that is refused, whose first build consumed it (#1883, D1).
#[test]
fn a_flickering_reason_is_retried_less_and_less() {
    let mut page = Page::new("f-flicker", "");
    assert!(page.frame().split, "positive control: split with no reason");
    let mut refused = Vec::new();
    for i in 0..1200u32 {
        // Faded for 3 frames of every 60.
        if i % 60 == 0 {
            page.wrap("opacity: 0.5");
        } else if i % 60 == 3 {
            page.wrap("");
        }
        let frame = page.frame();
        if frame.refused {
            assert!(frame.painted, "frame {i}: the change was lost");
            refused.push(i);
        }
    }
    assert!(
        (3..=5).contains(&refused.len()),
        "refused in frames {refused:?}"
    );
}

/// Glass over a viewport: what is behind it is painted a second time, for the
/// blur, and that paint splits nothing. The frame's own does (#3929).
#[test]
fn glass_over_a_viewport_does_not_refuse_the_base_split() {
    let mut page = Page::new("f-glass", "");
    page.style(
        "#over",
        "position: absolute; left: 120px; top: 80px; width: 120px; height: 90px; \
         backdrop-filter: blur(4px); background: rgba(0,0,0,0.3)",
    );
    let first = page.frame();
    assert!(first.split && !first.layered, "{first:?}");
    for i in 1..20 {
        // Behind the glass, and over it.
        page.wrap(&format!("background: rgb(0, {i}, 0)"));
        page.tick(i);
        let frame = page.frame();
        assert!(!frame.layered, "frame {i}: {frame:?}");
    }
}
