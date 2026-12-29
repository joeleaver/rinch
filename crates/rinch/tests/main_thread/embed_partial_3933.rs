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

use std::cell::RefCell;
use std::rc::Rc;

use crate::ui_thread::on_ui_thread;
use rinch::embed::{HostTextureOptions, RinchContext, RinchContextConfig, RinchOverlayRenderer};
use rinch::prelude::*;
use rinch_dom::perf::Counter;

const W: u32 = 320;
const H: u32 = 240;
/// Boxes the sequence shows, hides and restyles.
const BOXES: usize = 10;
/// Those of them that may be `GameViewport`s.
const VIEWPORTS: usize = 3;

type Px = Vec<[u8; 4]>;

fn gpu() -> (wgpu::Device, wgpu::Queue) {
    // MSAA: an area-coverage render is not repeatable on a parallel GPU.
    rinch::set_gpu_antialiasing(rinch::GpuAntialiasing::Msaa16);
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("a GPU adapter");
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap()
}

fn read_back(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> Px {
    let (w, h) = (texture.width(), texture.height());
    let row = (w * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, |r| r.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let data = buffer.slice(..).get_mapped_range().unwrap();
    (0..h)
        .flat_map(|y| {
            let at = (y * row) as usize;
            data[at..at + (w * 4) as usize].as_chunks::<4>().0.to_vec()
        })
        .collect()
}

/// xorshift64*: the same sequence everywhere.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) % u64::from(n)) as u32
    }

    fn one_in(&mut self, n: u32) -> bool {
        self.below(n) == 0
    }

    fn pick<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.below(of.len() as u32) as usize]
    }
}

/// A context, and handles to what its page is changed through.
struct Page {
    ctx: RinchContext,
    root: NodeHandle,
    boxes: Vec<NodeHandle>,
    shown: Vec<bool>,
}

const CSS: &str = "\
    @keyframes slide { from { transform: translateX(0) } to { transform: translateX(60px) } }\
    @keyframes fade { from { opacity: 1 } to { opacity: 0.2 } }\
    .slide { animation: slide 1s linear infinite alternate }\
    .fade { animation: fade 700ms linear infinite alternate }";

impl Page {
    fn new(scale: f64) -> Self {
        let made: Rc<RefCell<Vec<NodeHandle>>> = Rc::default();
        let handles = made.clone();
        let ctx = RinchContext::new(
            RinchContextConfig {
                width: W,
                height: H,
                scale_factor: scale,
                theme: None,
                fonts: Vec::new(),
            },
            move |scope: &mut RenderScope| {
                let root = scope.create_element("div");
                root.set_attribute(
                    "style",
                    "position: absolute; inset: 0; font: 13px sans-serif",
                );
                let style = scope.create_element("style");
                style.set_text(CSS);
                root.append_child(&style);
                handles.borrow_mut().push(root.clone());
                for _ in 0..BOXES {
                    let b = scope.create_element("div");
                    b.set_attribute("style", "display: none");
                    root.append_child(&b);
                    handles.borrow_mut().push(b);
                }
                root
            },
        );
        let mut boxes = made.borrow().clone();
        let root = boxes.remove(0);
        let mut page = Self {
            ctx,
            root,
            boxes,
            shown: vec![true; BOXES],
        };
        page.clock(0.0);
        page.ctx.update(&[]);
        page
    }

    fn clock(&mut self, ms: f64) {
        let doc = self.ctx.app().doc().expect("mounted").clone();
        doc.borrow_mut().set_animation_clock_ms(Some(ms));
    }
}

/// One change, made alike to both pages.
#[derive(Clone, Debug)]
enum Op {
    Style(usize, String),
    Move(usize, i32, i32),
    Set(usize, &'static str, String),
    Text(usize, String),
    Html(usize, String),
    Attr(usize, &'static str, Option<String>),
    Detach(usize),
    Attach(usize, Option<usize>),
    Scroll(usize, f64),
    Resize(u32, u32),
    Scale(f64),
}

impl Op {
    fn random(rng: &mut Rng, viewports: bool) -> Self {
        let i = rng.below(BOXES as u32) as usize;
        let (x, y) = (rng.below(300) as i32 - 30, rng.below(220) as i32 - 30);
        let colour = |rng: &mut Rng| {
            format!(
                "rgba({}, {}, {}, {})",
                rng.below(256),
                rng.below(256),
                rng.below(256),
                rng.pick(&["1", "1", "0.5", "0.2"])
            )
        };
        match rng.below(24) {
            0..=5 => {
                let extra = rng.pick(&[
                    "",
                    "",
                    "",
                    "border-radius: 14px",
                    "border-radius: 50%; border: 3px solid rgb(9, 90, 9)",
                    "box-shadow: 4px 6px 9px rgba(0, 0, 0, 0.6)",
                    "outline: 3px dashed rgb(200, 20, 20)",
                    "transform: rotate(17deg)",
                    "transform: scale(1.4) translate(5.5px, 3.25px)",
                    "overflow: hidden; border-radius: 9px",
                    "overflow: auto",
                    "opacity: 0.5",
                    "backdrop-filter: blur(6px)",
                    "backdrop-filter: grayscale(1)",
                    "filter: blur(3px)",
                    "filter: grayscale(1)",
                    "mix-blend-mode: multiply",
                    "background: linear-gradient(30deg, red, rgba(0, 0, 255, 0.3))",
                ]);
                // Now and then one that fills the surface.
                let place = if rng.one_in(9) {
                    "inset: 0".to_string()
                } else {
                    format!(
                        "left: {x}px; top: {y}px; width: {}px; height: {}px",
                        8 + rng.below(110),
                        8 + rng.below(90)
                    )
                };
                Op::Style(
                    i,
                    format!(
                        "position: absolute; {place}; background: {}; z-index: {}; {extra}",
                        colour(rng),
                        rng.pick(&["auto", "auto", "1", "2", "-1"]),
                    ),
                )
            }
            6..=8 => Op::Move(i, x, y),
            9 | 10 => Op::Set(i, "background", colour(rng)),
            11 => Op::Set(i, "opacity", rng.pick(&["1", "0.4", "0"]).into()),
            12 => Op::Set(i, "z-index", rng.pick(&["auto", "1", "3", "-1"]).into()),
            13 => Op::Set(i, "display", rng.pick(&["none", "block"]).into()),
            14 | 15 => Op::Text(i, format!("Score {}", rng.below(100_000))),
            16 => Op::Html(
                i,
                format!(
                    "<div style='height: 40px; width: 70%; background: {}'>row</div>\
                     <p style='margin: 3px'>Some more words {}</p>\
                     <div style='height: 60px; margin-left: 20px; background: {}'></div>",
                    colour(rng),
                    rng.below(999),
                    colour(rng)
                ),
            ),
            17 => Op::Detach(i),
            18 => Op::Attach(i, rng.one_in(2).then(|| rng.below(BOXES as u32) as usize)),
            19 => Op::Scroll(i, f64::from(rng.below(50))),
            20 => Op::Attr(
                i,
                "class",
                Some(rng.pick(&["", "", "slide", "fade"]).into()),
            ),
            21 if viewports => {
                let v = i % VIEWPORTS;
                Op::Attr(
                    v,
                    "data-viewport",
                    rng.one_in(2).then(|| format!("game-{v}")),
                )
            }
            22 if rng.one_in(4) => Op::Resize(W - rng.below(41), H - rng.below(31)),
            23 if rng.one_in(4) => Op::Scale(match rng.below(4) {
                0 => 1.0,
                1 => 1.25,
                2 => 1.5,
                _ => 2.0,
            }),
            _ => Op::Attr(i, "data-host-texture", rng.one_in(2).then(|| "cam".into())),
        }
    }

    fn apply(
        &self,
        page: &mut Page,
        overlays: &mut [&mut RinchOverlayRenderer],
        dev: &wgpu::Device,
    ) {
        match self {
            Op::Style(i, css) => page.boxes[*i].set_attribute("style", css),
            Op::Move(i, x, y) => {
                page.boxes[*i].set_style("left", &format!("{x}px"));
                page.boxes[*i].set_style("top", &format!("{y}px"));
            }
            Op::Set(i, p, v) => page.boxes[*i].set_style(p, v),
            Op::Text(i, t) => page.boxes[*i].set_text(t),
            Op::Html(i, h) => page.boxes[*i].set_inner_html(h),
            Op::Attr(i, a, Some(v)) => page.boxes[*i].set_attribute(a, v),
            Op::Attr(i, a, None) => page.boxes[*i].remove_attribute(a),
            Op::Detach(i) => {
                if std::mem::replace(&mut page.shown[*i], false) {
                    page.root.remove_child(&page.boxes[*i]);
                }
            }
            Op::Attach(i, before) => {
                match before.filter(|b| b != i && page.shown[*b]) {
                    Some(b) => page.root.insert_before(&page.boxes[*i], &page.boxes[b]),
                    None => page.root.append_child(&page.boxes[*i]),
                }
                page.shown[*i] = true;
            }
            Op::Scroll(i, to) => page.boxes[*i].set_scroll_top(*to),
            Op::Resize(w, h) => {
                page.ctx.resize(*w, *h);
                for o in overlays {
                    o.resize(dev, *w, *h);
                }
            }
            Op::Scale(s) => page.ctx.set_scale_factor(*s),
        }
    }
}

/// The host's camera: one solid colour, drawn again when `n` changes.
fn camera(device: &wgpu::Device) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 32,
            height: 16,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn draw_camera(queue: &wgpu::Queue, texture: &wgpu::Texture, n: u32) {
    let px = [(n * 37) as u8, (n * 91) as u8, 200, 255].repeat(32 * 16);
    queue.write_texture(
        texture.as_image_copy(),
        &px,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(32 * 4),
            rows_per_image: Some(16),
        },
        texture.size(),
    );
}

/// Where two textures differ, if they do.
fn difference(got: &Px, want: &Px, width: u32) -> Option<String> {
    let off: Vec<usize> = (0..want.len()).filter(|&i| got[i] != want[i]).collect();
    let i = *off.first()?;
    let xy = |i: usize| (i as u32 % width, i as u32 / width);
    let xs = || off.iter().map(|&i| xy(i).0);
    Some(format!(
        "{} pixels differ, x {}..={}, y {}..={}, first {:?}: {:?}, a whole repaint gives {:?}",
        off.len(),
        xs().min()?,
        xs().max()?,
        xy(i).1,
        xy(*off.last()?).1,
        xy(i),
        got[i],
        want[i],
    ))
}

/// How many of a sequence's frames were partial, unchanged and full.
#[derive(Debug, Default)]
struct Kinds {
    partial: u64,
    unchanged: u64,
    frames: u64,
}

/// One update of the interface, and what the host does with it.
#[derive(Clone, Debug, Default)]
struct Step {
    ops: Vec<Op>,
    /// The host draws its camera texture again.
    camera: bool,
    /// The animation clock moves on.
    ms: f64,
    /// The host paints the scene for itself as well.
    scene: bool,
    /// The host changes to its other overlay.
    swap: bool,
    /// The host does not render: what changed waits.
    skip: bool,
    /// The whole repaint comes from a new renderer.
    fresh: bool,
}

#[derive(Clone, Debug)]
struct Plan {
    scale: f64,
    textured: bool,
    steps: Vec<Step>,
}

impl Plan {
    fn random(seed: u64, steps: usize) -> Self {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let scale = if rng.one_in(2) { 1.0 } else { 1.5 };
        let viewports = !rng.one_in(3);
        let textured = rng.one_in(2);
        let step = |i| {
            // Many steps make one change, some several, some none.
            let n = [0, 1, 1, 1, 2, if i < 4 { 8 } else { 3 }][rng.below(6) as usize];
            Step {
                ops: (0..n).map(|_| Op::random(&mut rng, viewports)).collect(),
                camera: textured && rng.one_in(3),
                ms: f64::from(if rng.one_in(2) { rng.below(400) } else { 0 }),
                scene: rng.one_in(25),
                swap: rng.one_in(30),
                skip: rng.one_in(5),
                fresh: rng.one_in(8),
            }
        };
        Self {
            scale,
            textured,
            steps: (0..steps).map(step).collect(),
        }
    }

    /// Run it, and say where the host's overlay first differs from a whole
    /// repaint.
    fn run(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Kinds, String> {
        let new = || RinchOverlayRenderer::new(device, W, H, wgpu::TextureFormat::Rgba8Unorm);
        let (mut host, mut whole) = (Page::new(self.scale), Page::new(self.scale));
        let (mut overlay, mut spare, mut reference) = (new(), new(), new());
        let cam = camera(device);
        if self.textured {
            draw_camera(queue, &cam, 0);
            for page in [&mut host, &mut whole] {
                page.ctx
                    .register_texture_with("cam", &cam, HostTextureOptions::default())
                    .unwrap();
            }
        }
        host.ctx.reset_perf();
        let mut kinds = Kinds::default();
        let mut ms = 0.0;
        for (i, step) in self.steps.iter().enumerate() {
            for op in &step.ops {
                op.apply(&mut host, &mut [&mut overlay, &mut spare], device);
                op.apply(&mut whole, &mut [&mut reference], device);
            }
            if step.camera {
                draw_camera(queue, &cam, i as u32 + 1);
            }
            ms += step.ms;
            for page in [&mut host, &mut whole] {
                page.clock(ms);
                page.ctx.update(&[]);
            }
            if step.scene {
                let _ = host.ctx.scene();
            }
            if step.swap {
                std::mem::swap(&mut overlay, &mut spare);
            }
            if step.skip {
                continue;
            }
            let _ = overlay.render(device, queue, &mut host.ctx);
            if step.fresh {
                let (w, h) = (reference.width(), reference.height());
                reference = new();
                reference.resize(device, w, h);
            }
            reference.repaint_all();
            let _ = reference.render(device, queue, &mut whole.ctx);
            kinds.frames += 1;
            let got = read_back(device, queue, overlay.texture());
            let want = read_back(device, queue, reference.texture());
            if let Some(d) = difference(&got, &want, overlay.width()) {
                return Err(format!("step {i}: {d}"));
            }
        }
        let perf = host.ctx.perf_total();
        kinds.partial = perf.get(Counter::RepaintPartial);
        kinds.unchanged = perf.get(Counter::PaintCachedFrames) + perf.get(Counter::RepaintNone);
        Ok(kinds)
    }

    /// A smaller plan that still fails: whatever can be left out, left out.
    fn shrunk(mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        loop {
            let mut smaller = Vec::new();
            for i in 0..self.steps.len() {
                let mut without = |change: &dyn Fn(&mut Vec<Step>)| {
                    let mut plan = self.clone();
                    change(&mut plan.steps);
                    smaller.push(plan);
                };
                without(&|s| drop(s.remove(i)));
                for op in 0..self.steps[i].ops.len() {
                    without(&|s| drop(s[i].ops.remove(op)));
                }
                if self.steps[i].ms > 0.0 {
                    without(&|s| s[i].ms = 0.0);
                }
                if self.steps[i].camera {
                    without(&|s| s[i].camera = false);
                }
            }
            match smaller.into_iter().find(|p| p.run(device, queue).is_err()) {
                Some(plan) => self = plan,
                None => return self,
            }
        }
    }
}

/// `RINCH_3933_SEED` runs one seed, `RINCH_3933_SEEDS` that many. A sequence
/// that fails is made as short as it goes before it is printed.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_partial_overlay_is_a_whole_one_pixel_for_pixel_3933() {
    on_ui_thread(|| {
        let env = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
        let one = env("RINCH_3933_SEED");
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
                }
                Err(first) => {
                    let small = plan.shrunk(&device, &queue);
                    let now = small.run(&device, &queue).expect_err("it failed");
                    eprintln!("seed {seed}, {first}\nas short as it goes, {now}\n{small:?}");
                    failed.push(seed);
                }
            }
        }
        eprintln!("#3933: {all:?}");
        assert!(failed.is_empty(), "not a whole repaint's: seeds {failed:?}");
        // The sequences reach what they are for.
        if one.is_none() {
            assert!(all.partial * 4 > all.frames, "too few partial: {all:?}");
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
        assert!(px <= 10 * 100 * 40, "{px} px for ten small changes");

        page.ctx.reset_perf();
        frame(&mut page, &mut overlay, "11");
        frame(&mut page, &mut overlay, "11");
        assert_eq!(counts(&page.ctx), (0, 0, 2), "nothing changed");
        overlay.repaint_all();
        frame(&mut page, &mut overlay, "11");
        assert_eq!(counts(&page.ctx), (1, 0, 2), "asked for");
        frame(&mut page, &mut overlay, "12");
        assert_eq!(counts(&page.ctx), (1, 1, 2), "and once");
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
            assert_eq!(at(20, 20), at(300, 220), "two parts of one frame");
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
        assert_eq!(counts(&page.ctx), (1, 59, 0));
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
