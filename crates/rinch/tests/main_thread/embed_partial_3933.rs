//! #3933: the overlay repaints only what changed, and its texture is always
//! what a whole repaint gives, to the pixel.
//!
//! The differential test applies one random sequence of changes to two
//! contexts. One overlay renders its context as a host does; the other is
//! told to repaint everything before each render (`repaint_all`), or, every
//! few steps, replaced by a new renderer. Their textures must be equal after
//! every step.
//!
//! They need an adapter, so they are `#[ignore]`d, and `gpu` for `pollster`:
//!     cargo test -p rinch --features gpu --test main_thread -- embed_partial_3933:: --ignored --test-threads=1

use crate::embed_partial_3933_plan::{H, Kinds, Page, Plan, Px, W, gpu, read_back, scribble};
use crate::ui_thread::on_ui_thread;
use rinch::embed::{RinchContext, RinchOverlayRenderer};
use rinch_dom::perf::Counter;

/// `RINCH_3933_SEED` runs one seed, `RINCH_3933_SEEDS` that many. The first
/// `RINCH_3933_SHRINK` (3) sequences that fail are made as short as they go,
/// which takes minutes each, and printed.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_partial_overlay_is_a_whole_one_pixel_for_pixel_3933() {
    on_ui_thread(|| {
        let env = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
        let one = env("RINCH_3933_SEED");
        let shrink = env("RINCH_3933_SHRINK").unwrap_or(3);
        let seeds = match one {
            Some(seed) => seed..seed + 1,
            None => 0..env("RINCH_3933_SEEDS").unwrap_or(24),
        };
        let (device, queue) = gpu();
        let mut all = Kinds::default();
        let mut failed = Vec::new();
        for seed in seeds {
            let plan = Plan::random(seed, 40);
            match plan.run(&device, &queue) {
                Ok(k) => {
                    all.partial += k.partial;
                    all.unchanged += k.unchanged;
                    all.frames += k.frames;
                    for (why, n) in k.reasons {
                        *all.reasons.entry(why).or_default() += n;
                    }
                }
                Err(first) => {
                    failed.push(seed);
                    if failed.len() as u64 > shrink {
                        eprintln!("seed {seed}, {first}");
                        continue;
                    }
                    let small = plan.shrunk(&device, &queue);
                    let now = small.run(&device, &queue).expect_err("it failed");
                    eprintln!("seed {seed}, {first}\nas short as it goes, {now}\n{small:?}");
                }
            }
        }
        eprintln!("#3933: {all:?}");
        assert!(failed.is_empty(), "not a whole repaint's: seeds {failed:?}");
        // The sequences reach what they are for.
        if one.is_none() {
            let painted = all.frames - all.unchanged;
            assert!(all.partial * 5 > painted, "too few partial: {all:?}");
            assert!(all.unchanged > 0, "no unchanged frame: {all:?}");
        }
    });
}

fn counts(ctx: &RinchContext) -> (u64, u64, u64) {
    let p = ctx.perf_total();
    (
        p.get(Counter::PaintFrames) - p.get(Counter::RepaintPartial),
        p.get(Counter::RepaintPartial),
        p.get(Counter::PaintCachedFrames) + p.get(Counter::RepaintNone),
    )
}

/// A counter over a viewport that fills the window: its frames repaint the
/// counter and nothing else, and one with nothing changed repaints nothing.
/// What asks for a whole frame gets one, once.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_counter_over_a_full_window_viewport_repaints_the_counter_3933() {
    on_ui_thread(|| {
        let (device, queue) = gpu();
        let mut page = Page::new(1.0);
        page.boxes[0].set_attribute("style", "position: absolute; inset: 0; background: red");
        page.boxes[0].set_attribute("data-viewport", "game");
        page.boxes[1].set_attribute(
            "style",
            "position: absolute; left: 10px; top: 10px; width: 80px; height: 20px",
        );
        let mut overlay = RinchOverlayRenderer::new(&device, W, H, wgpu::TextureFormat::Rgba8Unorm);
        overlay.set_texture_read_only(true);
        page.ctx.reset_perf();
        let frame = |page: &mut Page, overlay: &mut RinchOverlayRenderer, text: &str| {
            page.boxes[1].set_text(text);
            page.ctx.update(&[]);
            let _ = overlay.render(&device, &queue, &mut page.ctx);
        };
        frame(&mut page, &mut overlay, "1");
        assert_eq!(counts(&page.ctx), (1, 0, 0), "the first is whole");
        page.ctx.reset_perf();
        for n in 2..12 {
            frame(&mut page, &mut overlay, &n.to_string());
        }
        assert_eq!(counts(&page.ctx), (0, 10, 0));
        let px = page.ctx.perf_total().get(Counter::RepaintedPx);
        // Out to whole 16px tiles: 96 x 48 at most.
        assert!(px <= 10 * 96 * 48, "{px} px for ten small changes");

        page.ctx.reset_perf();
        frame(&mut page, &mut overlay, "11");
        frame(&mut page, &mut overlay, "11");
        assert_eq!(counts(&page.ctx), (0, 0, 2), "nothing changed");
        overlay.repaint_all();
        frame(&mut page, &mut overlay, "11");
        assert_eq!(counts(&page.ctx), (1, 0, 2), "asked for");
        frame(&mut page, &mut overlay, "12");
        assert_eq!(counts(&page.ctx), (1, 1, 2), "and once");

        // A host that promised nothing may draw into the texture: the next
        // render is right with nothing changed, and paints nothing for it.
        overlay.set_texture_read_only(false);
        frame(&mut page, &mut overlay, "12");
        let want = read_back(&device, &queue, overlay.texture());
        page.ctx.reset_perf();
        scribble(&queue, overlay.texture());
        frame(&mut page, &mut overlay, "12");
        assert!(read_back(&device, &queue, overlay.texture()) == want);
        assert_eq!(counts(&page.ctx), (0, 0, 1));
    });
}

/// A host that may write to the texture, with no viewport: the first frame goes
/// straight to it, and the first after that with less than everything to draw
/// is kept apart, so what the host drew in between is in neither.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_what_the_host_drew_before_the_first_partial_frame_is_gone_3933() {
    on_ui_thread(|| {
        let (device, queue) = gpu();
        for change in [false, true] {
            let new = || RinchOverlayRenderer::new(&device, W, H, wgpu::TextureFormat::Rgba8Unorm);
            // Two contexts: a second renderer on one would make each frame a
            // whole one.
            let (mut page, mut other) = (Page::new(1.0), Page::new(1.0));
            let mut overlay = new();
            for n in 0..4 {
                for page in [&mut page, &mut other] {
                    let n = if change { n } else { 0 };
                    let style = format!(
                        "position: absolute; left: 10px; top: 10px; width: 30px; height: 30px; \
                         background: rgb({}, 0, 0)",
                        50 * (n + 1)
                    );
                    page.boxes[0].set_attribute("style", &style);
                    page.ctx.update(&[]);
                }
                let _ = overlay.render(&device, &queue, &mut page.ctx);
                let got = read_back(&device, &queue, overlay.texture());
                let mut whole = new();
                let _ = whole.render(&device, &queue, &mut other.ctx);
                let want = read_back(&device, &queue, whole.texture());
                assert!(got == want, "change {change}, frame {n}");
                scribble(&queue, overlay.texture());
            }
        }
    });
}

/// A `RenderSurface`'s callback runs once for each `render`, the second one
/// included, whose frame is painted twice.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_render_callback_runs_once_a_render_3933() {
    use rinch::prelude::*;
    on_ui_thread(|| {
        let (device, queue) = gpu();
        let surface = create_render_surface();
        let calls: std::rc::Rc<std::cell::Cell<u32>> = Default::default();
        let count = calls.clone();
        surface.set_render_callback(move |writer, w, h| {
            count.set(count.get() + 1);
            writer.submit_frame(&[255u8, 0, 0, 255].repeat((w * h) as usize), w, h);
        });
        let mounted = surface.clone();
        let mut ctx = RinchContext::new(
            rinch::embed::RinchContextConfig {
                width: W,
                height: H,
                scale_factor: 1.0,
                theme: None,
                fonts: Vec::new(),
            },
            move |scope: &mut RenderScope| {
                let wrap = scope.create_element("div");
                wrap.set_attribute("style", "width: 40px; height: 30px");
                let surface = RenderSurface {
                    surface: Some(mounted),
                    ..Default::default()
                };
                wrap.append_child(&surface.render(scope, &[]));
                wrap
            },
        );
        let mut overlay = RinchOverlayRenderer::new(&device, W, H, wgpu::TextureFormat::Rgba8Unorm);
        ctx.reset_perf();
        for want in 1..=4 {
            ctx.update(&[]);
            let _ = overlay.render(&device, &queue, &mut ctx);
            assert_eq!(calls.get(), want);
        }
        assert_eq!(counts(&ctx).0, 2, "control: the second was drawn again");
        let px = read_back(&device, &queue, overlay.texture());
        assert_eq!(px[(10 * W + 10) as usize], [255, 0, 0, 255]);
    });
}

/// Glass over one end of a viewport puts the viewport into the scene. A change
/// at its other end, which a partial frame could paint without meeting the
/// glass, must not split it again.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_change_away_from_the_glass_over_a_viewport_keeps_the_glass_3933() {
    on_ui_thread(|| {
        let (device, queue) = gpu();
        let mut page = Page::new(1.0);
        let place = |b: usize, page: &Page, style: &str| {
            page.boxes[b].set_attribute("style", &format!("position: absolute; {style}"));
        };
        place(0, &page, "left: 0; top: 0; width: 300px; height: 200px");
        page.boxes[0].set_attribute("data-viewport", "game");
        let glass = "left: 220px; top: 20px; width: 60px; height: 60px; \
                     background: rgba(0, 90, 0, 0.5)";
        place(2, &page, &format!("{glass}; backdrop-filter: blur(4px)"));
        let mut overlay = RinchOverlayRenderer::new(&device, W, H, wgpu::TextureFormat::Rgba8Unorm);
        for (n, glass_style) in [
            format!("{glass}; backdrop-filter: blur(4px)"),
            format!("{glass}; backdrop-filter: blur(4px)"),
            glass.to_string(),
            glass.to_string(),
        ]
        .iter()
        .enumerate()
        {
            place(2, &page, glass_style);
            let hud = format!(
                "left: 10px; top: 10px; width: 40px; height: 20px; background: rgb({}, 0, 0)",
                50 * (n + 1)
            );
            place(1, &page, &hud);
            page.ctx.update(&[]);
            let _ = overlay.render(&device, &queue, &mut page.ctx);
            let got = read_back(&device, &queue, overlay.texture());
            overlay.repaint_all();
            let _ = overlay.render(&device, &queue, &mut page.ctx);
            let want = read_back(&device, &queue, overlay.texture());
            assert!(got == want, "step {n} is not a whole repaint's");
        }
    });
}

/// A host on one thread shows what an interface on another renders. It may
/// read the texture while later frames are drawn: a frame is the whole of
/// one state, never parts of two.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_frames_handed_to_another_thread_are_never_torn_3933() {
    let (send, receive) = std::sync::mpsc::channel();
    let host = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for (device, queue, texture) in receive {
            let px: Px = read_back(&device, &queue, &texture);
            let at = |x: u32, y: u32| px[(y * W + x) as usize];
            assert_eq!(at(20, 20), at(W - 20, H - 20), "two parts of one frame");
            seen.push(at(20, 20)[0]);
        }
        seen
    });
    on_ui_thread(move || {
        let (device, queue) = gpu();
        let mut page = Page::new(1.0);
        let place = ["left: 10px; top: 10px", "right: 10px; bottom: 10px"];
        let mut overlay = RinchOverlayRenderer::new(&device, W, H, wgpu::TextureFormat::Rgba8Unorm);
        page.ctx.reset_perf();
        for n in 1..=60 {
            for (b, place) in page.boxes.iter().zip(place) {
                b.set_attribute(
                    "style",
                    &format!(
                        "position: absolute; {place}; width: 30px; height: 30px; \
                         background: rgb({n}, 0, 0)"
                    ),
                );
            }
            page.ctx.update(&[]);
            let _ = overlay.render(&device, &queue, &mut page.ctx);
            send.send((device.clone(), queue.clone(), overlay.texture().clone()))
                .unwrap();
        }
        // The second is drawn again whole, into a texture the host cannot
        // have written to; the others build on that.
        assert_eq!(counts(&page.ctx), (2, 59, 0));
    });
    let seen = host.join().expect("the host thread");
    assert!(seen.is_sorted(), "frames went back: {seen:?}");
    assert_eq!(seen.last(), Some(&60));
}

/// #3916: what is over a viewport cannot be made. An event-driven host hears
/// of it from `check_frames`, for as long as it goes on, whether the frame was
/// a whole one or a partial one, and gets the right texture once it can.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_failed_slice_is_owed_a_render_until_one_succeeds_3916() {
    on_ui_thread(|| {
        let (device, queue) = gpu();
        let mut page = Page::new(1.0);
        page.boxes[0].set_attribute("style", "position: absolute; inset: 0; background: red");
        page.boxes[0].set_attribute("data-viewport", "game");
        let hud = |page: &mut Page, colour: &str| {
            page.boxes[1].set_attribute(
                "style",
                &format!(
                    "position: absolute; left: 10px; top: 10px; width: 80px; height: 20px; \
                     background: {colour}"
                ),
            );
            page.ctx.update(&[]);
        };
        let mut overlay = RinchOverlayRenderer::new(&device, W, H, wgpu::TextureFormat::Rgba8Unorm);
        let at = |overlay: &RinchOverlayRenderer| {
            read_back(&device, &queue, overlay.texture())[(15 * W + 15) as usize]
        };
        // The answer once no frame's counters are out.
        let settled = |overlay: &mut RinchOverlayRenderer| {
            loop {
                let check = overlay.check_frames(&device);
                if check.check_again_at.is_none() {
                    return check.needs_render;
                }
                let _ = device.poll(wgpu::PollType::wait_indefinitely());
            }
        };
        for (first, colour, want) in [
            (true, "rgb(0, 0, 255)", [0, 0, 255, 255]),
            (false, "rgb(0, 255, 0)", [0, 255, 0, 255]),
        ] {
            hud(&mut page, colour);
            overlay.fail_slices(true);
            for _ in 0..3 {
                let _ = overlay.render(&device, &queue, &mut page.ctx);
                assert!(settled(&mut overlay), "first {first}: a render is owed");
                assert!(settled(&mut overlay), "and still is, asked again");
            }
            assert!(!page.ctx.needs_update(), "the context cannot know");
            overlay.fail_slices(false);
            let _ = overlay.render(&device, &queue, &mut page.ctx);
            assert!(!settled(&mut overlay), "first {first}: put right");
            assert_eq!(at(&overlay), want);
        }
    });
}
