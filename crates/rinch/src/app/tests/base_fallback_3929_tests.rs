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
use crate::shell::base_fallback::{BASE_FALLBACK_FRAMES, BASE_SETTLE_FRAMES, BaseFallback};
use crate::shell::split_frame::{CAP_OVERRIDE, SliceCost, split_bytes};
use rinch_dom::paint::BaseViewport;
use rinch_dom::perf::Counter;

const GAME: usize = 4242;

struct Page {
    app: RinchApp,
    root: Rc<RefCell<Option<NodeHandle>>>,
    /// The games shown, the first of them [`GAME`].
    games: Vec<(&'static str, BaseViewport)>,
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
    /// All of the window was.
    whole: bool,
}

impl Page {
    /// A page with a viewport in `#wrap` and `#tick` over the viewport.
    fn new(name: &'static str, wrap: &str) -> Self {
        let wrap = format!("position: absolute; inset: 0; {wrap}");
        Self::of(
            &[name],
            &format!("<div id=\"wrap\" style=\"{wrap}\">{}</div>", page(name)),
        )
    }

    /// `html`, then the empty boxes `#over` and `#tick`; `names` are its
    /// viewports with a game.
    fn of(names: &[&'static str], html: &str) -> Self {
        let html = format!("{html}<div id=\"over\"></div><div id=\"tick\"></div>");
        let base = |i| BaseViewport {
            surface_id: GAME + i,
            extents: (W, H),
            letterbox: false,
        };
        let root: Rc<RefCell<Option<NodeHandle>>> = Default::default();
        let keep = root.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_inner_html(&html);
            *keep.borrow_mut() = Some(root.clone());
            root
        });
        app.mount_component(W as f32, H as f32);
        Self {
            app,
            root,
            games: names
                .iter()
                .enumerate()
                .map(|(i, n)| (*n, base(i)))
                .collect(),
            fallback: BaseFallback::default(),
        }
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
        self.tick_at((150, 100), i);
    }

    fn tick_at(&mut self, (x, y): (u32, u32), i: u32) {
        self.style(
            "#tick",
            &format!(
                "position: absolute; left: {x}px; top: {y}px; width: 20px; height: 20px; \
                 background: rgb({}, 0, 0)",
                i % 200
            ),
        );
    }

    fn repainted(&self) -> u64 {
        let doc = self.app.doc.as_ref().unwrap().borrow();
        doc.tree.perf.total().get(Counter::RepaintedPx)
    }

    fn frame(&mut self) -> Frame {
        let before = self.repainted();
        let split = self.fallback.try_split(&self.app);
        let mut refused = false;
        self.app
            .install_viewport_holes(Some(self.games.iter().map(|g| g.0.to_string()).collect()));
        let games = self.games.iter().map(|(n, base)| (n.to_string(), *base));
        let change = self.fallback.build(
            &mut self.app,
            1.0,
            (W, H),
            Some(games.collect()),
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
            whole: self.repainted() - before >= (W * H) as u64,
        }
    }
}

/// A reason: what brings it, what ends it, and where the page changes while it
/// lasts.
struct Case {
    label: &'static str,
    page: Page,
    on: (&'static str, &'static str),
    off: (&'static str, &'static str),
    ticks: &'static [(u32, u32)],
    cap: Option<u64>,
}

struct CapReset;

impl Drop for CapReset {
    fn drop(&mut self) {
        CAP_OVERRIDE.with(|c| c.set(None));
    }
}

/// Over the viewport of [`page`] alone, over the second game of the overlap
/// alone, over both, and over neither.
const EVERYWHERE: &[(u32, u32)] = &[(150, 100), (355, 255), (310, 210), (380, 0)];
const NOT_OVER_IT: &[(u32, u32)] = &[(380, 0), (0, 280)];

const WRAP: &str = "position: absolute; inset: 0";
/// Cost of a rounded 200x150 game at (50, 50): two masks, the scratch target,
/// and 120,000 bytes more with something over it.
const ROUNDED: u64 = 2 * 120_000 + 256 * 256 * 4;

fn cases() -> Vec<Case> {
    let case = |label, page, on, off| Case {
        label,
        page,
        on,
        off,
        ticks: EVERYWHERE,
        cap: None,
    };
    let two = format!(
        "{}<div id=\"second\" data-viewport=\"f-second\"></div>",
        page("f-first")
    );
    let rounded = |name| {
        Page::of(
            &[name],
            &format!("<div id=\"game\" data-viewport=\"{name}\" style=\"{ROUND}\"></div>"),
        )
    };
    vec![
        case(
            "opacity",
            Page::new("f-opacity", ""),
            ("#wrap", "position: absolute; inset: 0; opacity: 0.5"),
            ("#wrap", WRAP),
        ),
        case(
            "filter",
            Page::new("f-filter", ""),
            ("#wrap", "position: absolute; inset: 0; filter: blur(1px)"),
            ("#wrap", WRAP),
        ),
        case(
            "rotation",
            Page::new("f-rotation", ""),
            (
                "#wrap",
                "position: absolute; inset: 0; transform: rotate(3deg)",
            ),
            ("#wrap", WRAP),
        ),
        case(
            "grayscale over it",
            Page::new("f-gray", ""),
            ("#over", GRAY),
            ("#over", NO_GRAY),
        ),
        case(
            "grayscale over all of it",
            Page::new("f-gray-all", ""),
            (
                "#over",
                "position: absolute; inset: 0; filter: grayscale(1)",
            ),
            ("#over", WRAP),
        ),
        case(
            "overlap",
            Page::of(&["f-first", "f-second"], &two),
            (
                "#second",
                "position: absolute; left: 300px; top: 200px; width: 80px; height: 80px",
            ),
            (
                "#second",
                "position: absolute; left: 355px; top: 0; width: 40px; height: 40px",
            ),
        ),
        Case {
            ticks: NOT_OVER_IT,
            cap: Some(ROUNDED + 60_000),
            ..case(
                "memory cap, by a HUD",
                rounded("f-cap-hud"),
                ("#over", NO_GRAY),
                ("#over", "display: none"),
            )
        },
        Case {
            cap: Some(ROUNDED - 60_000),
            ..case(
                "memory cap, by the corners",
                rounded("f-cap-corners"),
                ("#game", ROUND),
                (
                    "#game",
                    "position: absolute; left: 50px; top: 50px; width: 200px; height: 150px",
                ),
            )
        },
    ]
}

const ROUND: &str = "position: absolute; left: 50px; top: 50px; width: 200px; height: 150px; \
                     border-radius: 20px";
const GRAY: &str = "position: absolute; left: 200px; top: 100px; width: 80px; height: 60px; \
                     background: rgb(0,0,255); filter: grayscale(1)";
const NO_GRAY: &str = "position: absolute; left: 200px; top: 100px; width: 80px; \
                        height: 60px; background: rgb(0,0,255)";

/// A reason that lasts costs one refusal however long it lasts, wherever the
/// frames paint, or if they paint nothing at all, and no frame repaints more
/// than its change. Once it goes the split is back in `BASE_SETTLE_FRAMES`,
/// though only a partial frame shows it went. Of the memory cap only a full
/// frame tells: one is made in `BASE_FALLBACK_FRAMES`, and may be waited for.
#[test]
fn a_lasting_reason_refuses_the_base_split_once() {
    for case in cases() {
        let Case {
            label,
            mut page,
            on,
            off,
            ticks,
            cap,
        } = case;
        let _reset = CapReset;
        CAP_OVERRIDE.with(|c| c.set(cap));
        page.style(on.0, on.1);
        page.tick_at(ticks[0], 0);
        let first = page.frame();
        assert!(first.refused && first.painted, "{label}: {first:?}");
        let mut whole = 0;
        for i in 1..400 {
            // Runs of frames with a change, and runs without.
            if i % 50 < 25 {
                page.tick_at(ticks[i as usize % ticks.len()], i);
            }
            let frame = page.frame();
            assert!(
                frame.layered && !frame.refused && !frame.split,
                "{label}, frame {i}: {frame:?}"
            );
            whole += frame.whole as u32;
        }
        let (most, late) = match cap {
            // The refused frame judged it, so the first whole repaint is a
            // full wait later (#3986).
            Some(_) => (399 / BASE_FALLBACK_FRAMES, BASE_FALLBACK_FRAMES),
            None => (0, 0),
        };
        assert!(whole <= most, "{label}: {whole} whole repaints");
        page.style(off.0, off.1);
        // The first paints the viewport without it, and is layered still.
        for i in 0..=BASE_SETTLE_FRAMES {
            assert!(page.frame().layered, "{label}, {i} after the reason went");
        }
        let mut back = page.frame();
        for _ in 0..late {
            if back.layered {
                back = page.frame();
            }
        }
        assert!(
            !back.layered && back.split && back.painted,
            "{label}: {back:?}"
        );
        // And stays: the slice is kept.
        let next = page.frame();
        assert!(!next.layered && !next.painted, "{label}: {next:?}");
    }
}

/// A game's frames of another size damage nothing, and can end a reason: one
/// that fills the box needs no mask.
#[test]
fn a_reason_ends_with_the_size_of_the_games_frames() {
    let _reset = CapReset;
    CAP_OVERRIDE.with(|c| c.set(Some(300_000)));
    let square = "position: absolute; left: 50px; top: 50px; width: 200px; height: 150px";
    let html = format!("<div data-viewport=\"f-size\" style=\"{square}\"></div>");
    let mut page = Page::of(&["f-size"], &html);
    page.games[0].1.letterbox = true;
    page.games[0].1.extents = (301, 299);
    assert!(page.frame().refused);
    for i in 0..200 {
        let frame = page.frame();
        assert!(frame.layered && !frame.painted, "frame {i}: {frame:?}");
    }
    page.games[0].1.extents = (W, H);
    for i in 0..=BASE_SETTLE_FRAMES {
        assert!(page.frame().layered, "{i} after the size changed");
    }
    assert!(page.frame().split);
}

/// A layered frame draws a split video in the scene, which the split would
/// not: what the split holds is asked without that draw.
#[test]
fn the_cap_is_asked_for_what_the_split_holds() {
    let html = "<div data-viewport=\"f-video\" data-viewport-ready=\"true\" style=\"position: \
                absolute; left: 0; top: 0; width: 150px; height: 150px; border-radius: 20px\">\
                </div><div data-viewport=\"f-game\" style=\"position: absolute; left: 200px; \
                top: 0; width: 200px; height: 150px; border-radius: 20px\"></div>";
    let mut page = Page::of(&["f-game"], html);
    let _reset = CapReset;
    let video = rinch_dom::paint::SurfacePixelData {
        data: std::sync::Arc::new(vec![255u8; 8 * 8 * 4]),
        width: 8,
        height: 8,
        opaque: true,
    };
    rinch_dom::paint::set_viewport_pixels(Some([("f-video".into(), video)].into()));
    rinch_dom::paint::set_viewport_split_ids(Some([("f-video".into(), 7)].into()));
    let app = &mut page.app;
    app.install_viewport_holes(Some(["f-game".to_string()].into()));
    rinch_dom::paint::set_base_viewports(Some([("f-game".into(), page.games[0].1)].into()));
    let window = peniko::kurbo::Rect::new(0.0, 0.0, W as f64, H as f64);
    let split = app.paint_frame_scene(1.0, (W, H), None, None, Some(window));
    let costs: Vec<_> = split.iter().map(SliceCost::of).collect();
    assert_eq!(costs.len(), 2, "positive control: both are split");
    assert!(!app.take_base_split_refused(1.0, (W, H)));
    rinch_dom::paint::set_bases_probed(true);
    app.set_base_probe(true);
    for (cap, fits) in [
        (split_bytes(&costs), true),
        (split_bytes(&costs) - 1, false),
    ] {
        CAP_OVERRIDE.with(|c| c.set(Some(cap)));
        app.paint_frame_scene(1.0, (W, H), None, None, None);
        assert_eq!(app.base_split_blocked().is_none(), fits, "cap {cap}");
    }
    rinch_dom::paint::set_bases_probed(false);
    rinch_dom::paint::set_base_viewports(None);
    rinch_dom::paint::set_viewport_split_ids(None);
    rinch_dom::paint::set_viewport_pixels(None);
    rinch_dom::paint::set_active_viewports(None);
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
